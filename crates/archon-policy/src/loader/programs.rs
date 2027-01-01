//! Which settings name a program that archon starts, and which policy files may hold them.
//!
//! A project folder is often somebody else's: a checkout, an archive, a folder of PDFs. Its
//! `.archon/policy.toml` is read without a question, so it must not choose what archon runs. A
//! program is taken from the system's and the user's own policy file, and from a project folder's
//! only when the user approved that folder as it is (`archon trust add`, `crate::workspace`;
//! these settings are part of what the approval records). From any of them only by a name that no
//! project folder can fill: a full path, or a command looked up on the `PATH`.
//!
//! [`take_out`] is the one place that decides this. It works on each file before the file is merged
//! into the policy, so a program that it refuses is in no merged policy, whatever the order of the
//! files and whichever command asks. A command that would run such a program stops with
//! `PolicyError::ProgramsRefused` ([`load_policy_to_run`]); every other command gives a
//! warning and goes on with the other settings.

use std::ffi::OsStr;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use super::{PolicyLoad, PolicySource, RawPolicyRoot, load_sources, sources_for, trust_of, unread};
use crate::errors::{PolicyError, Result};
use crate::models::EffectivePolicy;

/// The policy for a command that is about to run the programs of `used_for`. A file that names one
/// of them and may not is an error, so the command neither runs that program nor puts another one
/// in its place.
pub fn load_policy_to_run(workspace_dir: &Path, used_for: ProgramUse) -> Result<EffectivePolicy> {
    let load = load_sources(&sources_for(workspace_dir), trust_of(workspace_dir))?;
    policy_to_run(load, used_for)
}

pub(super) fn policy_to_run(load: PolicyLoad, used_for: ProgramUse) -> Result<EffectivePolicy> {
    let (refused, others): (Vec<_>, Vec<_>) = load
        .refused_programs
        .into_iter()
        .partition(|program| program.used_for == used_for);
    if !refused.is_empty() {
        return Err(PolicyError::ProgramsRefused { refused });
    }
    others.iter().for_each(unread::warn_of_program);
    Ok(load.policy)
}

/// What a command is about to run programs for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramUse {
    /// Reading documents: the native PDF extractor and Marker.
    Documents,
    /// Fetching a video.
    Video,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A name without a folder is looked up on the `PATH`.
    Command,
    /// A script that a command reads: a name without a folder is one in the current folder.
    File,
}

struct Program {
    key: &'static str,
    kind: Kind,
    used_for: ProgramUse,
    /// The environment variable that names the same program.
    variable: Option<&'static str>,
}

/// Every setting that names a program or a script, in the order of [`written`] and [`chosen`].
const PROGRAMS: [Program; 5] = [
    Program {
        key: NATIVE_PYTHON,
        kind: Kind::Command,
        used_for: ProgramUse::Documents,
        variable: Some("ARCHON_PDF_NATIVE_PYTHON"),
    },
    Program {
        key: "policy.docs.pdf.pdf_native_script",
        kind: Kind::File,
        used_for: ProgramUse::Documents,
        variable: Some("ARCHON_PDF_NATIVE_SCRIPT"),
    },
    Program {
        key: "policy.docs.pdf.marker_python",
        kind: Kind::Command,
        used_for: ProgramUse::Documents,
        variable: None,
    },
    Program {
        key: "policy.docs.pdf.marker_sidecar",
        kind: Kind::File,
        used_for: ProgramUse::Documents,
        variable: None,
    },
    Program {
        key: "policy.video.acquire.external_downloader_bin",
        kind: Kind::Command,
        used_for: ProgramUse::Video,
        variable: Some("ARCHON_YTDLP_BIN"),
    },
];

const NATIVE_PYTHON: &str = "policy.docs.pdf.pdf_native_python";

/// Every setting that names a program, as `policy.table.key`. The workspace approval records each
/// of them (`crate::workspace`), so an approved folder that changes one is asked about again.
#[cfg(test)]
pub(crate) fn keys() -> impl Iterator<Item = &'static str> {
    PROGRAMS.iter().map(|program| program.key)
}

/// The program settings of one file, in the order of [`PROGRAMS`]; `None` where the file has no
/// such table.
fn written(root: &mut RawPolicyRoot) -> [Option<&mut Option<String>>; 5] {
    let (docs, video) = match root.policy.as_mut() {
        Some(policy) => (policy.docs.as_mut(), policy.video.as_mut()),
        None => (None, None),
    };
    let [python, script, marker_python, marker_script] =
        match docs.and_then(|docs| docs.programs_mut()) {
            Some(settings) => settings.map(Some),
            None => [None, None, None, None],
        };
    let downloader = video.and_then(|video| video.downloader_mut());
    [python, script, marker_python, marker_script, downloader]
}

/// The programs that `policy` names, in the order of [`PROGRAMS`].
fn chosen(policy: &EffectivePolicy) -> [Option<&str>; 5] {
    let pdf = &policy.docs.pdf;
    [
        pdf.pdf_native_python.as_deref(),
        pdf.pdf_native_script.as_deref(),
        pdf.marker_python.as_deref(),
        pdf.marker_sidecar.as_deref(),
        Some(&policy.video.acquire.external_downloader_bin),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// The file is a project folder's.
    NotOwn,
    /// The file is the user's or the system's, but the path is relative to the current folder or
    /// the current drive; with the words for it.
    Relative(&'static str),
}

/// A setting that names a program and is not used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedProgram {
    /// The policy file that holds it.
    pub path: PathBuf,
    /// The setting, as `policy.table.key`.
    pub key: &'static str,
    /// What the program would run for.
    pub used_for: ProgramUse,
    variable: Option<&'static str>,
    why: Why,
    /// The user's own policy file, where the setting belongs.
    own_policy: PathBuf,
}

impl fmt::Display for RefusedProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (path, key) = (self.path.display(), self.key);
        if let Why::Relative(why) = self.why {
            return write!(f, "{path}: {key} {why}");
        }
        write!(
            f,
            "{path}: {key} is not used: it names a program, and a project folder does not choose \
             which program archon runs unless you approved the folder as it is (`archon trust \
             add`). Delete it from this file. If it is yours, write it in your own policy, {}, \
             with the full path",
            self.own_policy.display()
        )?;
        if let Some(variable) = self.variable {
            write!(f, ", or set {variable}")?;
        }
        write!(f, ".")?;
        if self.key == NATIVE_PYTHON {
            write!(
                f,
                " The Python that `scripts/install-system-deps.sh --with-pdf-native` (on Windows \
                 `scripts\\install-system-deps.ps1 -WithPdfNative`) installs in your own archon \
                 folder is found without a setting."
            )?;
        }
        Ok(())
    }
}

/// What is said of a program that is named by a relative path, after the name of what holds it.
const RELATIVE: &str = "is not used: it is a relative path, so each project folder could put a \
                        program of its own there. Write the full path.";

/// The same on Windows for a path from the root of a drive that it does not name (`\tools\a.exe`).
const NO_DRIVE: &str = "is not used: it names no drive, so it would be another program on each \
                        drive. Write the full path, with the drive.";

/// [`RELATIVE`], or [`NO_DRIVE`] where that is the fault of `value`.
fn why_relative(value: &Path) -> &'static str {
    let names_no_drive = value.has_root() && !value.is_absolute();
    if names_no_drive { NO_DRIVE } else { RELATIVE }
}

/// What is said of `value`, the program that the environment variable `variable` names, when it is a
/// relative path: the rule and the words are those for the user's own policy file. `None` for a full
/// path and for the name of a command.
pub fn relative_program(variable: &str, value: &OsStr) -> Option<String> {
    let why = why_relative(value.as_ref());
    (!is_the_same_everywhere(value, Kind::Command)).then(|| format!("{variable} {why}"))
}

/// The messages of `refused`, one after the other.
pub(crate) fn all(refused: &[RefusedProgram]) -> String {
    let said: Vec<_> = refused.iter().map(ToString::to_string).collect();
    said.join(" ")
}

/// Takes out of `root`, the content of `source`, every program that `source` may not choose, and
/// says which. `policy` is what the files before it gave. A value that chooses nothing new, the one
/// already chosen or the built-in one, goes without a word. `approved`: `source` is the project
/// folder's file and the user approved it as it is (`crate::workspace`); its programs are then
/// taken as from the user's own file, under the same rule for relative paths.
pub(super) fn take_out(
    source: &PolicySource,
    sources: &[PolicySource],
    root: &mut RawPolicyRoot,
    policy: &EffectivePolicy,
    approved: bool,
) -> Vec<RefusedProgram> {
    let own = approved || is_own(source, sources);
    let defaults = EffectivePolicy::default();
    let known = chosen(policy).into_iter().zip(chosen(&defaults));
    let mut refused = Vec::new();
    for ((program, setting), (current, default)) in PROGRAMS.iter().zip(written(root)).zip(known) {
        let Some(setting) = setting else { continue };
        let Some(value) = setting.as_deref() else {
            continue;
        };
        let why = if own {
            if is_the_same_everywhere(value, program.kind) {
                continue;
            }
            Why::Relative(why_relative(value.as_ref()))
        } else {
            Why::NotOwn
        };
        let is_known = [current, default].contains(&Some(value));
        *setting = None;
        if !is_known {
            refused.push(RefusedProgram {
                path: source.path.clone(),
                key: program.key,
                used_for: program.used_for,
                variable: program.variable,
                why,
                own_policy: own_policy(sources),
            });
        }
    }
    refused
}

/// Whether `source` is the system's or the user's own file, also when it is reached as the policy of
/// the workspace (archon started in the home folder). A relative path is not: it is looked up in the
/// current folder or, on Windows, on the current drive.
fn is_own(source: &PolicySource, sources: &[PolicySource]) -> bool {
    let is_own = |s: &&PolicySource| matches!(s.label, "system" | "user") && s.path.is_absolute();
    sources
        .iter()
        .filter(is_own)
        .any(|s| s == source || unread::real(&s.path) == unread::real(&source.path))
}

fn own_policy(sources: &[PolicySource]) -> PathBuf {
    let user = sources.iter().find(|s| s.label == "user");
    user.map_or_else(|| "~/.archon/policy.toml".into(), |s| s.path.clone())
}

/// Whether `value` names the same program in every folder archon is started in.
fn is_the_same_everywhere(value: impl AsRef<Path>, kind: Kind) -> bool {
    let path = value.as_ref();
    let mut parts = path.components();
    let is_bare_name = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    );
    path.is_absolute() || (kind == Kind::Command && is_bare_name)
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
