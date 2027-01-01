//! Where the native sidecar script is found.
//!
//! The order: the policy's `pdf_native_script`, then `ARCHON_PDF_NATIVE_SCRIPT` (either, when set,
//! is the only place looked), then, for a development build only, the checkout the executable sits
//! in (the nearest of the four directories above it that holds `Cargo.toml` and
//! `scripts/archon_pdf_native_sidecar.py`), then the copy compiled into the binary, written under
//! `<current directory>/.archon/run/sidecar-<hash>/` (`pdf_native_embedded.rs`). Every place names
//! the entry script; the code is the package `archon_pdf_native/` beside it, which the entry loads
//! from its own folder; a script named by the policy or the environment is run as it is.
//! The current directory is never searched for a script: an installed binary started inside an old
//! checkout, or inside any tree holding a script, runs its own embedded copy. A development build
//! runs its checkout's script, so an edited sidecar is run without a rebuild. Whether a binary is a
//! development build is read from the executable's path only (symlinks resolved). A script that
//! cannot be found or written is an error naming every place looked; it used to be `None`, the same
//! value as the extractor switched off, so a born-digital PDF fell back to bbox-less flat text with
//! no word about why.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::errors::DocsError;

/// The script's path below a checkout, or below an install that ships `scripts/`.
pub(super) const SCRIPT_REL: &str = "scripts/archon_pdf_native_sidecar.py";

/// Names the script; when set (not empty) it is the only place looked.
pub const SCRIPT_ENV: &str = "ARCHON_PDF_NATIVE_SCRIPT";

#[path = "pdf_native_embedded.rs"]
mod embedded;

/// Where the embedded copy is written, below the current directory (beside the docs store's
/// default `.archon/archon-data.db`).
pub(super) const RUN_DIR_REL: &str = ".archon/run";

/// Why the script that runs is that one; `archon docs doctor` prints [`ScriptSource::describe`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptSource {
    /// The policy's `pdf_native_script`.
    Policy,
    /// `ARCHON_PDF_NATIVE_SCRIPT`.
    Environment,
    /// The checkout a development build's executable sits in.
    DevelopmentCheckout,
    /// The copy compiled into the binary, written under `.archon/run/`.
    Embedded,
}

impl ScriptSource {
    /// The reason, as `archon docs doctor` prints it.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Policy => "pdf_native_script in the policy",
            Self::Environment => SCRIPT_ENV,
            Self::DevelopmentCheckout => "the development checkout this archon was built in",
            Self::Embedded => "the copy embedded in this archon",
        }
    }
}

/// The sidecar script for this process (the order is [`resolve_sourced`]'s), or an error that
/// lists every place looked and says how to fix it.
pub(super) fn resolve_script(policy_path: Option<&str>) -> Result<PathBuf, DocsError> {
    resolve_script_sourced(policy_path).map(|(script, _)| script)
}

/// [`resolve_script`] with the reason it is that script. The executable's path is canonicalised
/// so that a symlink to a development build is that build (Linux resolves it already; macOS may
/// not); the current directory is only where the embedded copy is written.
pub(super) fn resolve_script_sourced(
    policy_path: Option<&str>,
) -> Result<(PathBuf, ScriptSource), DocsError> {
    let env_path = std::env::var_os(SCRIPT_ENV).filter(|v| !v.is_empty());
    let env_path = env_path.map(PathBuf::from);
    let exe = std::env::current_exe()
        .ok()
        .map(|e| std::fs::canonicalize(&e).unwrap_or(e));
    let cwd = std::env::current_dir().ok();
    resolve_sourced(policy_path, env_path, exe.as_deref(), cwd.as_deref())
}

impl super::PdfNativeSource {
    /// The sidecar script `pdf` gives in this process and why it is that one, for
    /// `archon docs doctor`; `Ok(None)` when the extractor is off. With nothing named and no
    /// development checkout, the embedded copy is written, as an ingest would.
    pub fn script_for(
        pdf: &archon_policy::PdfPolicy,
    ) -> Result<Option<(PathBuf, &'static str)>, DocsError> {
        if !pdf.use_pdf_native_extractor {
            return Ok(None);
        }
        let (script, source) = resolve_script_sourced(pdf.pdf_native_script.as_deref())?;
        Ok(Some((script, source.describe())))
    }
}

/// [`resolve_sourced`] without the reason (the tests' entry point).
#[cfg(test)]
pub(super) fn resolve_in(
    policy_path: Option<&str>,
    env_path: Option<PathBuf>,
    exe: Option<&Path>,
    cwd: Option<&Path>,
) -> Result<PathBuf, DocsError> {
    resolve_sourced(policy_path, env_path, exe, cwd).map(|(script, _)| script)
}

/// Before a run of `script`: when it is the embedded copy this process wrote, its folder holds that
/// copy and nothing else, or is made to; any other script is left alone. `Err` is the message
/// of the error for a script that is not found, which stops an ingest.
pub(super) fn recheck_embedded(script: &Path) -> Result<(), String> {
    recheck_embedded_to(&mut std::io::stderr(), script).map_err(|why| no_copy_message(&why, vec![]))
}

/// [`recheck_embedded`] with the lines of [`announce`] written to `out`; the product's writer is
/// standard error, and the tests read a buffer.
pub(super) fn recheck_embedded_to<W: Write>(out: &mut W, script: &Path) -> Result<(), String> {
    if let Some(placed) = embedded::recheck(script)? {
        announce(out, &placed);
    }
    Ok(())
}

/// Whether the folder of `script` was taken away while Python read it: `said`, the words of a sidecar
/// that failed, names a file of it that was not there, or the folder is not whole now. Only of the
/// embedded copy: no other run moves another script. A PDF, a program or a model that is missing says
/// "No such file or directory" too, so these words count only before a path in the folder.
pub(super) fn copy_was_moved_away(script: &Path, said: &str) -> bool {
    let Some(folder) = script.parent() else {
        return false;
    };
    if embedded::run_dir_of(script).is_none() {
        return false;
    }
    let folder = folder.to_string_lossy();
    // Python prints a path as it would write it in a program: on Windows with each backslash twice.
    let printed = [folder.replace('\\', "\\\\"), folder.into_owned()];
    let names_the_folder = |words: &str| {
        said.split(words).skip(1).any(|rest| {
            let path = rest.trim_start_matches([':', ' ', '\'', '"']);
            printed.iter().any(|folder| path.starts_with(folder))
        })
    };
    said.contains("No module named 'archon_pdf_native")
        || said.contains("the package archon_pdf_native is not beside")
        || names_the_folder("can't open file")
        || names_the_folder("No such file or directory")
        || !embedded::is_whole(script)
}

/// The embedded copy below `run_dir`, with the same lines; [`resolve_sourced`] passes standard error.
pub(super) fn materialise_embedded_to<W: Write>(
    out: &mut W,
    run_dir: &Path,
) -> Result<PathBuf, String> {
    let placed = embedded::materialise(run_dir)?;
    announce(out, &placed);
    Ok(placed.entry)
}

/// One line to `out` when the folder of the copy was replaced, and one when that or the first
/// writing went on without the lock. A folder made for the first time, one left as it was, one that
/// another run replaced, and a write that failed say nothing.
fn announce<W: Write>(out: &mut W, placed: &embedded::Placed) {
    // A line that cannot be written does not stop a run; a test's buffer cannot fail.
    if let Some(why) = &placed.without_lock {
        let _ = writeln!(
            out,
            "Warning: {why}. This run goes on; runs that start at the same moment can disturb it"
        );
    }
    if placed.replaced {
        let folder = placed.entry.parent().unwrap_or(&placed.entry);
        let _ = writeln!(
            out,
            "the sidecar folder {} failed its check and was replaced",
            folder.display()
        );
    }
}

/// [`find_script`], then the embedded copy, over explicit inputs. A path named by the policy or
/// the environment is never passed over for the embedded copy (a wrong one is reported). With
/// neither set and no development checkout above `exe`, the embedded script is written below
/// `<cwd>/.archon/run/` and its path returned; a copy that cannot be written is an error naming
/// the path and the reason, after every place looked. `cwd` is never searched for a script.
pub(super) fn resolve_sourced(
    policy_path: Option<&str>,
    env_path: Option<PathBuf>,
    exe: Option<&Path>,
    cwd: Option<&Path>,
) -> Result<(PathBuf, ScriptSource), DocsError> {
    let named = policy_path.is_some() || env_path.is_some();
    let searched = match find_script(policy_path, env_path, exe) {
        Ok(found) => return Ok(found),
        Err(searched) if named => return Err(not_found(searched)),
        Err(searched) => searched,
    };
    let Some(cwd) = cwd else {
        return Err(no_copy(
            "the current directory is unknown, so it has nowhere to be written",
            searched,
        ));
    };
    materialise_embedded_to(&mut std::io::stderr(), &cwd.join(RUN_DIR_REL))
        .map(|script| (script, ScriptSource::Embedded))
        .map_err(|why| no_copy(&why, searched))
}

/// How many directories above the executable are looked in for a development checkout
/// (`<checkout>/target/debug/deps/<test binary>` is four below it).
const WALK_DEPTH: usize = 4;

/// The checkout's mark beside `scripts/`: a directory holding the script without it is not a
/// development checkout (an install that ships `scripts/` runs the embedded copy).
const MANIFEST: &str = "Cargo.toml";

/// The search, over explicit inputs so tests need no process-wide state. The policy's path, else
/// the environment's: a path that is named is the only place looked, so a wrong one is reported,
/// never passed over for some other script. With neither: the nearest of the four directories
/// above the executable that holds both `Cargo.toml` and the script (a development build:
/// `<checkout>/target/{debug,release}/archon`, a test binary in `target/debug/deps/`). Only the
/// run's own executable is used: never the current directory, which says where the command was
/// started and not what was built, and never a path fixed at build time, which would
/// carry the build host's directories into the binary. `Err` lists each place looked and what
/// was there.
pub(super) fn find_script(
    policy_path: Option<&str>,
    env_path: Option<PathBuf>,
    exe: Option<&Path>,
) -> Result<(PathBuf, ScriptSource), Vec<String>> {
    if let Some(p) = policy_path {
        let named = PathBuf::from(p);
        return match why_not_script(&named) {
            None => Ok((named, ScriptSource::Policy)),
            Some(why) => Err(vec![format!("pdf_native_script = {p} ({why})")]),
        };
    }
    if let Some(named) = env_path {
        return match why_not_script(&named) {
            None => Ok((named, ScriptSource::Environment)),
            Some(why) => Err(vec![format!("{SCRIPT_ENV}={} ({why})", named.display())]),
        };
    }
    let mut searched = vec![format!("{SCRIPT_ENV} (unset)")];
    let above_exe = exe
        .into_iter()
        .flat_map(|e| e.ancestors().skip(1).take(WALK_DEPTH));
    for base in above_exe {
        let candidate = base.join(SCRIPT_REL);
        match why_not_script(&candidate) {
            Some(why) => searched.push(format!("{} ({why})", candidate.display())),
            None if base.join(MANIFEST).is_file() => {
                return Ok((candidate, ScriptSource::DevelopmentCheckout));
            }
            None => searched.push(format!(
                "{} (no {MANIFEST} beside it: not a development checkout)",
                candidate.display()
            )),
        }
    }
    Err(searched)
}

/// Why `path` cannot be run as the script; `None` when it is a regular file (symlinks followed).
fn why_not_script(path: &Path) -> Option<String> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => None,
        Ok(meta) if meta.is_dir() => Some("is a directory".to_string()),
        Ok(_) => Some("not a regular file".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some("not found".to_string()),
        Err(e) => Some(format!("cannot be read: {e}")),
    }
}

/// The error for an extractor that is on with no script: every place looked, and the way out.
fn not_found(searched: Vec<String>) -> DocsError {
    DocsError::Validation {
        message: not_found_message(searched),
    }
}

/// The error for an embedded copy that cannot be used: why, then the places looked at before it.
fn no_copy(why: &str, searched: Vec<String>) -> DocsError {
    DocsError::Validation {
        message: no_copy_message(why, searched),
    }
}

/// The reason comes first: it is what the user can act on, and the rest of the line is long.
fn no_copy_message(why: &str, mut searched: Vec<String>) -> String {
    searched.push("the embedded copy".to_string());
    format!("{why}. {}", not_found_message(searched))
}

fn not_found_message(searched: Vec<String>) -> String {
    format!(
        "pdf-native extractor is on (use_pdf_native_extractor = true) but its sidecar \
         script was not found; looked at: {}. Set pdf_native_script in your own \
         policy or {SCRIPT_ENV} to the script's full path, or set use_pdf_native_extractor = false to \
         ingest born-digital PDFs without native coordinates",
        searched.join("; ")
    )
}

#[cfg(test)]
#[path = "pdf_native_script_tests.rs"]
mod pdf_native_script_tests;

#[cfg(test)]
#[path = "pdf_native_replaced_tests.rs"]
mod pdf_native_replaced_tests;
