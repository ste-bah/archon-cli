// Setup and initialization functions extracted from main.rs.
//
// TASK #228 (post-cargo-fix): several helpers below are not currently
// invoked from main.rs but are kept as ready-to-use utilities for the
// in-progress runtime/launcher refactor. File-level allow(dead_code)
// silences the noise without flagging each individually.
#![allow(dead_code)]

use std::path::PathBuf;

use anyhow::Result;

use archon_core::config::default_config_path;
use archon_core::config_layers::ConfigLayer;
use archon_core::env_vars::{self, ArchonEnvVars};
use archon_core::logging::{init_logging, resolve_log_dir};

use crate::cli_args::Cli;

/// Parse `--setting-sources` names into [`ConfigLayer`] variants, warning on
/// unrecognised values.
pub fn parse_layer_filter(sources: &[String]) -> Vec<ConfigLayer> {
    sources
        .iter()
        .filter_map(|s| match s.as_str() {
            "user" => Some(ConfigLayer::User),
            "project" => Some(ConfigLayer::Project),
            "local" => Some(ConfigLayer::Local),
            other => {
                eprintln!("warning: unknown setting source: {other}");
                None
            }
        })
        .collect()
}

/// Strip `cache_control` keys from system prompt blocks when prompt caching
/// is disabled via `config.context.prompt_cache = false` (TASK-WIRE-003).
/// A no-op when `prompt_cache_enabled` is true.
pub fn strip_cache_control_if_disabled(
    blocks: &mut [serde_json::Value],
    prompt_cache_enabled: bool,
) {
    if prompt_cache_enabled {
        return;
    }
    for block in blocks.iter_mut() {
        if let Some(obj) = block.as_object_mut() {
            obj.remove("cache_control");
        }
    }
}

/// Initialize logging system and return the log directory.
/// The log guard is stored internally and will be dropped when the function returns,
/// but that's acceptable since the logging system is already initialized.
///
/// `ARCHON_DEBUG_LOG_DIR` wins over `ARCHON_LOG_DIR`, being the more deliberate
/// of the two. It was parsed into `ArchonEnvVars::debug_log_dir` and printed by
/// the env dump, but nothing anywhere read it — so setting it did nothing at
/// all, silently, while appearing in the documented list of knobs.
pub fn setup_logging(session_id: &str, log_level: &str) -> Result<PathBuf> {
    let log_dir = resolve_log_dir();

    init_logging(session_id, log_level, &log_dir)
        .map_err(|e| anyhow::anyhow!("logging init failed: {e}"))?;

    Ok(log_dir)
}

/// Resolve CLI flags and apply them to config (model override, log level, etc.).
/// Returns the resolved flags for later use.
pub fn resolve_cli_flags(
    cli: &Cli,
    config: &mut archon_core::config::ArchonConfig,
) -> archon_core::cli_flags::ResolvedFlags {
    use archon_core::cli_flags::resolve_flags;

    let resolved_flags = resolve_flags(&cli.to_flag_input()).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    // --model overrides config default model (higher priority than env var)
    if let Some(ref model) = resolved_flags.model {
        config.api.default_model = model.clone();
    }

    // --verbose bumps logging to trace
    if resolved_flags.verbose {
        config.logging.level = "trace".to_string();
    }

    // --debug sets debug-level logging with optional category filter
    if let Some(ref filter) = resolved_flags.debug {
        match filter {
            Some(categories) => {
                config.logging.level = format!(
                    "warn,{}",
                    categories
                        .split(',')
                        .map(|c| format!("{c}=debug"))
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
            None => {
                config.logging.level = "debug".to_string();
            }
        }
    }

    // ARCHON_LOG env var overrides log level (e.g. ARCHON_LOG=debug)
    if let Ok(log_level) = std::env::var("ARCHON_LOG")
        && !log_level.trim().is_empty()
    {
        config.logging.level = log_level.trim().to_string();
    }

    resolved_flags
}

// A second `setup_voice_pipeline` lived here, byte-for-byte the same wiring as
// the one in `command/tui_helpers.rs` except for the `yield_now`, and nothing
// called it: `main.rs` calls the other one. Two copies of a subsystem's
// startup path is one copy that can be fixed while the running one stays
// broken, which is exactly what had happened — both built a mock audio source
// (#192).

/// A test runner's declaration of poppler and Python, read by the dev-only PDF test gate.
pub(crate) const TEST_REQUIRE_PDF_TOOLS_ENV: &str = "ARCHON_TEST_REQUIRE_PDF_TOOLS";
/// Its declaration of the hybrid engine's packages; both are known so that archon won't warn.
pub(crate) const TEST_REQUIRE_PDF_PACKAGES_ENV: &str = "ARCHON_TEST_REQUIRE_PDF_PACKAGES";

/// ARCHON_* names owned outside archon-core: trading data, and the marker
/// a supervisor sets on host commands whose stderr renews its no-progress
/// window (`archon_shell::progress`).
pub(crate) fn extra_known_env_vars() -> Vec<&'static str> {
    crate::command::trading_data::trading_data_env::TRADING_ENV_VARS
        .iter()
        .copied()
        .chain([archon_shell::progress::SUPERVISED_ENV])
        .chain([
            archon_tools::workflow_resource_env::WORKFLOW_RESOURCE_CLASS_ENV,
            archon_tools::workflow_run_env::RUN_ID_ENV,
            archon_tools::ARCHON_CARGO_TARGET_DIR_ENV,
            archon_workflow::acceptance_scratch::SCRATCH_SITE_ROOT_ENV,
            archon_llm::replay::MODE_ENV,
            archon_llm::replay::DIR_ENV,
            crate::runtime::codex_app_server::APP_SERVER_URL_ENV,
        ])
        .chain([
            // Linked features and build metadata use the same warning registry.
            crate::command::workflow_host_command_logic::BUILD_FINGERPRINT_ENV,
            archon_world_model::schema::BUILD_SHA_ENV,
            archon_llm::tokens_codex::CODEX_AUTH_FILE_ENV,
            archon_llm::tokens::CREDENTIALS_FILE_ENV,
            archon_docs::BATCH_MAX_ENV,
            archon_docs::BATCH_MIN_ENV,
            crate::command::topology_lint::fidelity_store::SOURCES_DIGEST_ENV,
            archon_docs::marker_source::CPU_TIMEOUT_SECS_ENV,
            archon_docs::marker_source::GPU_TIMEOUT_SECS_ENV,
            archon_docs::marker_source::PAGE_OCR_ENV,
            archon_docs::marker_source::EQUATION_TRIM_ENV,
            archon_docs::pdf::PDFINFO_BIN_ENV,
            // The PDF-native / admissibility route's variables. Every one
            // is referenced by constant: `workflow_host_environment_source_tests` requires that
            // this function names no bare literal, and a constant is what keeps a rename honest.
            // Their meanings: docs/ingestion/native-extraction-environment.md.
            archon_docs::pdf_native_source::SCRIPT_ENV,
            archon_docs::pdf_native_source::PYTHON_ENV,
            archon_docs::pdf_native_source::TIMEOUT_SECS_ENV,
            archon_docs::pdf_native_source::JOBS_ENV,
            archon_docs::pdf_native_source::ORT_THREADS_ENV,
            archon_docs::pdf_native_source::EQUATIONS_DIR_ENV,
            archon_docs::pdf_native_source::VENV_ENV,
            archon_docs::admissibility::ADMISSIBILITY_ENV,
            archon_docs::ocr::quality::QUALITY_FLOOR_ENV,
            archon_docs::ocr::quality::ARBITER_ENV,
            archon_docs::two_up::FORCE_TWO_UP_ENV,
            archon_docs::two_up::SEED_FILE_ENV,
            TEST_REQUIRE_PDF_TOOLS_ENV,
            TEST_REQUIRE_PDF_PACKAGES_ENV,
            archon_plugin::build_environment::RECHECK_SYMLINK_PRIVILEGE_ENV,
            archon_observability::transport::MIN_FREE_BYTES_ENV,
            archon_tui::terminal::keyboard::ENHANCEMENT_ENV,
            archon_tui::keylog::LOG_KEYS_ENV,
            archon_workflow::v2::write::SCOPE_DISCOVERY_ENV,
        ])
        .chain(
            crate::command::workflow_test_seams::known_env_vars()
                .iter()
                .copied(),
        )
        .collect()
}

/// Load environment variables and warn about unrecognized ARCHON_* vars.
pub fn load_env_vars() -> ArchonEnvVars {
    let env_vars = env_vars::load_env_vars();
    let all_env: std::collections::HashMap<String, String> = std::env::vars().collect();
    let unrecognized =
        env_vars::warn_unrecognized_archon_vars(&all_env, &crate::setup::extra_known_env_vars());
    for var_name in &unrecognized {
        eprintln!("warning: unrecognized environment variable: {var_name}");
    }
    env_vars
}

/// Load and merge config from file, CLI settings, and environment overrides.
pub fn load_config(
    env_vars: &ArchonEnvVars,
    cli: &Cli,
) -> Result<(archon_core::config::ArchonConfig, std::path::PathBuf)> {
    let config_path = env_vars
        .config_dir
        .as_ref()
        .map(|d| d.join("config.toml"))
        .unwrap_or_else(default_config_path);

    let layer_filter: Option<Vec<ConfigLayer>> =
        cli.setting_sources.as_ref().map(|s| parse_layer_filter(s));

    let working_dir_for_config = std::env::current_dir().unwrap_or_default();
    let mut config = archon_core::config_layers::load_layered_config(
        Some(&config_path),
        &working_dir_for_config,
        cli.settings.as_deref(),
        layer_filter.as_deref(),
    )?;

    // Apply env var overrides on top of config file
    env_vars::apply_env_overrides(&mut config, env_vars);

    // #178: the cost estimator is reachable from the TUI event loop, the status
    // line and two slash commands, none of which carry configuration. This is
    // the one point where the merged config exists and every one of them is
    // downstream, so `[context.model_pricing]` is installed here.
    archon_core::cost::install_pricing_overrides(config.context.model_pricing.clone());

    Ok((config, config_path))
}

#[cfg(test)]
mod strict_config_tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn missing_explicit_settings_file_propagates_instead_of_defaulting() {
        let root = tempfile::tempdir().unwrap();
        let mut cli = Cli::try_parse_from(["archon"]).unwrap();
        cli.setting_sources = Some(Vec::new());
        cli.settings = Some(root.path().join("missing.toml"));
        let env = env_vars::load_env_vars_from(&std::collections::HashMap::new());

        let error = load_config(&env, &cli).expect_err("missing explicit settings must propagate");

        assert!(error.to_string().contains("could not be read"), "{error:#}");
    }

    #[test]
    fn malformed_explicit_settings_file_propagates_instead_of_defaulting() {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path().join("malformed.toml");
        std::fs::write(&settings, "[workflow\ninvalid = true").unwrap();
        let mut cli = Cli::try_parse_from(["archon"]).unwrap();
        cli.setting_sources = Some(Vec::new());
        cli.settings = Some(settings);
        let env = env_vars::load_env_vars_from(&std::collections::HashMap::new());

        let error = load_config(&env, &cli).expect_err("malformed settings must propagate");

        assert!(
            error.to_string().contains("could not be parsed"),
            "{error:#}"
        );
    }

    #[test]
    fn invalid_selected_layer_propagates_instead_of_defaulting() {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path().join("invalid.toml");
        std::fs::write(&settings, "[subagent]\nmax_concurrent = 'many'\n").unwrap();
        let mut cli = Cli::try_parse_from(["archon"]).unwrap();
        cli.setting_sources = Some(Vec::new());
        cli.settings = Some(settings);
        let env = env_vars::load_env_vars_from(&std::collections::HashMap::new());

        let error = load_config(&env, &cli).expect_err("invalid config must propagate");

        assert!(error.to_string().contains("invalid type"), "{error:#}");
    }
}

/// Log startup information about memory and prompt cache settings.
pub fn log_startup_info(config: &archon_core::config::ArchonConfig, session_id: &str) {
    tracing::info!(
        "Archon CLI v{} started, session {session_id}",
        env!("CARGO_PKG_VERSION")
    );
    if config.memory.enabled {
        tracing::info!("memory.enabled=true: memory tools + graph injection ACTIVE");
    } else {
        tracing::info!("memory.enabled=false: memory tools and graph injection DISABLED");
    }
    if config.context.prompt_cache {
        tracing::info!("context.prompt_cache=true: cache_control hints ACTIVE");
    } else {
        tracing::info!("context.prompt_cache=false: cache_control hints DISABLED");
    }
    tracing::debug!(
        "context: compact_threshold={}, max_tokens={:?}",
        config.context.compact_threshold,
        config.context.max_tokens,
    );
}

/// Generate a new session ID.
pub fn generate_session_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod extra_known_env_tests {
    #[test]
    fn archon_owned_child_environment_names_are_recognized() {
        let known_names = [
            archon_tools::workflow_resource_env::WORKFLOW_RESOURCE_CLASS_ENV,
            archon_workflow::acceptance_scratch::SCRATCH_SITE_ROOT_ENV,
            archon_tools::workflow_run_env::RUN_ID_ENV,
            archon_tools::ARCHON_CARGO_TARGET_DIR_ENV,
            archon_shell::progress::SUPERVISED_ENV,
            archon_core::env_vars::HOOK_SESSION_ID_ENV,
            archon_core::env_vars::HOOK_CWD_ENV,
            archon_core::env_vars::HOOK_EVENT_ENV,
            "ARCHON_TOOL_CHILD",
            "ARCHON_MEMORY_EMBEDDING_BASE_URL",
            "ARCHON_MEMORY_EMBEDDING_MODEL",
            crate::runtime::codex_app_server::APP_SERVER_URL_ENV,
            archon_llm::replay::MODE_ENV,
            archon_llm::replay::DIR_ENV,
        ];
        for name in known_names {
            let env = [(name.to_string(), "1".to_string())].into();
            let unrecognized = archon_core::env_vars::warn_unrecognized_archon_vars(
                &env,
                &super::extra_known_env_vars(),
            );
            assert!(unrecognized.is_empty(), "{name} was reported unrecognized");
        }

        let env = [("ARCHON_FOO_UNKNOWN".to_string(), "1".to_string())].into();
        let unrecognized = archon_core::env_vars::warn_unrecognized_archon_vars(
            &env,
            &super::extra_known_env_vars(),
        );
        assert_eq!(unrecognized, vec!["ARCHON_FOO_UNKNOWN".to_string()]);
    }

    /// Every PDF-native and admissibility variable the route reads is
    /// registered, so a start with one of them set emits no "unrecognized environment variable"
    /// warning. This fails on the tree before the registration with all eleven names returned.
    #[test]
    fn the_pdf_native_and_admissibility_variables_are_recognized() {
        let names = [
            archon_docs::pdf_native_source::SCRIPT_ENV,
            archon_docs::pdf_native_source::PYTHON_ENV,
            archon_docs::pdf_native_source::TIMEOUT_SECS_ENV,
            archon_docs::pdf_native_source::JOBS_ENV,
            archon_docs::pdf_native_source::ORT_THREADS_ENV,
            archon_docs::pdf_native_source::EQUATIONS_DIR_ENV,
            archon_docs::admissibility::ADMISSIBILITY_ENV,
            archon_docs::ocr::quality::QUALITY_FLOOR_ENV,
            archon_docs::ocr::quality::ARBITER_ENV,
            archon_docs::two_up::FORCE_TWO_UP_ENV,
            archon_docs::two_up::SEED_FILE_ENV,
        ];
        assert_eq!(names.len(), 11, "eleven names, not seven");
        let env: std::collections::HashMap<String, String> = names
            .iter()
            .map(|name| ((*name).to_string(), "1".to_string()))
            .collect();
        let unrecognized = archon_core::env_vars::warn_unrecognized_archon_vars(
            &env,
            &super::extra_known_env_vars(),
        );
        assert!(
            unrecognized.is_empty(),
            "these port variables would warn as unrecognized: {unrecognized:?}"
        );
        // The control: the check can still fail, so a green run means the registration works.
        let unknown: std::collections::HashMap<String, String> =
            [("ARCHON_NOT_A_PORT_VARIABLE".to_string(), "1".to_string())].into();
        assert_eq!(
            archon_core::env_vars::warn_unrecognized_archon_vars(
                &unknown,
                &super::extra_known_env_vars()
            ),
            vec!["ARCHON_NOT_A_PORT_VARIABLE".to_string()]
        );
    }

    /// The native PDF route's variables under the names a user sets and
    /// `docs/ingestion/native-extraction-environment.md` documents, each with its meaning. The
    /// test above reads the constants; this one holds the constants to these names, so a constant
    /// renamed in `archon-docs` (the documented name would then warn at start-up) fails here.
    #[test]
    fn the_native_route_variables_are_registered_under_their_documented_names() {
        let documented = [
            (
                "ARCHON_PDF_NATIVE_SCRIPT",
                "the sidecar script; set, the only place looked",
            ),
            ("ARCHON_PDF_NATIVE_PYTHON", "the sidecar's interpreter"),
            (
                "ARCHON_PDF_NATIVE_TIMEOUT_SECS",
                "bound on one sidecar run, seconds (300)",
            ),
            (
                "ARCHON_PDF_NATIVE_JOBS",
                "sidecars a run keeps going at once",
            ),
            (
                "ARCHON_PDF_NATIVE_ORT_THREADS",
                "ONNX Runtime threads per sidecar",
            ),
            (
                "ARCHON_ADMISSIBILITY",
                "admission gate: enforce (default), warn, off",
            ),
            (
                "ARCHON_EQUATIONS_DIR",
                "experimental: equation-pass records; unset, nothing",
            ),
            ("ARCHON_PDF_NATIVE_VENV", "the install scripts' venv"),
            ("ARCHON_MARKER_PAGE_OCR", "Marker: off re-reads no page"),
            ("ARCHON_MARKER_EQUATION_TRIM", "Marker: off, no trim"),
        ];
        let known = super::extra_known_env_vars();
        for (name, meaning) in documented {
            let env = [(name.to_string(), "1".to_string())].into();
            let unrecognized = archon_core::env_vars::warn_unrecognized_archon_vars(&env, &known);
            assert!(
                unrecognized.is_empty(),
                "{name} ({meaning}) would warn as unrecognized at start-up"
            );
        }
        // The control: an unregistered name of the same family still warns.
        let env = [("ARCHON_PDF_NATIVE_NOT_READ".to_string(), "1".to_string())].into();
        assert_eq!(
            archon_core::env_vars::warn_unrecognized_archon_vars(&env, &known),
            vec!["ARCHON_PDF_NATIVE_NOT_READ".to_string()]
        );
    }

    #[test]
    fn the_supervised_progress_marker_is_not_reported_unrecognized() {
        let env: std::collections::HashMap<String, String> = [
            (
                archon_shell::progress::SUPERVISED_ENV.to_string(),
                "1".to_string(),
            ),
            ("ARCHON_NOT_A_REAL_SETTING".to_string(), "1".to_string()),
        ]
        .into();
        let unrecognized = archon_core::env_vars::warn_unrecognized_archon_vars(
            &env,
            &super::extra_known_env_vars(),
        );
        assert_eq!(unrecognized, vec!["ARCHON_NOT_A_REAL_SETTING".to_string()]);
    }
}
