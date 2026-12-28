//! The sidecar-lock contention tests of `interactive_learning_init`: a schema step
//! refused by a held lock retries under the registered policy and finishes once the lock is
//! released. Split from `interactive_learning_init_tests.rs` to keep both under the 500-line
//! ceiling; `HANG_GUARD` is shared from there.

use anyhow::Result;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use tracing::span::{Attributes, Id, Record};

use super::interactive_learning_init::{initialize_governed_schemas, initialize_schemas};
use super::interactive_learning_init_tests::HANG_GUARD;

#[test]
fn interactive_pipeline_schema_initialization_uses_registered_retry_policy() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let db_path = crate::command::store_paths::learning_db_path_for_dir(temp_dir.path());
    std::fs::create_dir_all(db_path.parent().expect("learning db parent"))
        .expect("create learning db parent");
    let lock_path = temp_dir.path().join("registered-policy.lock");
    // The shortest no-progress window the guard accepts: with the lock held and no writer
    // progress, the pipeline step must end inside it. `max_attempts` is only the backoff ramp
    // length (archon_cozo::retry::backoff_steps), never an attempt limit — see the assertion
    // below for the contract this test actually pins.
    const REGISTERED_BUSY_WAIT: Duration = Duration::from_millis(500);
    let config = archon_cozo::CozoGuardConfig {
        max_attempts: 1,
        initial_backoff: Duration::ZERO,
        max_backoff: Duration::ZERO,
        write_lock_path: Some(lock_path.clone()),
        write_lock_wait: None,
        busy_wait: REGISTERED_BUSY_WAIT,
    };
    let db = archon_cozo::open_sqlite_guarded_instance(
        &db_path.to_string_lossy(),
        "test registered interactive policy",
        config,
    )
    .expect("open registered learning db")
    .db_arc();
    let held = HeldLock::hold(lock_path);
    let lock = held.lock.clone();
    let working_dir = temp_dir.path().to_owned();
    let (events, initialization) = spawn_probed(move || initialize_schemas(&working_dir, &db));

    // The lock stays held until the initialization reports its result (an event in place of
    // a 250 ms window).
    //
    // What the merged guard's contract is, and is not: `Contention::next` has no attempt limit
    // and no total clock — retries end only after one full `busy_wait` window passes with no
    // writer progress, and then as a typed `StoreBusy` pause
    // (`archon_cozo::contention`, `archon_cozo::guarded_run`, `archon_cozo::retry` module docs;
    // `CozoGuardConfig::max_attempts` is only the backoff ramp length). So the count this test
    // pins is the retry count the policy allows before the pause: while the lock is held and no
    // writer makes progress, the step may be refused and retried any number of times, and must
    // give up exactly once, inside one window. A second give-up, a give-up naming another lock,
    // or a step that never gives up all fail here.
    let deadline = Instant::now() + HANG_GUARD;
    let mut gave_up = Vec::new();
    let mut refusals = 0usize;
    let outcome = loop {
        match next_event(&events, deadline) {
            Ok(InitEvent::Logged(log)) => {
                if log.refusal_of(PIPELINE_SCHEMA_CONTEXT).is_some() {
                    refusals += 1;
                    // Every retry must land inside the registered window; a retry after it means
                    // a longer window (another policy) was in force.
                    assert!(
                        Instant::now() < deadline - HANG_GUARD + REGISTERED_BUSY_WAIT * 4,
                        "a retry followed the {REGISTERED_BUSY_WAIT:?} window"
                    );
                } else if log.message == PIPELINE_SCHEMA_GAVE_UP {
                    gave_up.push(log.error);
                }
            }
            Ok(InitEvent::Finished(schemas)) => break Ok(schemas),
            Err(error) => break Err(format!("no result while the lock was held ({error:?})")),
        }
    };
    held.release();
    let schemas = outcome.unwrap_or_else(|failure| {
        panic!(
            "the registered policy must end pipeline initialization inside its \
             {REGISTERED_BUSY_WAIT:?} no-progress window on the held lock {lock}: {failure}"
        )
    });
    initialization.join().expect("schema thread joins");
    assert!(
        !schemas.pipeline,
        "held registered lock must fail pipeline initialization"
    );
    assert!(
        gave_up.len() == 1 && gave_up[0].contains(&lock),
        "the pipeline step must give up exactly once, on the held registered lock {lock}: \
         {gave_up:?}"
    );
    assert!(
        refusals > 0,
        "the held lock must refuse the pipeline step at least once before it pauses: a \
         give-up with no refusal is not the contention policy being exercised"
    );
}

/// Refusals a schema step must report, each followed by a retry, while the lock is held.
const REFUSALS_WHILE_HELD: usize = 2;
const PIPELINE_SCHEMA_CONTEXT: &str = "initialize interactive pipeline learning schemas";
const PIPELINE_SCHEMA_GAVE_UP: &str = "Learning schema init failed; retrain may not work";
/// `initialize_governed_schemas` runs `ensure_learning_schema`, whose guarded `:create` writes
/// carry this context.
const GOVERNED_SCHEMA_CONTEXT: &str = "learning schema creation failed";
/// Emitted by `archon_cozo::run_guarded` when an attempt is refused and a retry is scheduled.
const LOCK_BUSY_RETRY: &str = "Cozo store busy; retrying guarded operation";

type Events<T> = mpsc::Receiver<InitEvent<T>>;

enum InitEvent<T> {
    /// An event the initialization thread logged.
    Logged(LogFields),
    /// The initialization thread's result.
    Finished(T),
}

/// Thread-scoped subscriber that reports each event logged on the initialization thread, so a
/// test can act on the guard's refusals of a held sidecar lock.
struct LockRefusalProbe<T>(mpsc::Sender<InitEvent<T>>);

#[derive(Default)]
struct LogFields {
    message: String,
    context: String,
    error: String,
}

impl LogFields {
    /// The refusal, when `run_guarded` logged this to schedule a retry of `context`.
    fn refusal_of(&self, context: &str) -> Option<String> {
        (self.message == LOCK_BUSY_RETRY && self.context == context).then(|| self.error.clone())
    }

    fn set(&mut self, field: &tracing::field::Field, value: String) {
        match field.name() {
            "message" => self.message = value,
            "context" => self.context = value,
            "error" => self.error = value,
            _ => {}
        }
    }
}

impl tracing::field::Visit for LogFields {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.set(field, value.to_owned());
    }

    // `message` and `error = %error` arrive here; the latter's Debug output is its Display.
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.set(field, format!("{value:?}"));
    }
}

impl<T: Send + 'static> tracing::Subscriber for LockRefusalProbe<T> {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.is_event()
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut log = LogFields::default();
        event.record(&mut log);
        // The receiver is gone only after the test has already failed.
        let _ = self.0.send(InitEvent::Logged(log));
    }
}

/// Runs `initialize` on a thread of its own under a `LockRefusalProbe`; its result is the
/// thread's last event.
fn spawn_probed<T: Send + 'static>(
    initialize: impl FnOnce() -> T + Send + 'static,
) -> (Events<T>, std::thread::JoinHandle<()>) {
    let (events_tx, events) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let probe = LockRefusalProbe(events_tx.clone());
        let result = tracing::subscriber::with_default(probe, initialize);
        events_tx
            .send(InitEvent::Finished(result))
            .expect("report schema initialization");
    });
    (events, thread)
}

fn next_event<T>(events: &Events<T>, deadline: Instant) -> Result<InitEvent<T>, RecvTimeoutError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    events.recv_timeout(remaining)
}

/// A sidecar lock the test holds from a thread of its own until `release`.
struct HeldLock {
    lock: String,
    /// Ends the hold.
    tx: mpsc::Sender<()>,
    holder: std::thread::JoinHandle<Result<()>>,
}

impl HeldLock {
    fn hold(lock_path: std::path::PathBuf) -> Self {
        let lock = lock_path.display().to_string();
        let (locked_tx, locked_rx) = mpsc::channel();
        let (tx, release_rx) = mpsc::channel();
        let holder = std::thread::spawn(move || {
            archon_cozo::with_write_lock(&lock_path, "test lock holder", || {
                locked_tx.send(()).expect("announce held lock");
                release_rx.recv().expect("release held lock");
                Ok(())
            })
        });
        if let Err(error) = locked_rx.recv_timeout(HANG_GUARD) {
            panic!("test lock holder never held the sidecar lock {lock}: {error:?}");
        }
        Self { lock, tx, holder }
    }

    fn release(self) {
        self.tx.send(()).expect("release lock");
        let held = self.holder.join().expect("lock holder joins");
        held.expect("lock holder succeeds");
    }
}

/// The synchronisation for the schema step whose guarded writes carry `context`: keeps
/// `held` until the step has been refused by it, and has scheduled a retry, REFUSALS_WHILE_HELD
/// times; releases it; returns the step's result. Fails if the step finished while the lock was
/// held or a refusal does not name the lock.
fn release_after_refusals<T>(events: &Events<T>, context: &str, held: HeldLock) -> T {
    let lock = held.lock.clone();
    let deadline = Instant::now() + HANG_GUARD;
    let mut refusals = Vec::new();
    let mut finished_while_held = false;
    while refusals.len() < REFUSALS_WHILE_HELD && !finished_while_held {
        match next_event(events, deadline) {
            Ok(InitEvent::Logged(log)) => refusals.extend(log.refusal_of(context)),
            Ok(InitEvent::Finished(_)) => finished_while_held = true,
            Err(error) => panic!("sidecar lock {lock} never refused step {context:?}: {error:?}"),
        }
    }
    while let Ok(event) = events.try_recv() {
        finished_while_held |= matches!(event, InitEvent::Finished(_));
    }
    held.release();

    assert!(
        !finished_while_held,
        "step {context:?} must wait for the held sidecar lock {lock}; refusals: {refusals:?}"
    );
    assert!(
        refusals.iter().all(|error| error.contains(&lock)),
        "every refusal of step {context:?} must name the held sidecar lock {lock}: {refusals:?}"
    );
    let deadline = Instant::now() + HANG_GUARD;
    let mut late_refusals = 0;
    let finished = loop {
        match next_event(events, deadline) {
            Ok(InitEvent::Logged(log)) => late_refusals += log.refusal_of(context).iter().count(),
            Ok(InitEvent::Finished(result)) => break Ok(result),
            Err(error) => break Err(error),
        }
    };
    finished.unwrap_or_else(|error| {
        panic!(
            "step {context:?} did not finish after the sidecar lock {lock} was released \
             ({error:?}); {late_refusals} attempts were refused by it after the release"
        )
    })
}

fn open_learning_db(dir: &std::path::Path) -> (std::path::PathBuf, Arc<cozo::DbInstance>) {
    let db_path = crate::command::store_paths::learning_db_path_for_dir(dir);
    let db = archon_learning::cozo_guard::open_sqlite_guarded(
        &db_path.to_string_lossy(),
        "test interactive learning db",
    )
    .expect("open learning db");
    (db_path, db)
}

#[test]
fn interactive_learning_schema_initialization_waits_for_held_sidecar_lock() {
    let _learning_db_env_guard = crate::command::store_paths::LEARNING_DB_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let (db_path, db) = open_learning_db(temp_dir.path());
    let held = HeldLock::hold(archon_cozo::write_lock_path_for_db(&db_path));
    let working_dir = temp_dir.path().to_owned();
    let (events, initialization) = spawn_probed(move || initialize_schemas(&working_dir, &db));

    // A synchronisation point in place of the fixed 2 s hold: the lock is released only
    // after the pipeline step has been refused by it, and has scheduled a retry, twice.
    let result = release_after_refusals(&events, PIPELINE_SCHEMA_CONTEXT, held);
    initialization.join().expect("schema thread joins");
    assert!(
        result.pipeline,
        "pipeline schemas initialize after lock release"
    );
    assert!(
        result.governed,
        "governed schemas remain independently available"
    );
}

#[test]
fn interactive_governed_schema_initialization_waits_for_held_sidecar_lock() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let (db_path, db) = open_learning_db(temp_dir.path());
    let held = HeldLock::hold(archon_cozo::write_lock_path_for_db(&db_path));
    let config = archon_cozo::CozoGuardConfig::for_db_path(&db_path);
    let (events, initialization) = spawn_probed(move || initialize_governed_schemas(&db, &config));

    // The synchronisation in place of a 100 ms hold: the lock is released only after
    // the governed step has been refused by it, and has scheduled a retry, twice.
    let governed = release_after_refusals(&events, GOVERNED_SCHEMA_CONTEXT, held);
    initialization.join().expect("schema thread joins");
    assert!(governed, "governed schemas initialize after lock release");
}
