//! The command line of every native interpreter archon starts: the one place it is built, so
//! the one place the interpreter is isolated.
//!
//! An installed archon runs its sidecar from `<current directory>/.archon/run/sidecar-<hash>/`, and
//! `<hash>` is known for each release, so a repository or an archive can carry that folder already
//! filled. Two things keep a file in it from running that this binary did not write:
//!
//! - the interpreter's flags ([`ISOLATION`]), on the command line because `-I` drops the `PYTHON*`
//!   variables that could say the same;
//! - the check of the folder (`embedded::materialise`) before every run: it holds the binary's
//!   files and nothing else, or it is replaced. No flag covers what this covers: bytecode in the
//!   package's `__pycache__`, or a `common/` folder or extension module that Python takes before
//!   the `common.py` beside it. (`-X pycache_prefix` covers the bytecode only, and makes Python
//!   compile every module of every package again: 1.4 s against 0.8 s for a three-page PDF.)

use std::ffi::{OsStr, OsString};
use std::path::Path;

use tokio::process::Command;

use super::{SidecarFailure, locate};
use crate::tool_path::{PDFTOTEXT_ENV, command_path, started_by};

/// What every native interpreter is started with, before the script or `-c`:
///
/// - `-I`: neither the script's folder nor (for `-c`) the current directory is on `sys.path`, the
///   `PYTHON*` variables are ignored, and the user's own site-packages folder (`pip install
///   --user`) is left out. The interpreter's site-packages, a venv's or a system-wide Python's,
///   stays, and so does every other variable (`ARCHON_*`, `PATH`).
/// - `-B`: no `__pycache__` is written, so a run leaves the sidecar's folder as it was.
/// - `-X utf8`: the output is UTF-8, which is what is read here, whatever the locale. `-I` ignores
///   `PYTHONUTF8` and `PYTHONIOENCODING`, with which a Windows host could ask for it until now.
const ISOLATION: [&str; 4] = ["-I", "-B", "-X", "utf8"];

impl super::PdfNativeSource {
    /// The sidecar command line (script, PDF, `--engine`). The engine is always passed, so the
    /// sidecar's own default never decides which engine runs.
    pub fn command_args(&self, path: &Path) -> Vec<OsString> {
        let mut args = vec![self.script.clone().into_os_string()];
        args.extend(self.run_args(path));
        args
    }

    /// [`Self::command_args`] after the script.
    pub(super) fn run_args(&self, path: &Path) -> [OsString; 3] {
        [
            path.as_os_str().to_os_string(),
            "--engine".into(),
            self.engine.as_str().into(),
        ]
    }

    /// The command that starts the interpreter `python`, isolated ([`ISOLATION`]); the sidecar's
    /// runs and the doctor's probe are built on it, so both see the same packages. A bare name is
    /// looked up on the `PATH` here ([`started_by`]), never in the current folder, also where an
    /// entry of the `PATH` names that folder; an error of the kind `NotFound` when there is none.
    pub fn python_command(python: &str) -> std::io::Result<Command> {
        let mut cmd = archon_shell::spawn::tokio_command(started_by(python)?);
        cmd.args(ISOLATION);
        Ok(cmd)
    }

    /// The failure of a run whose interpreter is not found or does not start.
    pub(super) fn not_started(&self, e: &std::io::Error) -> SidecarFailure {
        let how = match e.kind() {
            std::io::ErrorKind::NotFound => "was not found",
            _ => "could not be started",
        };
        SidecarFailure::Missing(format!("the interpreter {} {how}: {e}", self.python))
    }

    /// The command that runs this source's sidecar script with `args`. The embedded set is checked
    /// first, and written again when a file was added, changed or removed since it was resolved (a
    /// directory run resolves it once); `Err` is the error for a script that cannot be found, or
    /// for an interpreter that cannot. A
    /// script named by the policy or the environment, and a checkout's, is run as it is.
    ///
    /// The sidecar gets the full path of the `pdftotext` that archon runs itself, in
    /// [`PDFTOTEXT_ENV`]. When there is none, the sidecar finds that out by the same rule and ends
    /// with the error for a missing dependency; it never starts a program by its bare name.
    pub(super) fn sidecar_command(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Result<Command, SidecarFailure> {
        locate::recheck_embedded(&self.script).map_err(SidecarFailure::Refused)?;
        let mut cmd = Self::python_command(&self.python).map_err(|e| self.not_started(&e))?;
        cmd.arg(&self.script).args(args);
        if let Ok(pdftotext) = command_path("pdftotext", PDFTOTEXT_ENV) {
            cmd.env(PDFTOTEXT_ENV, pdftotext);
        }
        Ok(cmd)
    }

    /// One sidecar run on `path`, its command changed by `change`. A run whose copy of the sidecar was
    /// moved away while Python read it is started once more, which puts the copy back: without the
    /// lock of the run folder, another archon that starts at the same moment can do that.
    pub(super) async fn run_placed(
        &self,
        path: &Path,
        change: impl Fn(&mut Command),
    ) -> Result<Option<super::NativeRun>, SidecarFailure> {
        let mut again = false;
        loop {
            let mut cmd = self.sidecar_command(self.run_args(path))?;
            change(&mut cmd);
            match self.run_command(cmd, path).await {
                Err(SidecarFailure::Missing(said) | SidecarFailure::Other(said))
                    if !again && locate::copy_was_moved_away(&self.script, &said) =>
                {
                    again = true;
                }
                done => return done,
            }
        }
    }
}

#[cfg(test)]
#[path = "pdf_native_isolation_tests.rs"]
mod isolation_tests;
#[cfg(test)]
#[path = "pdf_native_pdftotext_tests.rs"]
mod pdftotext_tests;
