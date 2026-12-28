//! Per-check repair: only named entries change, the chain republishes whole.

use std::collections::BTreeMap;

use super::test_fixture::{
    FrozenSet, assert_only_named_entries_changed, assert_skeleton_only_rebound,
    frozen_set_proven as frozen_set,
};
use super::*;
use crate::command::workflow_task_set::executability::HostProbe;
use crate::command::workflow_task_set::reauthor::test_client::{
    ScriptedAuthorJudge, command_entry,
};

#[test]
fn saved_candidates_hash_the_passability_judge_and_audit_sources() {
    let names = crate::command::workflow_task_set::reauthor::cache::PROMPT_AND_JUDGE_SOURCES
        .iter()
        .map(|(name, _)| *name)
        .collect::<BTreeSet<_>>();
    for name in [
        "workflow_acceptance_passability.rs",
        "workflow_acceptance_passability_judge.rs",
        "workflow_acceptance_passability_audit.rs",
        "workflow_acceptance_passability_evidence.rs",
    ] {
        assert!(names.contains(name), "missing source digest input: {name}");
    }
}

fn request<'a>(set: &'a FrozenSet, ids: &'a BTreeSet<String>) -> ReauthorRequest<'a> {
    ReauthorRequest {
        project_root: set.project.path(),
        tasks_root: &set.tasks,
        prd_path: &set.prd,
        ids,
        gate: set.gate(),
        trigger: "test",
    }
}

#[path = "workflow_acceptance_republish_cache_tests.rs"]
mod cache_tests;

#[path = "workflow_acceptance_reauthor_judge_key_tests.rs"]
mod judge_key_tests;

#[cfg(all(test, unix))]
#[path = "workflow_acceptance_republish_replay_tests.rs"]
mod replay_tests;

#[cfg(all(test, unix))]
#[path = "workflow_acceptance_reauthor_site_program_tests.rs"]
mod site_program_tests;

pub(super) fn ids(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|id| id.to_string()).collect()
}

#[tokio::test]
async fn reauthor_republishes_contract_lock_skeleton_and_pin_as_one_verified_chain() {
    let set = frozen_set(&[
        ("AC-F-001", "jq -e '.a == true' out.json", true),
        ("AC-F-002", "jq -e '.b == true' out.json", false),
        ("AC-F-003", "jq -e '.c == true' out.json", true),
    ]);
    let before = set.contract_bytes();
    let skeleton_before = std::fs::read(set.tasks.join(TASK_SKELETON_FILE)).unwrap();
    let old_pin = set.pin();
    let named = ids(&["AC-F-002"]);
    let client = ScriptedAuthorJudge::new(
        |entry, _| command_entry(entry, "jq -e '.b == true and .d == 1' out.json"),
        |_, _| true,
    );
    let scope = AuthorScope::for_task_set_without_cache(set.project.path(), &set.tasks, &set.prd)
        .expect("the task set's repository record is believed");
    let result = reauthor_and_republish(&client, request(&set, &named), &scope)
        .await
        .expect("repair publishes");
    assert_only_named_entries_changed(&before, &set.contract_bytes(), &named);
    assert_skeleton_only_rebound(
        &skeleton_before,
        &std::fs::read(set.tasks.join(TASK_SKELETON_FILE)).unwrap(),
    );
    let pin = set.pin();
    assert_ne!(pin.acceptance_digest, old_pin.acceptance_digest);
    assert_eq!(pin.freeze_event_id, result.freeze_event_id);
    assert_eq!(pin.skeleton_digest, result.skeleton_digest);
    assert!(
        result.skeleton_digest.is_some(),
        "the skeleton is re-chained in the same step"
    );
    validate_full_chain(&set.tasks, &pin).expect("the whole chain verifies with no follow-up");
    let skeleton: TaskSkeleton =
        serde_json::from_slice(&std::fs::read(set.tasks.join(TASK_SKELETON_FILE)).unwrap())
            .unwrap();
    assert_eq!(skeleton.acceptance_digest, pin.acceptance_digest);
    assert!(non_accepted_ids(&set.contract()).is_empty());
    assert!(
        !set.tasks.join("acceptance-reauthor-candidates").exists(),
        "published ledger consumes its saved candidates"
    );
    let archive_root = set.tasks.join("acceptance-reauthor-candidates-consumed");
    let archived = std::fs::read_dir(&archive_root)
        .expect("published candidates are archived")
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().is_some_and(|name| name != "passability"))
        .expect("one publish archive beside the audit directory");
    let archived_record = std::fs::read_dir(archived)
        .unwrap()
        .next()
        .expect("the consumed candidate is preserved")
        .unwrap()
        .path();
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(archived_record).unwrap()).unwrap();
    assert_eq!(record["candidate"]["id"], "AC-F-002");
    assert_eq!(record["candidate"]["judgment"]["verdict"], "accepted");
    assert_eq!(
        *client.resolved_agents.lock().unwrap(),
        vec![archon_core::agents::harness::ACCEPTANCE_REAUTHOR_AGENT.to_string()],
        "the CLI re-author launches a key the agent registry resolves in every project"
    );
}

#[tokio::test]
async fn setup_path_finding_retries_one_check_and_republishes_its_siblings() {
    let mut set = frozen_set(&[
        ("AC-F-101", "test -f missing-a", false),
        ("AC-F-102", "test -f missing-b", false),
        ("AC-F-103", "test -f missing-c", false),
    ]);
    for name in ["a", "b", "c"] {
        let path = set.project.path().join(format!("data/{name}.txt"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "ready").unwrap();
    }
    crate::command::workflow_task_set::passability_tests_support::commit_project(
        set.project.path(),
    );
    set.probe = HostProbe::at(
        set.project.path().to_path_buf(),
        set.project.path().to_path_buf(),
        None,
    )
    .with_baseline(
        super::super::executability::Baseline::head_of(set.project.path())
            .expect("the fixture has a pre-implementation tree"),
    );

    let client = ScriptedAuthorJudge::new(
        |entry, attempt| {
            let id = entry["id"].as_str().unwrap();
            let command = match (id, attempt) {
                ("AC-F-101", _) => "test -f data/a.txt",
                ("AC-F-102", 1) => "cd ../missing-project && test -f data/b.txt",
                ("AC-F-102", _) => "test -f data/b.txt",
                ("AC-F-103", _) => "test -f data/c.txt",
                _ => unreachable!(),
            };
            command_entry(entry, command)
        },
        |_, _| true,
    );
    let scope = AuthorScope::for_task_set_without_cache(set.project.path(), &set.tasks, &set.prd)
        .expect("the task set's repository record is believed");
    let named = ids(&["AC-F-101", "AC-F-102", "AC-F-103"]);
    let result = reauthor_and_republish(&client, request(&set, &named), &scope)
        .await
        .expect("the setup-path finding returns to the author and siblings publish");

    let contract = set.contract();
    let commands = contract
        .acceptance
        .iter()
        .map(|entry| {
            let archon_workflow::task_set_contract::AcceptanceCheck::Command { command, .. } =
                &entry.check
            else {
                panic!("fixture entries are command checks")
            };
            (entry.id.as_str(), command.as_str())
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(commands["AC-F-101"], "test -f data/a.txt");
    assert_eq!(commands["AC-F-102"], "test -f data/b.txt");
    assert_eq!(commands["AC-F-103"], "test -f data/c.txt");
    assert_eq!(client.authored(), 4, "only B is authored again");
    let prompts = client.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 4);
    assert!(prompts[3].contains("AC-F-102"));
    assert!(prompts[3].contains("../missing-project"), "{}", prompts[3]);
    assert!(!result.acceptance_digest.is_empty());
    validate_full_chain(&set.tasks, &set.pin()).expect("republished chain verifies");
}

#[tokio::test]
async fn reauthor_refuses_an_unknown_check_and_writes_nothing() {
    let set = frozen_set(&[("AC-F-001", "jq -e '.a == true' out.json", false)]);
    let before = set.chain_bytes();
    let named = ids(&["AC-F-404"]);
    let client = ScriptedAuthorJudge::new(|entry, _| command_entry(entry, "true"), |_, _| true);
    let scope = AuthorScope::for_task_set_without_cache(set.project.path(), &set.tasks, &set.prd)
        .expect("the task set's repository record is believed");
    let error = reauthor_and_republish(&client, request(&set, &named), &scope)
        .await
        .expect_err("unknown id")
        .to_string();
    assert!(error.contains("not in the frozen contract"), "{error}");
    assert_eq!(set.chain_bytes(), before);
    assert_eq!(client.authored(), 0);
}

#[tokio::test]
async fn reauthor_refuses_to_leave_an_unnamed_refuted_check_published() {
    let set = frozen_set(&[
        ("AC-F-001", "jq -e '.a == true' out.json", false),
        ("AC-F-002", "jq -e '.b == true' out.json", false),
    ]);
    let before = set.chain_bytes();
    let named = ids(&["AC-F-001"]);
    let client = ScriptedAuthorJudge::new(|entry, _| command_entry(entry, "true"), |_, _| true);
    let scope = AuthorScope::for_task_set_without_cache(set.project.path(), &set.tasks, &set.prd)
        .expect("the task set's repository record is believed");
    let error = reauthor_and_republish(&client, request(&set, &named), &scope)
        .await
        .expect_err("AC-F-002 would stay refuted")
        .to_string();
    assert!(error.contains("AC-F-002"), "{error}");
    assert_eq!(set.chain_bytes(), before);
}

#[tokio::test]
async fn a_repair_the_judge_never_accepts_fails_bounded_and_writes_nothing() {
    let set = frozen_set(&[("AC-F-001", "jq -e '.a == true' out.json", false)]);
    let before = set.chain_bytes();
    let named = ids(&["AC-F-001"]);
    let client = ScriptedAuthorJudge::new(
        |entry, attempt| command_entry(entry, &format!("jq -e '.a{attempt}' out.json")),
        |_, _| false,
    );
    let scope = AuthorScope::for_task_set_without_cache(set.project.path(), &set.tasks, &set.prd)
        .expect("the task set's repository record is believed");
    let result = reauthor_and_republish(&client, request(&set, &named), &scope)
        .await
        .expect("a named refuted check remains pending");
    assert!(
        result.unproven.contains_key("AC-F-001"),
        "the named check remains pending: {result:?}"
    );
    assert!(!result.published);
    assert_eq!(set.chain_bytes(), before);
    assert_eq!(client.authored(), reauthor::REAUTHOR_ATTEMPTS);
}

#[test]
fn launch_is_refused_while_the_bound_contract_carries_a_refuted_check() {
    let set = frozen_set(&[
        ("AC-F-001", "jq -e '.a == true' out.json", true),
        ("AC-F-002", "jq -e '.b == true' out.json", false),
    ]);
    let error = refuse_unaccepted_launch(set.project.path(), &set.tasks)
        .expect_err("refuted check bound")
        .to_string();
    assert!(error.contains("refusing to launch"), "{error}");
    assert!(
        error.contains(&format!(
            "archon workflow freeze-acceptance --reauthor AC-F-002 --tasks {}",
            set.tasks.display()
        )),
        "{error}"
    );
    let clean = frozen_set(&[("AC-F-001", "jq -e '.a == true' out.json", true)]);
    refuse_unaccepted_launch(clean.project.path(), &clean.tasks)
        .expect("accepted contract launches");
}

/// The dry run of `--reauthor`: scripted author and judge, then proof that
/// only the named entry changed, the skeleton was only re-bound, and the whole
/// chain verifies with no follow-up.
async fn dry_run(project: &Path, tasks: &Path, prd: &Path, check: &str) {
    let before = std::fs::read(tasks.join(ACCEPTANCE_CONTRACT_FILE)).unwrap();
    let skeleton_before = std::fs::read(tasks.join(TASK_SKELETON_FILE)).unwrap();
    let named = ids(&[check]);
    // A generic rewrite: the same command with one more line. The scripted
    // judge reports the provider the freeze-time judge recorded.
    let contract: AcceptanceContract = serde_json::from_slice(&before).unwrap();
    let provider = contract.acceptance[0].judgment.sampling.as_ref().unwrap()["provider"]
        .as_str()
        .unwrap()
        .to_string();
    let client = ScriptedAuthorJudge::new(
        |entry, _| {
            let command = entry["check"]["command"].as_str().unwrap_or("true");
            command_entry(entry, &format!("{command}\n# dry-run re-author"))
        },
        |_, _| true,
    )
    .with_provider(&provider);
    let scope = AuthorScope::for_task_set_without_cache(project, tasks, prd)
        .expect("the task set's repository record is believed");
    // The probe runs checks in the copied project only, never in the
    // repository its repository.lock names.
    let probe = HostProbe::at(project.to_path_buf(), project.to_path_buf(), None).with_baseline(
        super::super::executability::Baseline::for_task_set(project, tasks)
            .expect("a recorded baseline"),
    );
    let request = ReauthorRequest {
        project_root: project,
        tasks_root: tasks,
        prd_path: prd,
        ids: &named,
        gate: ReauthorGate {
            probe: &probe,
            seeds: &super::test_fixture::NO_SEEDS,
        },
        trigger: "test",
    };
    let result = reauthor_and_republish(&client, request, &scope)
        .await
        .expect("dry-run repair publishes");
    let after = std::fs::read(tasks.join(ACCEPTANCE_CONTRACT_FILE)).unwrap();
    assert_only_named_entries_changed(&before, &after, &named);
    assert_skeleton_only_rebound(
        &skeleton_before,
        &std::fs::read(tasks.join(TASK_SKELETON_FILE)).unwrap(),
    );
    let pin: AcceptancePin =
        serde_json::from_slice(&std::fs::read(acceptance_pin_path(project, tasks)).unwrap())
            .unwrap();
    validate_full_chain(tasks, &pin).expect("skeleton chain verifies");
    eprintln!(
        "dry run: {check} re-authored; event={} acceptance={} skeleton={:?}; other entries byte-identical; full chain verifies",
        result.freeze_event_id, result.acceptance_digest, result.skeleton_digest
    );
}

/// A dry run may only ever write under a temporary directory.
fn assert_scratch(path: &Path) {
    let canonical = path
        .canonicalize()
        .map(archon_shell::paths::plain)
        .expect("dry-run path exists");
    let temp = std::env::temp_dir()
        .canonicalize()
        .map(archon_shell::paths::plain)
        .unwrap();
    assert!(
        canonical.starts_with(&temp)
            || canonical.starts_with("/private/tmp")
            || canonical.starts_with("/tmp"),
        "refusing a dry run outside a temporary directory: {}",
        canonical.display()
    );
}

/// Against a COPY of a real frozen task directory when
/// `ARCHON_REAUTHOR_DRY_RUN=<project>|<tasks dir>|<prd>|<check id>` names one
/// under a temporary directory (ids come from the environment, so no fixture
/// id lives in code); against a synthetic frozen set otherwise.
#[tokio::test]
async fn reauthor_dry_run_against_a_copied_task_directory() {
    let Ok(spec) = std::env::var("ARCHON_REAUTHOR_DRY_RUN") else {
        let set = frozen_set(&[
            ("AC-F-001", "jq -e '.a == true' out.json", true),
            ("AC-F-002", "jq -e '.b == true' out.json", false),
        ]);
        dry_run(set.project.path(), &set.tasks, &set.prd, "AC-F-002").await;
        return;
    };
    let parts = spec.split('|').collect::<Vec<_>>();
    let [project, tasks, prd, check] = parts.as_slice() else {
        panic!("ARCHON_REAUTHOR_DRY_RUN must be <project>|<tasks>|<prd>|<check id>");
    };
    let (project, tasks, prd) = (Path::new(project), Path::new(tasks), Path::new(prd));
    for path in [project, tasks, prd] {
        assert_scratch(path);
    }
    dry_run(project, tasks, prd, check).await;
}

#[path = "workflow_acceptance_republish_tests_b.rs"]
mod safety;

#[path = "workflow_acceptance_reauthor_stall_tests.rs"]
mod stall;

#[path = "workflow_acceptance_reauthor_passability_tests.rs"]
mod passability_pending;

#[path = "workflow_acceptance_republish_pending_tests.rs"]
mod judge_pending;

async fn gc_refused_publication(case: u8) {
    use archon_workflow::{
        LifecycleAction, LifecycleController, RunStatus, WorkflowSpec, WorkflowStore,
    };
    let set = frozen_set(&[
        ("AC-F-001", "jq -e '.a == true' out.json", true),
        ("AC-F-002", "jq -e '.b == true' out.json", false),
    ]);
    let before = set.contract_bytes();
    let store = WorkflowStore::project(set.project.path());
    let mut run = store
        .create_run(WorkflowSpec {
            schema: archon_workflow::spec::WORKFLOW_SCHEMA.into(),
            name: "publication".into(),
            task: "test".into(),
            target_repository_root: None,
            max_parallelism: 1,
            max_agents: 1,
            stages: Vec::new(),
            permissions: Default::default(),
            learning_hooks: Vec::new(),
        })
        .unwrap();
    run.status = RunStatus::Running;
    store.save_state(&run).unwrap();
    let generation = run.generation;
    let controller = LifecycleController::new(store.clone());
    controller
        .apply(
            &run.id,
            if case == 2 {
                LifecycleAction::Cancel
            } else {
                LifecycleAction::Pause
            },
        )
        .unwrap();
    if case == 0 {
        controller.apply(&run.id, LifecycleAction::Resume).unwrap();
    }
    let writer = archon_workflow::stage_write::StageWriter {
        store,
        run_id: run.id,
        owner: archon_workflow::control_pause::PauseOwner::Generation(generation),
    };
    let named = ids(&["AC-F-002"]);
    let client = ScriptedAuthorJudge::new(
        |entry, _| command_entry(entry, "jq -e '.b == true and .d == 1' out.json"),
        |_, _| true,
    );
    let scope = AuthorScope::for_task_set_without_cache(set.project.path(), &set.tasks, &set.prd)
        .expect("the task set's repository record is believed");
    let result = archon_workflow::stage_write::scope(
        writer,
        reauthor_and_republish(&client, request(&set, &named), &scope),
    )
    .await;
    assert!(
        result.is_err(),
        "a stopped executor published a repaired contract"
    );
    assert_eq!(set.contract_bytes(), before);
}
#[tokio::test]
async fn gc_obsolete_executor_cannot_republish_contract() {
    gc_refused_publication(0).await;
}
#[tokio::test]
async fn gc_paused_executor_cannot_republish_contract() {
    gc_refused_publication(1).await;
}
#[tokio::test]
async fn gc_cancelled_executor_cannot_republish_contract() {
    gc_refused_publication(2).await;
}
