//! How the embedded set gets into its folder, when several runs start at once.
//!
//! A folder that holds the set is used as it is, without a lock. Otherwise one run at a time looks at
//! the folder, moves away what does not belong there and puts the set in: it holds [`LOCK`] meanwhile,
//! and the next one finds the set. So one run replaces a folder and says so, and a folder that a run
//! was given is not moved away by another.
//!
//! A file that cannot be read for a moment says nothing about the folder. On Windows another
//! program, a virus scanner for one, can keep a file to itself, and then its folder cannot be moved
//! either. Both are tried again before they count.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::File;
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{SCRIPT_FILE, folder_name_for, native_path};

/// The file in the run folder that a run locks while it writes there. It is empty and stays: the
/// system gives the lock back when the run ends, however it ends.
pub(in super::super) const LOCK: &str = ".sidecar.lock";

/// How long a run waits for the one that holds the lock. Writing the set takes far less, so after
/// that the holder is stopped or hangs, and this run goes on without the lock.
///
/// Each step is safe without it: only a set that was checked whole is run. But two runs may say that
/// they replaced the folder, and one can move away the set that another was just given. That one
/// starts its sidecar again (`PdfNativeSource::run_placed`).
const WAIT_FOR_THE_LOCK: Duration = Duration::from_secs(10);

/// How often a run tries to put the set in its place, and the pause after a try that failed.
const TRIES: u32 = 20;
const PAUSE: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub(in super::super) struct Placed {
    /// The path of the entry script.
    pub(in super::super) entry: PathBuf,
    /// Whether this call moved something else away from the place.
    pub(in super::super) replaced: bool,
    /// Why this call wrote in the run folder without the lock, when it did.
    pub(in super::super) without_lock: Option<String>,
}

/// Puts `files`, whose entry script is [`SCRIPT_FILE`], into their folder below `run_dir`. A folder
/// that already holds every file with the same bytes and nothing else is used as it is (`-B` keeps
/// Python's own `__pycache__/` out of it). Otherwise the set is written into a temporary folder in
/// `run_dir`, whatever stands at `sidecar-<hash>` is set aside, and ours is renamed into its place.
pub(in super::super) fn materialise_files(
    run_dir: &Path,
    files: &[(&str, &[u8])],
) -> Result<Placed, String> {
    if run_dir.is_symlink() {
        return Err(format!(
            "{} is a link, and archon does not write the programs it runs through a link, which \
             may come with a project folder. Remove the link; archon makes the folder itself",
            run_dir.display()
        ));
    }
    let folder = run_dir.join(folder_name_for(files));
    let entry = folder.join(SCRIPT_FILE);
    if matches!(look(&folder, files), Found::TheSet) {
        return Ok(Placed {
            entry,
            replaced: false,
            without_lock: None,
        });
    }
    std::fs::create_dir_all(run_dir)
        .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    let (replaced, without_lock) = alone_in(run_dir, || put(run_dir, &folder, files));
    Ok(Placed {
        entry,
        replaced: replaced?,
        without_lock,
    })
}

/// Does `work` while no other run does its own in `run_dir`. Where the system gives no lock (a file
/// system without them, a folder or a link in the place of the file), it is done without one, and
/// the reason comes back with what it gave.
fn alone_in<T>(run_dir: &Path, work: impl FnOnce() -> T) -> (T, Option<String>) {
    let path = run_dir.join(LOCK);
    let without = |why: &str| Some(format!("cannot lock {}: {why}", path.display()));
    let file = match lock_file(&path) {
        Ok(file) => file,
        Err(e) => return (work(), without(&e.to_string())),
    };
    let mut lock = fd_lock::RwLock::new(file);
    let started = Instant::now();
    loop {
        match lock.try_write() {
            Ok(_held) => return (work(), None),
            Err(e) if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return (work(), without(&e.to_string()));
            }
            Err(_) if started.elapsed() >= WAIT_FOR_THE_LOCK => {
                let seconds = WAIT_FOR_THE_LOCK.as_secs();
                let why = format!("another run has held it for {seconds} seconds");
                return (work(), without(&why));
            }
            Err(_) => std::thread::sleep(PAUSE / 5),
        }
    }
}

/// Opens the file to lock, made when it is missing. A link is not followed: it may come with a
/// project folder and lead anywhere. Nor is a folder or a pipe opened.
fn lock_file(path: &Path) -> Result<File, Error> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    match options.clone().create_new(true).open(path) {
        Err(e) => {
            is_there_as_a_file(path, e)?;
            options.open(path)
        }
        made => made,
    }
}

/// Whether the file to lock is at `path`, where no new one could be made because of `e`. What
/// stands there is looked at whatever `e` says: where a folder has the name, Windows answers that
/// access is denied. Nothing is opened, and a link is not followed.
fn is_there_as_a_file(path: &Path, e: Error) -> Result<(), Error> {
    let there = std::fs::symlink_metadata(path);
    if there.as_ref().is_ok_and(|there| !there.is_file()) {
        return Err(Error::other(
            "there is a folder, a link or another thing that is no plain file; remove it",
        ));
    }
    if e.kind() != ErrorKind::AlreadyExists {
        return Err(e);
    }
    there.map(drop)
}

/// Puts the set at `folder` unless it is there. Returns whether something else was moved away.
fn put(run_dir: &Path, folder: &Path, files: &[(&str, &[u8])]) -> Result<bool, String> {
    let mut staged = None;
    let mut replaced = false;
    let mut why = String::new();
    for round in 0..TRIES {
        if round > 0 {
            std::thread::sleep(PAUSE);
        }
        let found = look(folder, files);
        match &found {
            Found::TheSet => return Ok(replaced),
            Found::Unreadable(e) if round < TRIES / 2 => {
                why = format!("cannot read {}: {e}", folder.display());
                continue;
            }
            _ => {}
        }
        // Written before the old folder goes, so the place is empty for one rename only.
        let ours = match staged.take() {
            Some(ours) => ours,
            None => {
                let ours = stage(run_dir, folder, files)?;
                // The writing takes a while, in which a run without the lock can have put the set here.
                if matches!(look(folder, files), Found::TheSet) {
                    return Ok(replaced);
                }
                ours
            }
        };
        if !matches!(found, Found::Nothing) {
            match set_aside(run_dir, folder, files) {
                Ok(moved) => replaced |= moved,
                Err(e) => {
                    why = e;
                    staged = Some(ours);
                    continue;
                }
            }
        }
        match std::fs::rename(ours.path(), folder) {
            Ok(()) => {
                // renamed: the folder is the set's now, not a temporary one to remove
                let _ = ours.keep();
                return Ok(replaced);
            }
            Err(e) => {
                why = format!("cannot write {}: {e}", folder.display());
                staged = Some(ours);
            }
        }
    }
    Err(why)
}

/// The set in a new temporary folder in `run_dir`, each file flushed to disk.
fn stage(
    run_dir: &Path,
    folder: &Path,
    files: &[(&str, &[u8])],
) -> Result<tempfile::TempDir, String> {
    let staged = tempfile::Builder::new()
        .prefix(".sidecar-")
        .suffix(".tmp")
        .tempdir_in(run_dir)
        .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    for (rel, bytes) in files {
        let path = native_path(staged.path(), rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        File::create(&path)
            .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(staged)
}

/// Moves what stands at `folder` (a directory whose files are not this binary's, a file, a link) into
/// a temporary folder in `run_dir`, removed when it is dropped. Returns whether something that is not
/// the set was moved: a run without the lock may have put the set there since it was looked at. A
/// removal the system refuses (Windows, while a file in it is open) leaves the `.sidecar-stale-*`
/// folder behind; it is never run.
fn set_aside(run_dir: &Path, folder: &Path, files: &[(&str, &[u8])]) -> Result<bool, String> {
    let aside = tempfile::Builder::new()
        .prefix(".sidecar-stale-")
        .tempdir_in(run_dir)
        .map_err(|e| format!("cannot write in {}: {e}", run_dir.display()))?;
    let moved = aside.path().join("set");
    match std::fs::rename(folder, &moved) {
        Ok(()) => Ok(!matches!(look(&moved, files), Found::TheSet)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!(
            "cannot replace {} (its files are not this archon's sidecar): {e}",
            folder.display()
        )),
    }
}

/// What stands at the place of the set.
enum Found {
    /// Every file with exactly its bytes, and nothing else.
    TheSet,
    Nothing,
    /// Something else, for certain.
    Other,
    /// The system did not let archon look at all of it, and what it saw is the set's.
    Unreadable(Error),
}

/// Whether nothing at `folder` says that it is not the set.
pub(super) fn holds(folder: &Path, files: &[(&str, &[u8])]) -> bool {
    matches!(look(folder, files), Found::TheSet | Found::Unreadable(_))
}

/// Looks at `folder`. Each directory of the set is listed, and a name in it that is not the set's
/// (whatever it is) counts. A directory or a file that is a link is not the set's: what is behind
/// it can be changed from elsewhere.
fn look(folder: &Path, files: &[(&str, &[u8])]) -> Found {
    let mut names: BTreeMap<PathBuf, BTreeSet<OsString>> = BTreeMap::new();
    for (rel, _) in files {
        let mut dir = folder.to_path_buf();
        for part in rel.split('/') {
            names.entry(dir.clone()).or_default().insert(part.into());
            dir.push(part);
        }
    }
    if std::fs::symlink_metadata(folder).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
        return Found::Nothing;
    }
    let dirs = names.iter().map(|(dir, names)| dir_is(dir, names));
    let files = files
        .iter()
        .map(|(rel, bytes)| file_is(&native_path(folder, rel), bytes));
    let mut unreadable = None;
    for is_the_set_s in dirs.chain(files) {
        match is_the_set_s {
            Ok(true) => {}
            Ok(false) => return Found::Other,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return Found::Other;
            }
            Err(e) => unreadable = Some(e),
        }
    }
    unreadable.map_or(Found::TheSet, Found::Unreadable)
}

fn dir_is(dir: &Path, names: &BTreeSet<OsString>) -> Result<bool, Error> {
    if !std::fs::symlink_metadata(dir)?.is_dir() {
        return Ok(false);
    }
    for entry in std::fs::read_dir(dir)? {
        if !names.contains(&entry?.file_name()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn file_is(path: &Path, bytes: &[u8]) -> Result<bool, Error> {
    let there = std::fs::symlink_metadata(path)?;
    Ok(there.is_file() && there.len() == bytes.len() as u64 && std::fs::read(path)? == bytes)
}

#[cfg(test)]
#[path = "pdf_native_place_tests.rs"]
mod pdf_native_place_tests;
