use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::CognitivePolicy;
use crate::errors::{PolicyError, Result};
use crate::models::*;
use crate::video::{RawVideoPolicy, apply_video};

mod loader_docs;
use loader_docs::{RawDocsPolicy, RawVlmPolicy, apply_docs, apply_legacy_vlm};
mod programs;
pub(crate) use programs::all as all_refused;
#[cfg(test)]
pub(crate) use programs::keys as program_keys;
pub use programs::{ProgramUse, RefusedProgram, load_policy_to_run, relative_program};
mod workspace_gate;
use workspace_gate::trust_of;
mod unread;
pub use unread::{UnreadSettings, warn_before_screen_is_taken, warn_once_about};

macro_rules! set {
    ($target:expr, $value:expr) => {
        if let Some(value) = $value {
            $target = value;
        }
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicySource {
    pub label: &'static str,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PolicyLoad {
    pub policy: EffectivePolicy,
    pub loaded_sources: Vec<PathBuf>,
    pub missing_sources: Vec<PathBuf>,
    /// The loaded files with settings that nothing reads. They are warned of already.
    pub unread_settings: Vec<UnreadSettings>,
    /// The programs that the files name and may not choose. They are not in `policy`, and they are
    /// warned of already.
    pub refused_programs: Vec<RefusedProgram>,
}

pub fn load_policy_for_workspace(workspace_dir: &Path) -> Result<PolicyLoad> {
    let load = load_sources(&sources_for(workspace_dir), trust_of(workspace_dir))?;
    warn_of_refused(&load);
    Ok(load)
}

fn sources_for(workspace_dir: &Path) -> Vec<PolicySource> {
    let mut sources = vec![PolicySource {
        label: "system",
        path: PathBuf::from("/etc/archon/policy.toml"),
    }];
    if let Some(home) = dirs::home_dir().filter(|p| p.is_absolute()) {
        sources.push(PolicySource {
            label: "user",
            path: home.join(".archon/policy.toml"),
        });
    }
    sources.push(PolicySource {
        label: "workspace",
        path: workspace_dir.join(".archon/policy.toml"),
    });
    sources
}

/// Merges `sources` with no project folder approved.
pub fn load_policy_from_sources(sources: &[PolicySource]) -> Result<PolicyLoad> {
    let load = read_sources(sources)?;
    warn_of_refused(&load);
    Ok(load)
}

fn warn_of_refused(load: &PolicyLoad) {
    load.refused_programs
        .iter()
        .for_each(unread::warn_of_program);
}

/// [`load_sources`] with no project folder approved.
fn read_sources(sources: &[PolicySource]) -> Result<PolicyLoad> {
    load_sources(sources, |_| false)
}

/// Reads and merges `sources`, the last winning. `trust_workspace` says whether the text of the
/// workspace file is approved. The refused programs are in the result and not warned of yet.
fn load_sources(
    sources: &[PolicySource],
    trust_workspace: impl Fn(&str) -> bool,
) -> Result<PolicyLoad> {
    let mut policy = EffectivePolicy::default();
    let mut loaded_sources = Vec::new();
    let mut missing_sources = Vec::new();
    let mut unread_settings: Vec<UnreadSettings> = Vec::new();
    let mut refused_programs = Vec::new();
    for source in sources {
        let raw = match std::fs::read_to_string(&source.path) {
            Ok(raw) => raw,
            Err(e) if is_absent(&source.path, &e) => {
                missing_sources.push(source.path.clone());
                continue;
            }
            Err(e) => {
                return Err(PolicyError::Io {
                    path: source.path.display().to_string(),
                    message: e.to_string(),
                });
            }
        };
        let mut parsed: RawPolicyRoot = toml::from_str(&raw).map_err(|e| PolicyError::Parse {
            path: source.path.display().to_string(),
            message: e.to_string(),
        })?;
        let workspace = source.label == "workspace";
        let approved = workspace && trust_workspace(&raw);
        // An approved project file names programs as the user's own file does; any other project
        // file names none (`programs::take_out`), and chooses no provider or Marker service.
        let refused = programs::take_out(source, sources, &mut parsed, &policy, approved);
        refused_programs.extend(refused);
        if workspace && !approved {
            parsed.restrict_workspace();
        }
        let names_engine = parsed.names_pdf_engine();
        apply_raw(&mut policy, parsed);
        if names_engine {
            policy.docs.pdf.pdf_native_engine_from = Some(source.path.clone());
        }
        loaded_sources.push(source.path.clone());
        let settings = unread::unread_settings::<RawPolicyRoot>(&raw);
        if !settings.is_empty() && !unread_settings.iter().any(|u| u.is_of(&source.path)) {
            let unread = UnreadSettings {
                path: source.path.clone(),
                settings,
            };
            unread::warn(&unread);
            unread_settings.push(unread);
        }
    }
    Ok(PolicyLoad {
        policy,
        loaded_sources,
        missing_sources,
        unread_settings,
        refused_programs,
    })
}

/// Whether `error` means that there is no file at `path`. A link that leads nowhere and a folder
/// that may not be entered are no such thing: there is a policy, and what it forbids is not known.
fn is_absent(path: &Path, error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    matches!(error.kind(), NotFound | NotADirectory) && std::fs::symlink_metadata(path).is_err()
}

#[derive(Debug, Default, Deserialize)]
struct RawPolicyRoot {
    policy: Option<RawPolicy>,
    vlm: Option<RawVlmPolicy>,
}

impl RawPolicyRoot {
    fn names_pdf_engine(&self) -> bool {
        let docs = self.policy.as_ref().and_then(|p| p.docs.as_ref());
        docs.is_some_and(RawDocsPolicy::names_pdf_engine)
    }
}

#[derive(Debug, Default, Deserialize)]
struct RawPolicy {
    network: Option<RawNetworkPolicy>,
    workers: Option<RawWorkersPolicy>,
    gametheory: Option<RawGameTheoryPolicy>,
    learning: Option<RawLearningPolicy>,
    world_model: Option<RawWorldModelPolicy>,
    web: Option<RawWebPolicy>,
    reasoning_quality: Option<RawReasoningQualityPolicy>,
    cognitive: Option<RawCognitivePolicy>,
    video: Option<RawVideoPolicy>,
    docs: Option<RawDocsPolicy>,
}

#[derive(Debug, Default, Deserialize)]
struct RawNetworkPolicy {
    default: Option<String>,
    allow_cloud_vlm: Option<bool>,
    allow_web_strategy_agents: Option<bool>,
    allow_mcp_server_exposure: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct RawWorkersPolicy {
    ocr: Option<String>,
    embedding: Option<String>,
    vlm: Option<String>,
    web_fetch: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawGameTheoryPolicy {
    max_agents_per_council: Option<usize>,
    max_cost_usd: Option<f64>,
    enable_tier11: Option<bool>,
    allow_web_tools: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct RawLearningPolicy {
    auto_apply_low_risk: Option<bool>,
    autonomous_apply: Option<bool>,
    autonomous_max_risk: Option<String>,
    autonomous_min_evidence: Option<usize>,
    autonomous_max_recent_incidents: Option<usize>,
    require_approval_for_prompt_changes: Option<bool>,
    require_approval_for_blocking_gates: Option<bool>,
    require_approval_for_network_changes: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct RawWorldModelPolicy {
    allow_third_party_embeddings: Option<bool>,
    allow_llm_labeler: Option<bool>,
    allow_behavior_changes: Option<bool>,
    allow_embedding_cache: Option<bool>,
    allow_world_model_raw_text_storage: Option<bool>,
    allow_eval_background_jobs: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct RawWebPolicy {
    allow_mutating_actions: Option<bool>,
    allow_file_uploads: Option<bool>,
    allow_pipeline_controls: Option<bool>,
    allow_model_training_actions: Option<bool>,
    allow_corpus_open_paths: Option<bool>,
    allow_web_terminal: Option<bool>,
    allow_document_deletion: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct RawReasoningQualityPolicy {
    allow_llm_critic: Option<bool>,
    allow_critic_cloud_data_flow: Option<bool>,
    allow_third_party_critic: Option<bool>,
    allow_raw_text_storage: Option<bool>,
    allow_behavior_proposal_generation: Option<bool>,
    allow_session_start_injection: Option<bool>,
    allow_trust_updates_during_shadow: Option<bool>,
    auto_migrate_reasoning_quality: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct RawCognitivePolicy {
    enabled: Option<bool>,
    allow_autonomous_tick: Option<bool>,
    allow_background_daemon: Option<bool>,
    allow_tool_suppression: Option<bool>,
    allow_jepa_action_scoring: Option<bool>,
    allow_self_model_updates: Option<bool>,
    allow_autonomous_low_risk_apply: Option<bool>,
    max_autonomous_risk: Option<String>,
    require_human_for_prompt_changes: Option<bool>,
    require_human_for_policy_changes: Option<bool>,
    require_human_for_network_changes: Option<bool>,
    require_human_for_blocking_gate_changes: Option<bool>,
    store_raw_turn_text: Option<bool>,
}

fn apply_raw(policy: &mut EffectivePolicy, root: RawPolicyRoot) {
    if let Some(raw) = root.policy {
        if let Some(network) = raw.network {
            apply_network(&mut policy.network, network);
        }
        if let Some(workers) = raw.workers {
            apply_workers(&mut policy.workers, workers);
        }
        if let Some(gametheory) = raw.gametheory {
            apply_gametheory(&mut policy.gametheory, gametheory);
        }
        if let Some(learning) = raw.learning {
            apply_learning(&mut policy.learning, learning);
        }
        if let Some(world_model) = raw.world_model {
            apply_world_model(&mut policy.world_model, world_model);
        }
        if let Some(web) = raw.web {
            apply_web(&mut policy.web, web);
        }
        if let Some(reasoning_quality) = raw.reasoning_quality {
            apply_reasoning_quality(&mut policy.reasoning_quality, reasoning_quality);
        }
        if let Some(cognitive) = raw.cognitive {
            apply_cognitive(&mut policy.cognitive, cognitive);
        }
        if let Some(video) = raw.video {
            apply_video(&mut policy.video, video);
        }
        if let Some(docs) = raw.docs {
            apply_docs(&mut policy.docs, docs);
        }
    }
    if let Some(legacy_vlm) = root.vlm {
        apply_legacy_vlm(&mut policy.docs.vlm, legacy_vlm);
    }
}

fn apply_network(policy: &mut NetworkPolicy, raw: RawNetworkPolicy) {
    if let Some(value) = raw.default {
        policy.default = value;
    }
    if let Some(value) = raw.allow_cloud_vlm {
        policy.allow_cloud_vlm = value;
    }
    if let Some(value) = raw.allow_web_strategy_agents {
        policy.allow_web_strategy_agents = value;
    }
    if let Some(value) = raw.allow_mcp_server_exposure {
        policy.allow_mcp_server_exposure = value;
    }
}

fn apply_workers(policy: &mut WorkersPolicy, raw: RawWorkersPolicy) {
    if let Some(value) = raw.ocr {
        policy.ocr = value;
    }
    if let Some(value) = raw.embedding {
        policy.embedding = value;
    }
    if let Some(value) = raw.vlm {
        policy.vlm = value;
    }
    if let Some(value) = raw.web_fetch {
        policy.web_fetch = value;
    }
}

fn apply_gametheory(policy: &mut GameTheoryPolicy, raw: RawGameTheoryPolicy) {
    if let Some(value) = raw.max_agents_per_council {
        policy.max_agents_per_council = value;
    }
    if let Some(value) = raw.max_cost_usd {
        policy.max_cost_usd = value;
    }
    if let Some(value) = raw.enable_tier11 {
        policy.enable_tier11 = value;
    }
    if let Some(value) = raw.allow_web_tools {
        policy.allow_web_tools = value;
    }
}

fn apply_learning(policy: &mut LearningPolicy, raw: RawLearningPolicy) {
    set!(policy.auto_apply_low_risk, raw.auto_apply_low_risk);
    set!(policy.autonomous_apply, raw.autonomous_apply);
    set!(policy.autonomous_max_risk, raw.autonomous_max_risk);
    set!(policy.autonomous_min_evidence, raw.autonomous_min_evidence);
    set!(
        policy.autonomous_max_recent_incidents,
        raw.autonomous_max_recent_incidents
    );
    set!(
        policy.require_approval_for_prompt_changes,
        raw.require_approval_for_prompt_changes
    );
    set!(
        policy.require_approval_for_blocking_gates,
        raw.require_approval_for_blocking_gates
    );
    set!(
        policy.require_approval_for_network_changes,
        raw.require_approval_for_network_changes
    );
}

fn apply_world_model(policy: &mut WorldModelPolicy, raw: RawWorldModelPolicy) {
    if let Some(value) = raw.allow_third_party_embeddings {
        policy.allow_third_party_embeddings = value;
    }
    if let Some(value) = raw.allow_llm_labeler {
        policy.allow_llm_labeler = value;
    }
    if let Some(value) = raw.allow_behavior_changes {
        policy.allow_behavior_changes = value;
    }
    if let Some(value) = raw.allow_embedding_cache {
        policy.allow_embedding_cache = value;
    }
    if let Some(value) = raw.allow_world_model_raw_text_storage {
        policy.allow_world_model_raw_text_storage = value;
    }
    if let Some(value) = raw.allow_eval_background_jobs {
        policy.allow_eval_background_jobs = value;
    }
}

fn apply_web(policy: &mut WebPolicy, raw: RawWebPolicy) {
    if let Some(value) = raw.allow_mutating_actions {
        policy.allow_mutating_actions = value;
    }
    if let Some(value) = raw.allow_file_uploads {
        policy.allow_file_uploads = value;
    }
    if let Some(value) = raw.allow_pipeline_controls {
        policy.allow_pipeline_controls = value;
    }
    if let Some(value) = raw.allow_model_training_actions {
        policy.allow_model_training_actions = value;
    }
    if let Some(value) = raw.allow_corpus_open_paths {
        policy.allow_corpus_open_paths = value;
    }
    if let Some(value) = raw.allow_web_terminal {
        policy.allow_web_terminal = value;
    }
    if let Some(value) = raw.allow_document_deletion {
        policy.allow_document_deletion = value;
    }
}

fn apply_reasoning_quality(policy: &mut ReasoningQualityPolicy, raw: RawReasoningQualityPolicy) {
    if let Some(value) = raw.allow_llm_critic {
        policy.allow_llm_critic = value;
    }
    if let Some(value) = raw.allow_critic_cloud_data_flow {
        policy.allow_critic_cloud_data_flow = value;
    }
    if let Some(value) = raw.allow_third_party_critic {
        policy.allow_third_party_critic = value;
    }
    if let Some(value) = raw.allow_raw_text_storage {
        policy.allow_raw_text_storage = value;
    }
    if let Some(value) = raw.allow_behavior_proposal_generation {
        policy.allow_behavior_proposal_generation = value;
    }
    if let Some(value) = raw.allow_session_start_injection {
        policy.allow_session_start_injection = value;
    }
    if let Some(value) = raw.allow_trust_updates_during_shadow {
        policy.allow_trust_updates_during_shadow = value;
    }
    if let Some(value) = raw.auto_migrate_reasoning_quality {
        policy.auto_migrate_reasoning_quality = value;
    }
}

fn apply_cognitive(policy: &mut CognitivePolicy, raw: RawCognitivePolicy) {
    set!(policy.enabled, raw.enabled);
    set!(policy.allow_autonomous_tick, raw.allow_autonomous_tick);
    set!(policy.allow_background_daemon, raw.allow_background_daemon);
    set!(policy.allow_tool_suppression, raw.allow_tool_suppression);
    set!(
        policy.allow_jepa_action_scoring,
        raw.allow_jepa_action_scoring
    );
    set!(
        policy.allow_self_model_updates,
        raw.allow_self_model_updates
    );
    set!(
        policy.allow_autonomous_low_risk_apply,
        raw.allow_autonomous_low_risk_apply
    );
    set!(policy.max_autonomous_risk, raw.max_autonomous_risk);
    set!(
        policy.require_human_for_prompt_changes,
        raw.require_human_for_prompt_changes
    );
    set!(
        policy.require_human_for_policy_changes,
        raw.require_human_for_policy_changes
    );
    set!(
        policy.require_human_for_network_changes,
        raw.require_human_for_network_changes
    );
    set!(
        policy.require_human_for_blocking_gate_changes,
        raw.require_human_for_blocking_gate_changes
    );
    set!(policy.store_raw_turn_text, raw.store_raw_turn_text);
}

#[cfg(test)]
mod trust_tests;
