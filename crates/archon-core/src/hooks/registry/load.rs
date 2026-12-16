use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use super::HookRegistry;
use crate::hooks::toml_loader;
use crate::hooks::types::{HookError, HookEvent, HookMatcher};

#[derive(Deserialize, Default)]
pub(super) struct SettingsJson {
    #[serde(default)]
    hooks: HashMap<HookEvent, Vec<HookMatcher>>,
}

impl HookRegistry {
    /// Remain inert on reload and even if a plugin registers a later callback.
    pub fn disabled() -> Self {
        Self {
            disabled: true,
            ..Self::new()
        }
    }

    pub fn allows_agent_hooks(
        &self,
        def: &crate::agents::definition::CustomAgentDefinition,
    ) -> bool {
        use crate::agents::definition::AgentSource;
        if self.disabled {
            return false;
        }
        let file = match &def.source {
            AgentSource::BuiltIn | AgentSource::User => return true,
            AgentSource::Project => format!(".archon/agents/custom/{}/meta.json", def.agent_type),
            AgentSource::Plugin(plugin) => {
                let Some(name) = def.agent_type.strip_prefix(&format!("{plugin}:")) else {
                    return false;
                };
                format!(".archon/plugins/{plugin}/agents/{name}/meta.json")
            }
        };
        def.hooks.as_ref().is_some_and(|hooks| {
            archon_policy::workspace::agent_hooks_allowed(&self.project_root, &file, hooks)
        })
    }

    /// Parse `.archon/settings.json` and populate from `"hooks"` field.
    /// Returns `Err` only on JSON parse failure.
    pub fn load_from_settings_json(json: &str) -> Result<Self, HookError> {
        let settings: SettingsJson = serde_json::from_str(json)
            .map_err(|e| HookError::JsonError(format!("settings.json parse error: {e}")))?;

        let registry = Self::new();
        for (event, matchers) in settings.hooks {
            registry.register_matchers(event, matchers, None);
        }
        Ok(registry)
    }

    /// Load user and policy hooks, adding project sources only with explicit trust.
    /// Deduplication: by `(event, hook_type, command)` -- later source wins.
    /// Stores project_root and home_dir for later `reload()` and `set_enabled()`.
    pub fn load_all(project_root: &Path, home_dir: &Path) -> Self {
        let files = archon_policy::workspace::approved_hook_files(project_root);
        let mut registry = Self::new();
        registry.project_trusted = std::sync::Mutex::new(files.is_some());
        registry.project_root = project_root.to_path_buf();
        registry.home_dir = home_dir.to_path_buf();

        let files = files.unwrap_or_default();
        let project_file = |name: &str| {
            files
                .get(&format!(".archon/{name}"))
                .or_else(|| files.get(&format!(".claude/{name}")))
        };
        if let Some(json) = project_file("settings.json")
            && let Ok(settings) = serde_json::from_str::<SettingsJson>(json)
        {
            for (event, matchers) in settings.hooks {
                registry.register_matchers(event, matchers, Some("project"));
            }
        }
        for (name, tag) in [
            ("hooks.toml", "user"),
            ("hooks.toml", "project"),
            ("hooks.local.toml", "local"),
            ("policy/hooks.toml", "policy"),
        ] {
            let settings = if matches!(tag, "project" | "local") {
                project_file(name).and_then(|s| toml_loader::parse_hooks_toml(s).ok())
            } else {
                let path = home_dir.join(".archon").join(name);
                let path = if path.exists() {
                    path
                } else {
                    home_dir.join(".claude").join(name)
                };
                toml_loader::load_hooks_from_toml(&path).ok()
            };
            for (event, matchers) in settings.unwrap_or_default() {
                registry.register_matchers(event, matchers, Some(tag));
            }
        }
        registry.deduplicate();
        if let Some(raw) = files.get(".archon/hooks.local.toml") {
            registry.load_overrides(raw);
        }
        registry
    }

    /// Re-load all hook sources from disk and replace internal state.
    /// Preserves the stored `project_root` and `home_dir`.
    pub fn reload(&self) -> Result<(), HookError> {
        if self.disabled || self.home_dir.as_os_str().is_empty() {
            return Ok(());
        }
        let mut trusted = self
            .project_trusted
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let fresh = Self::load_all(&self.project_root, &self.home_dir);

        // Replace entries
        let fresh_entries = fresh
            .entries
            .into_inner()
            .unwrap_or_else(|p| p.into_inner());
        let mut entries = self.entries.write().unwrap_or_else(|p| p.into_inner());
        *entries = fresh_entries;

        // Replace overrides
        let fresh_overrides = fresh
            .enabled_overrides
            .into_inner()
            .unwrap_or_else(|p| p.into_inner());
        let mut overrides = self
            .enabled_overrides
            .write()
            .unwrap_or_else(|p| p.into_inner());
        *overrides = fresh_overrides;
        *trusted = fresh.project_trusted.into_inner().unwrap_or(false);

        Ok(())
    }
}
