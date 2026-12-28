//! Where archon finds the programs of other packages: poppler's and tesseract.
//!
//! Each is started by its full path. A bare name is never handed on: on Windows a Python program
//! that starts another by name runs one that lies in the current folder, and that folder is often
//! somebody else's. So the current folder is not searched either, also where the `PATH` names it,
//! and a program that is not found is an error that says so.

use std::ffi::OsStr;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::process::Output;

use crate::errors::DocsError;

/// Names `pdftotext`, for archon and for the PDF reader that archon starts.
pub(crate) const PDFTOTEXT_ENV: &str = "ARCHON_PDFTOTEXT_BIN";

/// poppler's programs that reading a PDF takes, each with the variable that names another one.
const POPPLER: [(&str, &str); 4] = [
    ("pdftotext", PDFTOTEXT_ENV),
    ("pdfinfo", crate::pdf::PDFINFO_BIN_ENV),
    ("pdfimages", "ARCHON_PDFIMAGES_BIN"),
    ("pdftoppm", "ARCHON_PDFTOPPM_BIN"),
];

pub(crate) const TESSERACT: (&str, &str) = ("tesseract", "ARCHON_TESSERACT_BIN");

/// The Python that runs RapidOCR, the second reader of page images.
pub(crate) const RAPIDOCR: (&str, &str) = ("python3", "ARCHON_RAPIDOCR_PYTHON");

/// The start of the error for a variable that names no program archon can start; see
/// `DocsError::stops_the_run`.
pub(crate) const VARIABLE_FAULT: &str = "an environment variable names no program archon can start";

/// The check before a document of `media_type` is stored or cleared: each variable that is set, and
/// names a program which reading such a document can take, names one that is there. Without the
/// program another way of reading would step in and give another text, so the error stops the run.
/// Whether this very document needs the program is not known yet. A variable that is not set, with
/// no program on the `PATH` either, is no fault here.
pub(crate) fn check_variables(media_type: &str) -> std::result::Result<(), DocsError> {
    let reads_images = [TESSERACT, RAPIDOCR];
    let takes = |program: &(&str, &str)| match media_type {
        "application/pdf" => true,
        _ => reads_images.contains(program) && crate::ingest::is_image_media_type(media_type),
    };
    let is_set = |variable: &str| std::env::var_os(variable).is_some_and(|value| !value.is_empty());
    let faults: Vec<String> = POPPLER
        .into_iter()
        .chain(reads_images)
        .filter(takes)
        .filter(|(_, variable)| is_set(variable))
        .filter_map(|(name, variable)| command_path(name, variable).err())
        .map(|why| why.to_string().trim_end_matches('.').to_string())
        .collect();
    if faults.is_empty() {
        return Ok(());
    }
    Err(DocsError::Validation {
        message: format!(
            "{VARIABLE_FAULT}: {}. Correct the variable, or unset it to use the program that archon finds",
            faults.join("; ")
        ),
    })
}

/// The check of the variables for a whole run over `path`, a file or a folder, before its first
/// document: else the texts that come before the first PDF would be stored. The files are looked
/// for only when a variable is at fault.
pub fn check_program_variables(path: &Path) -> std::result::Result<(), DocsError> {
    if check_variables("application/pdf").is_ok() {
        return Ok(());
    }
    let is_hidden = |e: &walkdir::DirEntry| {
        e.depth() > 0 && e.file_name().to_str().is_some_and(|n| n.starts_with('.'))
    };
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_entry(|e| !is_hidden(e))
        .filter_map(std::result::Result::ok)
        .filter(|e| e.path().is_file())
        .try_for_each(|e| check_variables(crate::ingest::detect_media_type(e.path())))
}

/// Each of poppler's programs with its full path, as an ingest finds it, or why it has none.
pub fn poppler_tools() -> Vec<(&'static str, std::result::Result<PathBuf, String>)> {
    let found = |(name, variable)| {
        (
            name,
            command_path(name, variable).map_err(|e| e.to_string()),
        )
    };
    POPPLER.into_iter().map(found).collect()
}

/// The full path of the program `name`: the one that `variable` names, else the first on the
/// `PATH`, else the one in the folders where package managers put it.
pub(crate) fn command_path(name: &str, variable: &str) -> Result<PathBuf> {
    let named = std::env::var_os(variable);
    let path_env = std::env::var_os("PATH");
    let suffix = std::env::consts::EXE_SUFFIX;
    find(
        name,
        variable,
        named.as_deref(),
        path_env.as_deref(),
        suffix,
    )
}

/// What starts the program `named`: the first of that name in a folder that the `PATH` names by its
/// full path, for a name without a folder. A path is returned as it is.
pub(crate) fn started_by(named: &str) -> Result<PathBuf> {
    let path = Path::new(named);
    if path.file_name() != Some(path.as_os_str()) {
        return Ok(path.to_path_buf());
    }
    let path_env = std::env::var_os("PATH");
    find_on_path(path, path_env.as_deref(), std::env::consts::EXE_SUFFIX)
        .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("{named} is not on the PATH")))
}

/// Runs the program of [`command_path`] with `args` to its end; an abandoned run is stopped.
pub(crate) async fn output_of<'a>(
    name: &str,
    variable: &str,
    args: impl IntoIterator<Item = &'a OsStr>,
) -> Result<Output> {
    let mut command = archon_shell::spawn::tokio_command(command_path(name, variable)?);
    command.args(args).kill_on_drop(true).output().await
}

/// [`command_path`] over explicit inputs. `suffix` is what a program's file name ends with here:
/// `.exe` on Windows, nothing elsewhere.
fn find(
    name: &str,
    variable: &str,
    named: Option<&OsStr>,
    path_env: Option<&OsStr>,
    suffix: &str,
) -> Result<PathBuf> {
    let not_found = |why| Error::new(ErrorKind::NotFound, why);
    let Some(named) = named.filter(|value| !value.is_empty()) else {
        return find_on_path(name.as_ref(), path_env, suffix)
            .or_else(|| find_in_common_dirs(name, suffix))
            .ok_or_else(|| not_found(format!("{name} is not on the PATH")));
    };
    if let Some(refused) = archon_policy::relative_program(variable, named) {
        return Err(not_found(refused));
    }
    let named = Path::new(named);
    let found = if named.is_absolute() {
        program_at(named, suffix)
    } else {
        find_on_path(named, path_env, suffix)
    };
    found.ok_or_else(|| {
        let named = named.display();
        not_found(format!(
            "{variable} names {named}, and no such program is there"
        ))
    })
}

fn find_on_path(name: &Path, path_env: Option<&OsStr>, suffix: &str) -> Option<PathBuf> {
    std::env::split_paths(path_env?)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| program_at(&dir.join(name), suffix))
}

fn find_in_common_dirs(name: &str, suffix: &str) -> Option<PathBuf> {
    common_tool_dirs()
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .filter(|path| path.is_absolute())
        .find_map(|path| program_at(&path, suffix))
}

fn common_tool_dirs() -> &'static [&'static str] {
    &[
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/opt/local/bin",
        "/usr/bin",
        "/bin",
        "/snap/bin",
    ]
}

/// The program at `path`, with or without its `suffix` written. A file without any extension is no
/// program where programs have a suffix.
fn program_at(path: &Path, suffix: &str) -> Option<PathBuf> {
    if (suffix.is_empty() || path.extension().is_some()) && is_program(path) {
        return Some(path.to_path_buf());
    }
    let mut whole = path.as_os_str().to_os_string();
    whole.push(suffix);
    Some(PathBuf::from(whole)).filter(|path| !suffix.is_empty() && is_program(path))
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    // A Python of the Microsoft Store is a link of a kind that starts but cannot be opened, so
    // only a look at the link itself finds a file there.
    path.is_file() || std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

#[cfg(test)]
#[path = "tool_path_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "tool_variables_tests.rs"]
mod variables_tests;
