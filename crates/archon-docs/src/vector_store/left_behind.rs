//! Vectors that an upgrade from archon 1.9.3 left behind.
//!
//! That version kept the vectors of every database in `<working directory>/.archon/doc-vector-store`.
//! The store is now the one beside the database ([`super::store_dir_for_db`]), so a database outside
//! the workspace no longer finds its old vectors. They are never used from here: with two places to
//! look, a delete could miss the one that holds a document's vectors. A caller only says where they
//! are and how to bring them back ([`LeftBehindVectors::note`]).
//!
//! The way back sets the folder in its way aside. Typed a second time it sets the good folder aside,
//! so those folders are looked at too ([`set_aside`]). Two things keep one that somebody leaves
//! there on purpose from being named: nothing is looked for while the store holds a vector, and a
//! folder counts only with the vector of a chunk that this database has indexed.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{DocVectorStore, config, missing, store_dir_for_db, vector_prefix};

/// Where an upgrade left the vectors of a database, and where they belong.
#[derive(Debug)]
pub struct LeftBehindVectors {
    pub old_dir: PathBuf,
    pub store_dir: PathBuf,
    /// The chunks of the database that count as indexed, so no index run writes their vectors again.
    pub indexed_chunks: usize,
    pub place: OldPlace,
}

/// What kind of folder the old vectors are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldPlace {
    /// The one of the working directory.
    WorkingDir,
    /// The same, and the working directory has a database of its own with indexed chunks, whose
    /// vectors are there too.
    SharedWorkingDir,
    /// A folder inside the store: `mv <old> <store>` moves the old folder into one that exists.
    TooDeep,
    /// A folder that was set aside beside the store, or one inside it: the commands of the note typed
    /// a second time move the good folder there.
    SetAside,
}

/// The vectors that archon 1.9.3, started in `working_dir`, left there for `db`, or that a move has
/// put one level too deep or set aside since.
///
/// `Some` only when chunks count as indexed, the store of `db` holds no vector and one of the
/// folders holds rows. `None` when `ARCHON_DOC_VECTOR_STORE_DIR` names the store. The folder of the
/// working directory is listed, never opened, and may be another database's; so one that was set
/// aside and holds vectors of this database comes before it. The checks that cost nothing come first.
pub fn left_behind_vectors(
    db: &cozo::DbInstance,
    working_dir: &Path,
) -> Result<Option<LeftBehindVectors>> {
    if config::store_is_named() {
        return Ok(None);
    }
    let store_dir = store_dir_for_db(db);
    let workspace = working_dir.join(".archon");
    let inner = store_dir.join(config::DEFAULT_STORE_DIR);
    let old = workspace.join(config::DEFAULT_STORE_DIR);
    let too_deep = holds_rows(&inner);
    let in_workspace = !same_folder(&old, &store_dir) && holds_rows(&old);
    let set_aside = set_aside(&store_dir);
    if !too_deep && !in_workspace && set_aside.is_empty() {
        return Ok(None);
    }
    if let Some(store) = DocVectorStore::existing_for_db(db)?
        && store.holds_vectors()?
    {
        return Ok(None);
    }
    // Last, because it reads every chunk of the database.
    let indexed_chunks = crate::store::count_indexed_chunks(db)?;
    if indexed_chunks == 0 {
        return Ok(None);
    }
    let (old_dir, place) = if too_deep {
        (inner, OldPlace::TooDeep)
    } else if let Some(dir) = with_most_vectors_of(db, set_aside)? {
        (dir, OldPlace::SetAside)
    } else if !in_workspace {
        return Ok(None);
    } else if has_indexed_chunks(&workspace.join("archon-data.db")) {
        (old, OldPlace::SharedWorkingDir)
    } else {
        (old, OldPlace::WorkingDir)
    };
    Ok(Some(LeftBehindVectors {
        old_dir,
        store_dir,
        indexed_chunks,
        place,
    }))
}

impl LeftBehindVectors {
    /// What to tell the person: where the vectors are, then the two commands that bring them back,
    /// each on a line of its own to be typed as it stands, then the other way out.
    pub fn note(&self) -> String {
        let (store, old) = (self.store_dir.display(), self.old_dir.display());
        let set_aside = "set the folder without vectors aside (this version made it, and it is \
                         not empty; if it is not there yet, go on)";
        let (found, what_to_do) = match self.place {
            OldPlace::WorkingDir => (
                format!(
                    "Archon 1.9.3 kept vectors in the working directory, and {old} still has some."
                ),
                format!("{set_aside} and move the old one into its place"),
            ),
            OldPlace::SharedWorkingDir => (
                format!(
                    "Archon 1.9.3 kept vectors in the working directory, and {old} still has some, \
                     also those of the workspace's own store."
                ),
                format!("{set_aside} and copy the old one into its place"),
            ),
            OldPlace::TooDeep => (
                format!("The old vectors are one level too deep, in {old}."),
                "set the outer folder aside and move the inner one into its place".to_string(),
            ),
            OldPlace::SetAside => (
                format!("The vectors are in a folder that was set aside, {old}."),
                format!("{set_aside} and move that one into its place"),
            ),
        };
        let [aside, bring] = self.steps(cfg!(windows));
        format!(
            "Note: {} chunk(s) are indexed, but {store} holds no vectors. {found} While no archon \
             runs, {what_to_do}:\n  {aside}\n  {bring}\nOr leave the folders as they are and set \
             ARCHON_DOC_VECTOR_STORE_DIR to {old}.",
            self.indexed_chunks
        )
    }

    /// The two commands. The folder in the way is renamed, not deleted: an ingest prints the note
    /// before it writes the first new vector there. On Windows both work in PowerShell and in the
    /// command prompt, and robocopy, unlike `move`, also reaches another drive.
    fn steps(&self, windows: bool) -> [String; 2] {
        let aside = free_name_beside(&self.store_dir);
        // An inner folder goes along with the outer one.
        let old = match self.old_dir.strip_prefix(&self.store_dir) {
            Ok(inner) => aside.join(inner),
            Err(_) => self.old_dir.clone(),
        };
        let copy = self.place == OldPlace::SharedWorkingDir;
        let [store, aside, old] = [&self.store_dir, &aside, &old].map(|p| quoted(p, windows));
        if windows {
            let how = if copy { "/E" } else { "/E /MOVE" };
            [
                format!("move {store} {aside}"),
                format!("robocopy {old} {store} {how}"),
            ]
        } else {
            let how = if copy { "cp -R" } else { "mv" };
            [
                format!("mv {store} {aside}"),
                format!("{how} {old} {store}"),
            ]
        }
    }
}

/// `<dir>-aside`, or the first `<dir>-aside-<n>` that is not there: into a folder that is there,
/// `mv` would move the other.
fn free_name_beside(dir: &Path) -> PathBuf {
    let named = |end: &str| {
        let mut name = dir.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    };
    let mut free = named("-aside");
    let mut n = 1;
    while free.exists() {
        n += 1;
        free = named(&format!("-aside-{n}"));
    }
    free
}

/// The folders with rows among those that were set aside beside the store `store_dir`, under the
/// names of [`free_name_beside`], and one level inside them: into a folder that is there, `mv` moves
/// the store.
fn set_aside(store_dir: &Path) -> Vec<PathBuf> {
    let (Some(parent), Some(name)) = (store_dir.parent(), store_dir.file_name()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let start = format!("{}-aside", name.to_string_lossy());
    let beside = entries.flatten().map(|entry| entry.path()).filter(|path| {
        let name = path.file_name().map(|name| name.to_string_lossy());
        name.is_some_and(|name| name.starts_with(&start))
    });
    let mut folders: Vec<_> = beside
        .flat_map(|dir| [dir.join(name), dir])
        .filter(|dir| holds_rows(dir))
        .collect();
    folders.sort();
    folders
}

/// The folder among `folders` with vectors for the most indexed chunks of `db`; `None` when none has
/// one. A folder that cannot be read is passed over.
fn with_most_vectors_of(db: &cozo::DbInstance, folders: Vec<PathBuf>) -> Result<Option<PathBuf>> {
    if folders.is_empty() {
        return Ok(None);
    }
    let indexed = missing::indexed_chunk_ids(db)?;
    let mut best = (0, None);
    for dir in folders {
        let held = match missing::chunk_ids_with_a_vector_in(&dir) {
            Ok(held) => held,
            Err(error) => {
                tracing::warn!("cannot read the vectors in {}: {error:#}", dir.display());
                continue;
            }
        };
        let of_db = indexed.iter().filter(|id| held.contains(id.as_bytes()));
        let count = of_db.count();
        if count > best.0 {
            best = (count, Some(dir));
        }
    }
    Ok(best.1)
}

/// `path` as one word of the shell. A Windows path has no quotation mark in it.
fn quoted(path: &Path, windows: bool) -> String {
    let path = path.to_string_lossy();
    if windows {
        format!("\"{path}\"")
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

/// Whether the database at `path` has indexed chunks. One that cannot be read counts as if it had,
/// because a copy of the vectors is right in either case.
fn has_indexed_chunks(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let count = archon_cozo::open_sqlite_guarded_instance(
        &path.to_string_lossy(),
        "open the workspace's document store",
        archon_cozo::CozoGuardConfig::for_interactive_db_path(path),
    )
    .and_then(|db| crate::store::count_indexed_chunks(&db));
    match count {
        Ok(count) => count > 0,
        Err(error) => !format!("{error:#}").contains(crate::errors::COZO_RELATION_NOT_FOUND),
    }
}

impl DocVectorStore {
    /// Whether the store holds a vector of any provider; reads one row.
    pub(super) fn holds_vectors(&self) -> Result<bool> {
        let prefix = vector_prefix(None);
        let first = self.db.prefix_iterator(prefix.as_bytes()).next();
        let first = first
            .transpose()
            .context("read the first RocksDB vector row")?;
        Ok(first.is_some_and(|(key, _)| key.starts_with(prefix.as_bytes())))
    }
}

/// Two names of one folder that exists.
fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Whether the vector store folder `dir` holds rows, judged by its list of files: RocksDB keeps rows
/// in `.sst` files, and the newest in a `.log` file that has no bytes while there are none. Opening
/// the store instead would write to the folder.
fn holds_rows(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        match path.extension().and_then(|extension| extension.to_str()) {
            Some("sst") => true,
            Some("log") => entry.metadata().is_ok_and(|file| file.len() > 0),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The form for Windows is checked here on every system; a run of it needs a Windows shell.
    #[test]
    fn the_steps_have_the_form_that_each_system_needs() {
        let tmp = tempfile::tempdir().unwrap();
        let store = tmp.path().join("doc-vector-store");
        let old = tmp.path().join("ws");
        let steps = |place, old_dir: &Path, windows| {
            let found = LeftBehindVectors {
                old_dir: old_dir.to_path_buf(),
                store_dir: store.clone(),
                indexed_chunks: 1,
                place,
            };
            found.steps(windows)
        };
        let (s, o) = (store.display(), old.display());

        let mv = format!("mv '{s}' '{s}-aside'");
        let place = OldPlace::WorkingDir;
        assert_eq!(
            steps(place, &old, false),
            [mv.clone(), format!("mv '{o}' '{s}'")]
        );
        let moved = format!("move \"{s}\" \"{s}-aside\"");
        assert_eq!(
            steps(place, &old, true),
            [moved.clone(), format!("robocopy \"{o}\" \"{s}\" /E /MOVE")]
        );
        let place = OldPlace::SharedWorkingDir;
        assert_eq!(
            steps(place, &old, false),
            [mv, format!("cp -R '{o}' '{s}'")]
        );
        assert_eq!(
            steps(place, &old, true),
            [moved, format!("robocopy \"{o}\" \"{s}\" /E")]
        );

        // The inner folder is where the first step has put it, under a name that is free. One that
        // was set aside stays where it is.
        let aside = tmp.path().join("doc-vector-store-aside");
        std::fs::create_dir(&aside).unwrap();
        let within = aside.join("doc-vector-store");
        assert_eq!(
            steps(OldPlace::SetAside, &within, true),
            [
                format!("move \"{s}\" \"{s}-aside-2\""),
                format!("robocopy \"{}\" \"{s}\" /E /MOVE", within.display())
            ]
        );
        let inner = Path::new("doc-vector-store-aside-2").join("doc-vector-store");
        let inner = tmp.path().join(inner);
        assert_eq!(
            steps(OldPlace::TooDeep, &store.join("doc-vector-store"), false),
            [
                format!("mv '{s}' '{s}-aside-2'"),
                format!("mv '{}' '{s}'", inner.display())
            ]
        );
    }
}
