//! Integration tests for parallel dispatch within a DAG level.
//!
//! Uses a configurable mock [`TaskService`] with per-agent delays, or a gate
//! that holds each step until the test releases it, to verify concurrency
//! behaviour of [`PipelineExecutor`].

use std::sync::Arc;

use tempfile::TempDir;

use archon_pipeline::{PipelineExecutor, PipelineState, PipelineStateStore};

#[path = "executor_parallel/support.rs"]
mod support;
use support::*;

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// 3 independent steps, max_parallelism = 5: all 3 must be inside the task service at once.
/// The gate holds each step until the run waits on nothing else; the steps it then holds are
/// the steps the executor runs at once.
#[tokio::test]
async fn three_independent_parallel() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(PipelineStateStore::new(tmp.path()));

    let (spec, responses) = make_independent_steps(3, 0, 5);
    let mock = Arc::new(MockTaskService::gated(responses));
    let executor = PipelineExecutor::new(store.clone(), mock.clone());

    let (result, waves) = run_in_waves(&executor, &mock, spec).await;

    // Asserted on the waves the gate holds rather than wall time. The property
    // under test is that all 3 steps were dispatched together; a deadline says
    // so only indirectly, and says it wrongly on a loaded CI runner, where these
    // two tests took 1.7s and 1.1s against 500ms and 1200ms budgets and failed
    // for being on a slow machine.
    assert_eq!(
        waves,
        [3],
        "the 3 independent steps (max_parallelism 5) must all be inside the task service at \
         once; the steps held each time the run waited: {waves:?}"
    );
    assert_eq!(
        mock.max_concurrent(),
        3,
        "high-water mark of tasks between submit and terminal status"
    );
    let id = result.expect("pipeline should succeed");

    // Verify pipeline state.
    let run = store.load_state(id).expect("state should load");
    assert_eq!(run.state, PipelineState::Finished);

    for i in 0..3 {
        let step_id = format!("S{}", i);
        let step_run = run.steps.get(&step_id).expect("step should exist");
        assert_eq!(
            step_run.state,
            archon_pipeline::StepRunState::Finished,
            "step {} should be Finished",
            step_id
        );
    }
}

/// 5 independent steps, max_parallelism = 2: at most 2 inside the task service at once, and 2
/// at once while at least 2 are left, so 3 waves (2+2+1).
#[tokio::test]
async fn five_steps_parallelism_two() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(PipelineStateStore::new(tmp.path()));

    let (spec, responses) = make_independent_steps(5, 0, 2);
    let mock = Arc::new(MockTaskService::gated(responses));
    let executor = PipelineExecutor::new(store.clone(), mock.clone());

    let (result, waves) = run_in_waves(&executor, &mock, spec).await;

    let widest = waves.iter().copied().max().unwrap_or(0);
    assert!(
        widest <= 2,
        "max_parallelism 2: at most 2 steps may be inside the task service at once; the steps \
         held each time the run waited: {waves:?}"
    );
    assert_eq!(
        widest, 2,
        "max_parallelism 2: 2 steps must be inside the task service at once; the steps held \
         each time the run waited: {waves:?}"
    );
    assert_eq!(
        waves,
        [2, 2, 1],
        "max_parallelism 2 over 5 independent steps: waves of 2, 2 and 1"
    );
    assert_eq!(
        mock.max_concurrent(),
        2,
        "high-water mark of tasks between submit and terminal status (max_parallelism 2)"
    );
    let id = result.expect("pipeline should succeed");

    let run = store.load_state(id).expect("state should load");
    assert_eq!(run.state, PipelineState::Finished);
}

/// 10 independent steps, max_parallelism = 5.
/// Uses an AtomicU32 counter to track concurrent in-flight tasks.
/// Assert max concurrent never exceeds 5.
#[tokio::test]
async fn concurrency_cap_enforced() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(PipelineStateStore::new(tmp.path()));

    let (spec, responses) = make_independent_steps(10, 100, 5);
    let mock = Arc::new(MockTaskService::new(responses));
    let executor = PipelineExecutor::new(store.clone(), mock.clone());

    let id = executor.run(spec).await.expect("pipeline should succeed");

    // The mock tracks max concurrent in-flight tasks.
    let max_conc = mock.max_concurrent();
    assert!(
        max_conc <= 5,
        "max concurrent tasks should be <= 5, got {}",
        max_conc
    );

    let run = store.load_state(id).expect("state should load");
    assert_eq!(run.state, PipelineState::Finished);
}

/// 3 independent steps, max_parallelism = 1: strictly sequential, one step held at the gate
/// per wave.
#[tokio::test]
async fn parallelism_one_is_sequential() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(PipelineStateStore::new(tmp.path()));

    let (spec, responses) = make_independent_steps(3, 0, 1);
    let mock = Arc::new(MockTaskService::gated(responses));
    let executor = PipelineExecutor::new(store.clone(), mock.clone());

    let (result, waves) = run_in_waves(&executor, &mock, spec).await;

    assert_eq!(
        waves,
        [1, 1, 1],
        "max_parallelism 1 over 3 independent steps: one step inside the task service at a \
         time; the steps held each time the run waited: {waves:?}"
    );
    assert_eq!(
        mock.max_concurrent(),
        1,
        "max_parallelism = 1 must never have two steps in flight"
    );
    let id = result.expect("pipeline should succeed");

    let run = store.load_state(id).expect("state should load");
    assert_eq!(run.state, PipelineState::Finished);
}
