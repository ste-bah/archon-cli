use std::path::Path;
use std::sync::Arc;

use archon_core::hooks::{AggregatedHookResult, HookEvent, HookRegistry};

pub(crate) fn load_runtime_hook_registry(working_dir: &Path, disabled: bool) -> Arc<HookRegistry> {
    if disabled {
        return Arc::new(HookRegistry::disabled());
    }
    let Some(home_dir) = dirs::home_dir().filter(|p| p.is_absolute()) else {
        return Arc::new(HookRegistry::disabled());
    };
    Arc::new(HookRegistry::load_all(working_dir, &home_dir))
}

pub(crate) fn register_agent_session_hooks(
    registry: &Arc<HookRegistry>,
    session_id: &str,
    agent_def: Option<&archon_core::agents::definition::CustomAgentDefinition>,
) {
    let Some(def) = agent_def else {
        return;
    };
    if !registry.allows_agent_hooks(def) {
        return;
    }
    let Some(hooks_json) = def.hooks.as_ref() else {
        return;
    };
    match archon_core::agents::loader::parse_agent_hooks(hooks_json) {
        Ok(hook_pairs) => {
            for (event, config) in hook_pairs {
                registry.register_session_hook(session_id, event, config);
            }
            tracing::info!(agent = %def.agent_type, "registered agent session-scoped hooks");
        }
        Err(error) => {
            tracing::warn!(
                agent = %def.agent_type,
                %error,
                "failed to parse agent hooks"
            );
        }
    }
}

pub(crate) async fn fire_runtime_hook(
    registry: &Arc<HookRegistry>,
    event: HookEvent,
    working_dir: &Path,
    session_id: &str,
    payload: serde_json::Value,
) -> AggregatedHookResult {
    let result = registry
        .execute_hooks(event.clone(), payload, working_dir, session_id)
        .await;
    trace_ignored_runtime_hook_output(&event, &result);
    result
}

pub(crate) async fn fire_provider_resolve_hook(
    registry: &Arc<HookRegistry>,
    working_dir: &Path,
    session_id: &str,
    payload: ProviderResolveHookPayload<'_>,
) {
    let event = if payload.stage == "before_provider_resolve" {
        HookEvent::BeforeProviderResolve
    } else {
        HookEvent::AfterProviderResolve
    };
    fire_runtime_hook(
        registry,
        event,
        working_dir,
        session_id,
        serde_json::json!({
            "hook_event": payload.hook_event,
            "stage": payload.stage,
            "surface": payload.surface,
            "requested_provider": payload.requested_provider,
            "selected_provider": payload.selected_provider,
            "runtime_mode": payload.runtime_mode,
            "profile_id": payload.profile_id,
        }),
    )
    .await;
}

pub(crate) struct ProviderResolveHookPayload<'a> {
    pub(crate) hook_event: &'a str,
    pub(crate) stage: &'a str,
    pub(crate) surface: &'a str,
    pub(crate) requested_provider: &'a str,
    pub(crate) selected_provider: Option<&'a str>,
    pub(crate) runtime_mode: Option<&'a str>,
    pub(crate) profile_id: Option<&'a str>,
}

fn trace_ignored_runtime_hook_output(event: &HookEvent, result: &AggregatedHookResult) {
    if result.is_blocked()
        || result.updated_input.is_some()
        || result.updated_mcp_tool_output.is_some()
        || !result.updated_permissions.is_empty()
        || result.prevent_continuation
        || result.retry
    {
        tracing::warn!(
            hook_event = %event,
            "runtime lifecycle hook returned behaviour-changing output; ignored"
        );
    }
}

pub(crate) async fn fire_agent_profile_apply_hook(
    hooks_disabled: bool,
    event: archon_core::hooks::HookEvent,
    stage: &str,
    action: &str,
    source_id: &str,
    activate: bool,
    version_id: Option<&str>,
) {
    let working_dir = std::env::current_dir().unwrap_or_default();
    let registry = load_runtime_hook_registry(&working_dir, hooks_disabled);
    let hook_event = event.to_string();
    fire_runtime_hook(
        &registry,
        event,
        &working_dir,
        "agent-evolve",
        serde_json::json!({
            "hook_event": hook_event,
            "stage": stage,
            "profile_action": action,
            "source_id": source_id,
            "activate": activate,
            "version_id": version_id,
        }),
    )
    .await;
}

pub(crate) fn hooks_disabled(bare: bool, env: &archon_core::env_vars::ArchonEnvVars) -> bool {
    bare || env.disable_hooks
}

#[test]
fn workspace_trust_minimal_modes_skip_hooks() {
    use archon_core::cli_flags::resolve_flags;
    use archon_core::env_vars::load_env_vars_from;
    use clap::Parser;

    let root = tempfile::tempdir().unwrap();
    for (bare, disabled) in [(true, false), (false, true), (true, true), (false, false)] {
        let mut args = vec!["archon"];
        if bare {
            args.push("--bare");
        }
        let cli = crate::cli_args::Cli::try_parse_from(args).unwrap();
        let flags = resolve_flags(&cli.to_flag_input()).unwrap();
        let env = load_env_vars_from(&std::collections::HashMap::from([(
            "ARCHON_DISABLE_HOOKS".to_owned(),
            if disabled { "1" } else { "0" }.to_owned(),
        )]));
        let skip = hooks_disabled(flags.bare_mode, &env);
        assert_eq!(skip, bare || disabled);
        if skip {
            let registry = load_runtime_hook_registry(root.path(), skip);
            registry.reload().unwrap();
            assert_eq!(registry.hook_count(), 0);
        }
    }
}
