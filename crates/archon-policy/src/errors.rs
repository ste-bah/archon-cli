use std::path::Path;

use crate::loader::RefusedProgram;

pub type Result<T> = std::result::Result<T, PolicyError>;

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("policy I/O error at {path}: {message}")]
    Io { path: String, message: String },
    #[error("policy parse error at {path}: {message}")]
    Parse { path: String, message: String },
    /// A policy file names a program that the command would run, and may not choose it.
    #[error("{}", crate::loader::all_refused(.refused))]
    ProgramsRefused { refused: Vec<RefusedProgram> },
}

impl PolicyError {
    /// What a command says when it stops because the policy of `workspace` does not load. Every
    /// command says it in these words and none goes on with the default policy, which may allow
    /// what the file forbids.
    pub fn refusal(&self, workspace: &Path) -> String {
        format!(
            "policy failed to load for workspace {} — refusing to fall back to the default policy: \
             {self}",
            workspace.display()
        )
    }
}
