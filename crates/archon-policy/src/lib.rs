//! TOML policy layer for Evidence Engine gates.

mod cognitive;
pub mod decision;
pub mod errors;
pub mod loader;
pub mod models;
mod models_pdf;
mod video;
pub mod workspace;

use std::path::Path;

pub use cognitive::CognitivePolicy;
pub use errors::{PolicyError, Result};
pub use loader::{
    PolicyLoad, PolicySource, ProgramUse, RefusedProgram, UnreadSettings,
    load_policy_for_workspace, load_policy_from_sources, load_policy_to_run, relative_program,
    warn_before_screen_is_taken, warn_once_about,
};
pub use models::*;

pub fn load_effective_policy(workspace_dir: &Path) -> Result<EffectivePolicy> {
    Ok(load_policy_for_workspace(workspace_dir)?.policy)
}
