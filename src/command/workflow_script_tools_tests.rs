//! Tests for tool calls from inside a workflow script (#189 Phase 4).

use super::*;

#[cfg(unix)]
struct CargoJobsEnvGuard(Option<String>);

#[cfg(unix)]
impl CargoJobsEnvGuard {
    fn clear() -> Self {
        let previous = std::env::var("CARGO_BUILD_JOBS").ok();
        // SAFETY: the command test environment lock serializes process-env edits.
        unsafe { std::env::remove_var("CARGO_BUILD_JOBS") };
        Self(previous)
    }
}

#[cfg(unix)]
impl Drop for CargoJobsEnvGuard {
    fn drop(&mut self) {
        // SAFETY: the guard is held until this restoration completes.
        unsafe {
            match &self.0 {
                Some(value) => std::env::set_var("CARGO_BUILD_JOBS", value),
                None => std::env::remove_var("CARGO_BUILD_JOBS"),
            }
        }
    }
}

/// A rule matching every use of one tool. `"*"` is the wildcard the rule
/// matcher recognises; an empty pattern matches nothing.
fn rule(tool: &str) -> archon_permissions::rules::ToolRule {
    archon_permissions::rules::ToolRule {
        tool: tool.to_string(),
        pattern: "*".to_string(),
    }
}

fn envelope(name: &str, input: serde_json::Value) -> String {
    serde_json::json!({
        "id": format!("{name}#1"),
        "options": { "name": name, "input": input }
    })
    .to_string()
}

fn host() -> Arc<ScriptToolHost> {
    Arc::new(
        ScriptToolHost::new(
            std::env::temp_dir(),
            "script-tool-tests".to_string(),
            &archon_core::config::ArchonConfig::default(),
        )
        .expect("the tool host builds from config"),
    )
}

/// A run context with nothing installed on it, for the tests that assert on
/// what happens before any of the confinement layers can speak.
pub(super) fn context(session_id: &str) -> ToolContext {
    ToolContext {
        working_dir: std::env::temp_dir(),
        session_id: session_id.to_string(),
        mode: AgentMode::Normal,
        ..ToolContext::default()
    }
}

fn budget() -> Arc<std::sync::Mutex<ToolCallBudget>> {
    Arc::new(std::sync::Mutex::new(ToolCallBudget::default()))
}

/// The point of the phase: a script reads a file without a model round-trip.
#[tokio::test]
async fn a_script_can_read_a_file_directly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("hello.txt");
    std::fs::write(&path, "read-without-a-model").expect("write");

    let json = execute_run_tool(
        &host(),
        &budget(),
        &envelope(
            "Read",
            serde_json::json!({"file_path": path.to_string_lossy()}),
        ),
    )
    .await
    .expect("the call is answered");

    let response: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(response["is_error"], serde_json::json!(false), "{response}");
    assert!(
        response["content"]
            .as_str()
            .unwrap_or_default()
            .contains("read-without-a-model"),
        "{response}"
    );
}

/// The same, for the other half of the criterion.
#[tokio::test]
async fn a_script_can_grep_files_directly() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a.txt"), "needle-in-here").expect("write");

    let json = execute_run_tool(
        &host(),
        &budget(),
        &envelope(
            "Grep",
            serde_json::json!({"pattern": "needle", "path": dir.path().to_string_lossy()}),
        ),
    )
    .await
    .expect("the call is answered");

    let response: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert!(
        response["content"]
            .as_str()
            .unwrap_or_default()
            .contains("a.txt"),
        "{response}"
    );
}

// USER_DATA_ENV_LOCK is the std mutex the synchronous tests share; it is held to the
// end so the cleared cargo job variables cannot change under the awaited call.
#[allow(clippy::await_holding_lock)]
#[cfg(unix)]
#[tokio::test]
async fn script_bash_uses_project_layer_cargo_limits() {
    let _env_lock = crate::command::USER_DATA_ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _cargo_jobs = CargoJobsEnvGuard::clear();
    let project_build_jobs = archon_core::config::ArchonConfig::default()
        .tools
        .cargo
        .to_limits()
        .build_jobs
        + 1;
    let project = tempfile::tempdir().expect("project");
    std::fs::create_dir_all(project.path().join(".archon")).unwrap();
    std::fs::write(
        project.path().join(".archon/config.toml"),
        format!("[tools.cargo]\nbuild_jobs = {project_build_jobs}\nincremental = true\nresource_class = 'balanced'\n[[permissions.always_allow]]\ntool = 'Bash'\npattern = '*'\n"),
    )
    .unwrap();
    let config =
        archon_core::config_layers::load_layered_config(None, project.path(), None, None).unwrap();
    let host = Arc::new(
        ScriptToolHost::new(
            project.path().to_path_buf(),
            "script-cargo-limits".into(),
            &config,
        )
        .unwrap(),
    );

    let json = execute_run_tool(
        &host,
        &budget(),
        &envelope(
            "Bash",
            serde_json::json!({"command": "printf %s \"$CARGO_BUILD_JOBS\" # cargo"}),
        ),
    )
    .await
    .expect("the command is answered");
    let response: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(response["is_error"], serde_json::json!(false), "{response}");
    assert_eq!(
        response["content"],
        project_build_jobs.to_string(),
        "{response}"
    );
}

/// A name nothing serves has to say so, not return an empty success that a
/// script would read as "nothing matched".
#[tokio::test]
async fn an_unknown_tool_comes_back_as_a_failed_result() {
    let json = execute_run_tool(
        &host(),
        &budget(),
        &envelope("NoSuchTool", serde_json::json!({})),
    )
    .await
    .expect("an unknown tool is the script's problem, not the run's");

    let response: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(response["is_error"], serde_json::json!(true), "{response}");
    assert!(
        response["content"]
            .as_str()
            .unwrap_or_default()
            .contains("NoSuchTool"),
        "{response}"
    );
}

#[tokio::test]
async fn a_call_without_a_tool_name_fails_the_run() {
    let payload = serde_json::json!({"id": "x", "options": {"input": {}}}).to_string();

    let error = execute_run_tool(&host(), &budget(), &payload)
        .await
        .expect_err("a nameless call is a malformed script, not a failed tool");

    assert!(
        format!("{error}").contains("without a tool name"),
        "{error}"
    );
}

#[tokio::test]
async fn an_unreadable_payload_fails_the_run() {
    let error = execute_run_tool(&host(), &budget(), "{ not json")
        .await
        .expect_err("malformed payload");

    assert!(format!("{error}").contains("unreadable"), "{error}");
}

// Issue 299: the run totals these tests pinned (500 calls, 8 MiB) are gone;
// `workflow_script_tools_progress_tests.rs` covers what replaced them.

#[test]
fn a_budget_starts_empty() {
    let budget = ToolCallBudget::default();
    assert_eq!(budget.calls, 0);
    assert_eq!(budget.bytes, 0);
}

/// The gate is the same one a model-issued call passes. This asserts the wiring
/// exists at all: a checker that allowed everything would make the phase a
/// permission-escalation path.
#[tokio::test]
async fn a_denied_tool_is_refused_with_the_reason() {
    let checker = PermissionChecker::new(
        archon_permissions::mode::PermissionMode::Default,
        archon_permissions::rules::RuleSet {
            always_allow: vec![],
            always_deny: vec![rule("Bash")],
            always_ask: vec![],
        },
    );
    let host = ScriptToolHost {
        audited_writes: false,
        registry: archon_core::dispatch::create_default_registry(std::env::temp_dir(), None),
        checker,
        // Refused before anything executes, so no world is reached.
        context: context("denied-tool-test"),
    };

    let refusal = host
        .run(
            "denied#1",
            &RunToolRequest {
                name: "Bash".to_string(),
                input: serde_json::json!({"command": "echo hi"}),
            },
        )
        .await
        .expect_err("an always_deny rule must refuse");

    assert!(refusal.contains("Bash"), "{refusal}");
    assert!(refusal.contains("denied"), "{refusal}");
}

/// A script runs unattended. A decision meaning "confirm with the user" cannot
/// be answered, so it must refuse and say why rather than hang or allow.
#[tokio::test]
async fn a_tool_needing_confirmation_is_refused_because_nobody_can_answer() {
    let host = ScriptToolHost {
        audited_writes: false,
        registry: archon_core::dispatch::create_default_registry(std::env::temp_dir(), None),
        checker: PermissionChecker::new(
            archon_permissions::mode::PermissionMode::Default,
            archon_permissions::rules::RuleSet {
                always_allow: vec![],
                always_deny: vec![],
                always_ask: vec![rule("Write")],
            },
        ),
        // Refused before anything executes, so no world is reached.
        context: context("ask-tool-test"),
    };

    let refusal = host
        .run(
            "ask#1",
            &RunToolRequest {
                name: "Write".to_string(),
                input: serde_json::json!({"file_path": "x", "content": "y"}),
            },
        )
        .await
        .expect_err("an always_ask rule cannot be answered by a script");

    assert!(refusal.contains("nobody"), "{refusal}");
    assert!(
        refusal.contains("always_allow"),
        "the message must say how to permit it: {refusal}"
    );
}

/// A world, built here rather than borrowed from `archon_tui`: every
/// `src/command/workflow*.rs` file is destined for `archon-workflow`, which
/// must not require a terminal UI, and `workflow_crate_boundary_tests` enforces
/// that as a filename rule test files do not escape.
#[derive(Debug)]
struct AWorld;

impl archon_permissions::SandboxBackend for AWorld {
    fn check(
        &self,
        _tool: &str,
        _capability: archon_permissions::ToolCapability,
        _input: &serde_json::Value,
    ) -> Result<(), String> {
        Ok(())
    }

    fn terminal(
        &self,
        _request: &archon_permissions::SandboxTerminalRequest,
    ) -> archon_permissions::SandboxTerminal {
        archon_permissions::SandboxTerminal::Refused("this world hosts no shell".into())
    }

    fn scope_support(
        &self,
        _scope: archon_permissions::SandboxScope,
    ) -> archon_permissions::SandboxScopeSupport {
        archon_permissions::SandboxScopeSupport::Held
    }
}

/// Records the world its context named, so a test can ask what the host
/// actually handed the tool rather than what the host meant to.
#[derive(Debug)]
struct WorldProbe(Arc<std::sync::Mutex<Option<bool>>>);

#[async_trait::async_trait]
impl archon_tools::tool::Tool for WorldProbe {
    fn name(&self) -> &str {
        "WorldProbe"
    }

    fn description(&self) -> &str {
        "Reports whether its context carried an execution world."
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}})
    }

    fn capability(&self) -> archon_permissions::ToolCapability {
        archon_permissions::ToolCapability::EXECUTION
    }

    fn permission_level(&self, _input: &serde_json::Value) -> archon_tools::tool::PermissionLevel {
        archon_tools::tool::PermissionLevel::Safe
    }

    async fn execute(
        &self,
        _input: serde_json::Value,
        ctx: &ToolContext,
    ) -> archon_tools::tool::ToolResult {
        *self.0.lock().expect("lock") = Some(ctx.sandbox.is_some());
        archon_tools::tool::ToolResult::success("probed")
    }
}

/// The escape this closes. A script's tool call used to be built from
/// `ToolContext::default()`, which leaves `sandbox: None` — and `None` does not
/// mean "refuse", it means "the host". So `Bash` from a script ran unconfined
/// however `[sandbox]` was set, while the same call from an agent turn was
/// confined.
///
/// Asserted on the context the tool is actually given, not on the host's
/// fields: a test that reads `host.sandbox` back would pass even if `run` never
/// put it on the context, which is precisely the defect.
#[tokio::test]
async fn a_scripts_tool_call_runs_in_the_session_world_not_the_host() {
    let seen = Arc::new(std::sync::Mutex::new(None));
    let mut registry = archon_core::dispatch::ToolRegistry::new();
    registry.register(Box::new(WorldProbe(seen.clone())));

    let world: Arc<dyn archon_permissions::SandboxBackend> = Arc::new(AWorld);
    let host = ScriptToolHost {
        audited_writes: false,
        registry,
        checker: PermissionChecker::new(
            archon_permissions::mode::PermissionMode::default(),
            archon_permissions::rules::RuleSet {
                always_allow: vec![rule("WorldProbe")],
                always_deny: Vec::new(),
                always_ask: Vec::new(),
            },
        ),
        context: ToolContext {
            sandbox: Some(world),
            ..context("script-world-tests")
        },
    };

    host.run(
        "world#1",
        &RunToolRequest {
            name: "WorldProbe".to_string(),
            input: serde_json::json!({}),
        },
    )
    .await
    .expect("the probe runs");

    assert_eq!(
        *seen.lock().expect("lock"),
        Some(true),
        "the tool must be told which world it is in; None reads as the host"
    );
}

#[tokio::test]
async fn repository_audit_tool_host_rejects_mutation_outside_manifest_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = ScriptToolHost {
        audited_writes: false,
        registry: archon_core::dispatch::create_default_registry(dir.path().into(), None),
        checker: PermissionChecker::new(
            archon_permissions::mode::PermissionMode::BypassPermissions,
            Default::default(),
        ),
        context: ToolContext {
            working_dir: dir.path().into(),
            ..context("audit-tool")
        },
    };
    host.require_audited_writes();
    let response = host.run("unmanifested-write", &RunToolRequest {
        name: "Write".into(), input: serde_json::json!({"file_path":dir.path().join("new.txt"),"content":"unreviewed"}),
    }).await;
    assert!(
        response.is_err(),
        "runTool accepted a write outside the audit manifest path"
    );
    assert!(!dir.path().join("new.txt").exists());
}
