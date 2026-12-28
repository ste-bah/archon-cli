use anyhow::Result;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::interactive_learning_init::{
    BlockingInitialization, SchemaInitialization, initialize, initialize_schemas, initialize_with,
};

/// Bound on every wait in this file and in `interactive_learning_init_lock_tests`; each ends on
/// an event (a thread reporting, a refusal by a held lock, a runtime task's progress) that comes
/// within milliseconds. Each whole test took 0.10-2.14 s when measured. The bound only turns a
/// hang into a failure that names what never happened; it is not a timing assertion.
pub(super) const HANG_GUARD: Duration = Duration::from_secs(60);

fn open_and_initialize(working_dir: std::path::PathBuf) -> Result<BlockingInitialization> {
    let db_path = crate::command::store_paths::learning_db_path_for_dir(&working_dir);
    let config = archon_cozo::CozoGuardConfig::for_interactive_db_path(&db_path);
    let db = archon_cozo::open_sqlite_guarded_instance(
        &db_path.to_string_lossy(),
        "test interactive learning db",
        config,
    )?
    .db_arc();
    let schemas = initialize_schemas(&working_dir, db.as_ref());
    Ok(BlockingInitialization { db, schemas })
}

#[tokio::test(flavor = "current_thread")]
async fn interactive_learning_initialization_keeps_current_thread_runtime_responsive_while_open_blocks()
 {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let (open_entered_tx, open_entered_rx) = tokio::sync::oneshot::channel();
    let (release_open_tx, release_open_rx) = mpsc::channel();
    let (released_tx, released_rx) = mpsc::channel();

    let initialization = initialize_with(temp_dir.path(), move |working_dir| {
        open_entered_tx.send(()).expect("announce open boundary");
        // Held until a task on the test's runtime releases it (an event in place of a
        // 250 ms window). HANG_GUARD only bounds a runtime that never runs that task.
        released_tx
            .send(release_open_rx.recv_timeout(HANG_GUARD))
            .expect("report open release");
        open_and_initialize(working_dir)
    });
    // Polled by the same current-thread runtime as the initialization: it can release the open
    // only by running after the open boundary was entered and while it is held.
    let progress = async move {
        open_entered_rx.await.expect("open boundary entered");
        // The open stops listening only after its hang guard has already failed the test.
        let _ = release_open_tx.send(());
    };
    let (databases, ()) = tokio::join!(initialization, progress);

    let released = released_rx.recv().expect("open release result");
    assert!(
        released.is_ok(),
        "another Tokio task must progress while the database open is held; none did within the \
         {HANG_GUARD:?} hang guard ({released:?})"
    );
    assert!(databases.pipeline.is_some());
    assert!(databases.governed.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_learning_initialization_reuses_runtime_cache_handle() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let db_path = crate::command::store_paths::learning_db_path_for_dir(temp_dir.path());
    crate::runtime::learning_store::clear_for_tests(&db_path);
    let cached = crate::runtime::learning_store::acquire_for_dir(temp_dir.path())
        .expect("cached learning store");
    assert_eq!(
        archon_cozo::guarded_config_for(&cached).map(|config| config.max_attempts),
        Some(10),
        "runtime cache must bind the interactive retry policy",
    );

    let databases = initialize(temp_dir.path()).await;

    let pipeline = databases.pipeline.expect("pipeline schema available");
    let governed = databases.governed.expect("governed schema available");
    assert!(Arc::ptr_eq(&cached, &pipeline));
    assert!(Arc::ptr_eq(&cached, &governed));
    crate::runtime::learning_store::clear_for_tests(&db_path);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_learning_initialization_binds_guard_config() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let db_path = crate::command::store_paths::learning_db_path_for_dir(temp_dir.path());
    crate::runtime::learning_store::clear_for_tests(&db_path);

    let databases = initialize(temp_dir.path()).await;
    let governed = databases.governed.expect("governed schema available");

    assert_eq!(
        archon_cozo::guarded_config_for(&governed).and_then(|config| config.write_lock_path),
        Some(archon_cozo::write_lock_path_for_db(&db_path)),
    );
    crate::runtime::learning_store::clear_for_tests(&db_path);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_learning_initialization_opens_once_and_shares_db_instance() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let opens = Arc::new(AtomicUsize::new(0));
    let opens_for_init = Arc::clone(&opens);

    let databases = initialize_with(temp_dir.path(), move |working_dir| {
        opens_for_init.fetch_add(1, Ordering::SeqCst);
        open_and_initialize(working_dir)
    })
    .await;

    assert_eq!(opens.load(Ordering::SeqCst), 1, "database must open once");
    let pipeline = databases.pipeline.expect("pipeline schema available");
    let governed = databases.governed.expect("governed schema available");
    assert!(Arc::ptr_eq(&pipeline, &governed));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_learning_initialization_runs_on_blocking_thread() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let runtime_thread = std::thread::current().id();
    let initialization_thread = Arc::new(std::sync::Mutex::new(None));
    let initialization_thread_for_init = Arc::clone(&initialization_thread);

    let databases = initialize_with(temp_dir.path(), move |working_dir| {
        *initialization_thread_for_init
            .lock()
            .expect("initialization thread lock") = Some(std::thread::current().id());
        open_and_initialize(working_dir)
    })
    .await;

    assert!(databases.pipeline.is_some());
    assert!(databases.governed.is_some());
    assert_ne!(
        initialization_thread
            .lock()
            .expect("initialization thread lock")
            .expect("initializer called"),
        runtime_thread,
        "database and schema initialization must not run on the async runtime thread"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_learning_partial_schema_failure_retains_the_healthy_role() {
    let temp_dir = tempfile::tempdir().expect("temp dir");

    let databases = initialize_with(temp_dir.path(), move |working_dir| {
        let db_path = crate::command::store_paths::learning_db_path_for_dir(&working_dir);
        let config = archon_cozo::CozoGuardConfig::for_interactive_db_path(&db_path);
        let db = Arc::new(archon_cozo::open_sqlite_guarded(
            &db_path.to_string_lossy(),
            "test interactive learning db",
            &config,
        )?);
        Ok(BlockingInitialization {
            db,
            schemas: SchemaInitialization {
                pipeline: false,
                governed: true,
            },
        })
    })
    .await;

    assert!(databases.pipeline.is_none());
    assert!(databases.governed.is_some());
}

#[tracing_test::traced_test]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_learning_open_failure_warns_about_both_disabled_roles() {
    let temp_dir = tempfile::tempdir().expect("temp dir");

    let databases = initialize_with(temp_dir.path(), move |_| {
        Err(anyhow::anyhow!("test interactive learning db open failure"))
    })
    .await;

    assert!(databases.pipeline.is_none());
    assert!(databases.governed.is_none());
    assert!(logs_contain(
        "pipeline persistence and governed runtime evidence disabled"
    ));
}

#[tracing_test::traced_test]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_learning_schema_join_failure_warns_about_both_disabled_roles() {
    let temp_dir = tempfile::tempdir().expect("temp dir");

    let databases = initialize_with(temp_dir.path(), move |working_dir| {
        let _ = working_dir;
        panic!("test blocking task panic")
    })
    .await;

    assert!(databases.pipeline.is_none());
    assert!(databases.governed.is_none());
    assert!(logs_contain(
        "pipeline persistence and governed runtime evidence disabled"
    ));
}
