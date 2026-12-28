//! Harness for executor_parallel.rs: the mock TaskService with per-agent delays or a gate,
//! the step builder and the gated driver.

use std::collections::HashMap;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::Stream;
use serde_json::json;
use tokio::sync::oneshot;

use archon_core::tasks::{
    SubmitRequest, TaskError, TaskEvent, TaskFilter, TaskId, TaskResultStream, TaskService,
    TaskSnapshot, TaskState,
};
use archon_pipeline::{
    BackoffKind, OnFailurePolicy, PipelineError, PipelineExecutor, PipelineId, PipelineSpec,
    RetrySpec, StepSpec,
};

// ---------------------------------------------------------------------------
// Mock TaskService with configurable delays
// ---------------------------------------------------------------------------

/// Per-agent response configuration.
#[derive(Clone)]
pub(crate) struct MockResponse {
    output: serde_json::Value,
    should_fail: bool,
    delay_ms: u64,
}

/// Recorded call from submit().
#[derive(Debug, Clone)]
struct SubmitRecord {
    agent_name: String,
    task_id: TaskId,
}

/// Mock task service with configurable per-agent delays and concurrency tracking.
pub(crate) struct MockTaskService {
    responses: std::sync::Mutex<HashMap<String, MockResponse>>,
    submissions: std::sync::Mutex<Vec<SubmitRecord>>,
    /// Tracks the current number of in-flight tasks (between submit and status returning terminal).
    in_flight: AtomicU32,
    /// High-water mark for concurrent in-flight tasks.
    max_concurrent: AtomicU32,
    /// When present, `status()` holds each task here until the test releases it, in place of
    /// the response's delay.
    gate: Option<Gate>,
}

impl MockTaskService {
    pub(crate) fn new(responses: HashMap<String, MockResponse>) -> Self {
        Self {
            responses: std::sync::Mutex::new(responses),
            submissions: std::sync::Mutex::new(Vec::new()),
            in_flight: AtomicU32::new(0),
            max_concurrent: AtomicU32::new(0),
            gate: None,
        }
    }

    pub(crate) fn gated(responses: HashMap<String, MockResponse>) -> Self {
        Self {
            gate: Some(Gate::default()),
            ..Self::new(responses)
        }
    }

    pub(crate) fn max_concurrent(&self) -> u32 {
        self.max_concurrent.load(Ordering::SeqCst)
    }

    fn in_flight(&self) -> u32 {
        self.in_flight.load(Ordering::SeqCst)
    }
}

/// Holds each task inside `status()` until the test releases it, so the test can count the
/// steps the executor has inside the task service at the same time.
#[derive(Default)]
struct Gate {
    held: std::sync::Mutex<Vec<oneshot::Sender<()>>>,
}

impl Gate {
    async fn hold(&self) {
        let (release, released) = oneshot::channel();
        self.held.lock().unwrap().push(release);
        released
            .await
            .expect("the gate releases every task it holds");
    }

    fn held(&self) -> usize {
        self.held.lock().unwrap().len()
    }

    fn release(&self) {
        for release in self.held.lock().unwrap().drain(..) {
            release
                .send(())
                .expect("a held task waits until it is released");
        }
    }
}

#[async_trait]
impl TaskService for MockTaskService {
    async fn submit(&self, req: SubmitRequest) -> Result<TaskId, TaskError> {
        let task_id = TaskId::new();
        self.submissions.lock().unwrap().push(SubmitRecord {
            agent_name: req.agent_name,
            task_id,
        });
        // Increment in-flight counter and update high-water mark.
        let prev = self.in_flight.fetch_add(1, Ordering::SeqCst);
        let current = prev + 1;
        self.max_concurrent.fetch_max(current, Ordering::SeqCst);
        Ok(task_id)
    }

    async fn status(&self, id: TaskId) -> Result<TaskSnapshot, TaskError> {
        // Extract what we need from the locks, then drop them before any await.
        let (agent_name, resp) = {
            let submissions = self.submissions.lock().unwrap();
            let record = submissions
                .iter()
                .find(|r| r.task_id == id)
                .ok_or(TaskError::NotFound(id))?;
            let agent_name = record.agent_name.clone();

            let responses = self.responses.lock().unwrap();
            let resp = responses
                .get(&agent_name)
                .ok_or(TaskError::NotFound(id))?
                .clone();

            (agent_name, resp)
        };
        // Both MutexGuards dropped here.

        // Simulate work: wait at the gate, or sleep for the configured delay.
        if let Some(gate) = &self.gate {
            gate.hold().await;
        } else if resp.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(resp.delay_ms)).await;
        }

        // Decrement in-flight counter now that the task is terminal.
        self.in_flight.fetch_sub(1, Ordering::SeqCst);

        let state = if resp.should_fail {
            TaskState::Failed
        } else {
            TaskState::Finished
        };

        Ok(TaskSnapshot {
            id,
            agent_name,
            state,
            progress_pct: None,
            created_at: chrono::Utc::now(),
            started_at: Some(chrono::Utc::now()),
            finished_at: Some(chrono::Utc::now()),
            error: if resp.should_fail {
                Some("mock failure".to_string())
            } else {
                None
            },
        })
    }

    async fn result(&self, id: TaskId, _stream: bool) -> Result<TaskResultStream, TaskError> {
        let submissions = self.submissions.lock().unwrap();
        let record = submissions
            .iter()
            .find(|r| r.task_id == id)
            .ok_or(TaskError::NotFound(id))?;

        let responses = self.responses.lock().unwrap();
        let resp = responses
            .get(&record.agent_name)
            .ok_or(TaskError::NotFound(id))?
            .clone();

        if resp.should_fail {
            return Err(TaskError::NotFound(id));
        }

        Ok(TaskResultStream::Inline(
            serde_json::to_string(&resp.output).unwrap(),
        ))
    }

    async fn cancel(&self, _id: TaskId) -> Result<(), TaskError> {
        Err(TaskError::Unimplemented)
    }

    async fn subscribe_events(
        &self,
        _id: TaskId,
        _from_seq: u64,
    ) -> Result<Pin<Box<dyn Stream<Item = TaskEvent> + Send>>, TaskError> {
        Err(TaskError::Unimplemented)
    }

    async fn list(&self, _filter: TaskFilter) -> Result<Vec<TaskSnapshot>, TaskError> {
        Err(TaskError::Unimplemented)
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub(crate) fn make_independent_steps(
    count: usize,
    delay_ms: u64,
    max_parallelism: u32,
) -> (PipelineSpec, HashMap<String, MockResponse>) {
    let mut steps = Vec::new();
    let mut responses = HashMap::new();

    for i in 0..count {
        let id = format!("S{}", i);
        let agent = format!("agent-{}", i);

        steps.push(StepSpec {
            id,
            agent: agent.clone(),
            input: json!({}),
            depends_on: vec![],
            retry: RetrySpec {
                max_attempts: 1,
                backoff: BackoffKind::Exponential,
                base_delay_ms: 1000,
            },
            timeout_secs: 1800,
            condition: None,
            on_failure: OnFailurePolicy::Fail,
        });

        responses.insert(
            agent,
            MockResponse {
                output: json!({"step": i}),
                should_fail: false,
                delay_ms,
            },
        );
    }

    let spec = PipelineSpec {
        name: "parallel-test".to_string(),
        version: "1.0".to_string(),
        global_timeout_secs: 3600,
        max_parallelism,
        steps,
    };

    (spec, responses)
}

/// Bound on driving a gated run to its next stop. A stop is an event, not a timer: the run
/// stops when every step it has started is held at the gate, which comes within the executor's
/// own state-file writes (three_independent_parallel took 0.37-1.02 s and
/// five_steps_parallelism_two 0.82-1.86 s on a loaded CI runner, 200 and 600 ms of it the old
/// per-step sleeps this harness replaced). The bound only turns a run that keeps waking itself
/// without stopping into a failure; it is not a timing assertion.
const HANG_GUARD: Duration = Duration::from_secs(60);

/// Records that a poll asked to be polled again.
struct WakeFlag(AtomicBool);

impl Wake for WakeFlag {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

enum Stop<T> {
    Finished(T),
    /// The run returned `Pending` without waking itself: it waits for an event from outside.
    Waiting,
}

/// Polls `run` until it finishes or waits for an event from outside it. A poll that returns
/// `Pending` without waking the waker it was given leaves the run waiting for something else to
/// wake it. Here that can only be the gate: the executor does no other waiting before a step's
/// task reaches `status()`, and its step and run timeouts (30 min, 1 h) are far off.
async fn drive<F: Future>(mut run: Pin<&mut F>) -> Stop<F::Output> {
    loop {
        let woken = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(Arc::clone(&woken));
        if let Poll::Ready(output) = run.as_mut().poll(&mut Context::from_waker(&waker)) {
            return Stop::Finished(output);
        }
        if !woken.0.load(Ordering::SeqCst) {
            return Stop::Waiting;
        }
        // The run woke itself (Tokio's cooperative budget, a yield): give the runtime a turn,
        // which renews the budget, and poll again.
        tokio::task::yield_now().await;
    }
}

/// Runs `spec` on a gated task service, one wave at a time: each time the run waits, the tasks
/// held at the gate are the steps the executor has inside the task service at once, in
/// place of wall-time bounds. Records their number, releases them, and polls on. Returns the
/// run's result and the size of each wave.
pub(crate) async fn run_in_waves(
    executor: &PipelineExecutor,
    mock: &MockTaskService,
    spec: PipelineSpec,
) -> (Result<PipelineId, PipelineError>, Vec<usize>) {
    let gate = mock.gate.as_ref().expect("a gated task service");
    let mut run = pin!(executor.run(spec));
    let mut waves = Vec::new();
    loop {
        let stop = tokio::time::timeout(HANG_GUARD, drive(run.as_mut()))
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "the run kept waking itself for {HANG_GUARD:?} without finishing or waiting \
                     at the gate; waves so far {waves:?}"
                )
            });
        match stop {
            Stop::Finished(result) => return (result, waves),
            Stop::Waiting => {
                let held = gate.held();
                let in_flight = mock.in_flight();
                assert!(
                    held > 0 && in_flight == held as u32,
                    "the run is waiting with {held} tasks held at the gate and {in_flight} \
                     submitted tasks unfinished (waves so far {waves:?}): it waits for \
                     something other than the gate"
                );
                waves.push(held);
                gate.release();
            }
        }
    }
}
