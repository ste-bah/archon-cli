//! The sidecar compiled into the binary, written out on first use.
//!
//! An installed or copied `archon` has no checkout beside it, so no `scripts/` to find. The
//! sidecar is the entry script `archon_pdf_native_sidecar.py` and the package `archon_pdf_native/`
//! it loads from the folder beside it; every file of both is part of the binary (`include_bytes!`
//! of the checked-in file, by a path relative to this source file, so no build host directory is
//! stored). They are written to `<run dir>/sidecar-<hash>/`, where `<hash>` is the first 16 hex
//! digits of a SHA-256 over every file's relative path, length and bytes: a binary built from a
//! changed sidecar gets a new folder, and the old folder is left for whichever binary wrote it.
//!
//! The set is written into a temporary folder beside it and renamed into place whole, so a
//! `sidecar-<hash>/` folder is only ever seen complete: a write cut short leaves a `.sidecar-*`
//! folder that is never run, and of archon processes that start together one writes while the others
//! wait for it (`pdf_native_place.rs`). A folder is never run with files other
//! than its own: one with a file changed (an edit), missing or added (a module or bytecode Python
//! would run), or a file or a link in its place, is set aside and replaced, before every run.
//! A run directory that is a link is an error: it may come with a project folder, and archon would
//! write and run its programs in a folder that somebody else chose.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use sha2::{Digest, Sha256};

/// The entry script's file name, inside its `sidecar-<hash>/` folder.
pub(super) const SCRIPT_FILE: &str = "archon_pdf_native_sidecar.py";

/// Every file of the sidecar as it was when this binary was built: the entry script, then the
/// package's modules, each by its path below the `sidecar-<hash>/` folder (`/`-separated; written
/// with the platform's separator). A module added to `scripts/archon_pdf_native/` must be listed
/// here: `sidecar_resolution_every_package_file_is_embedded` names any that is not.
// Each path is a literal (no macro, no `concat!`): a test that reads every embedded resource for the
// environment names it uses resolves `include_bytes!` arguments from the source text.
pub(super) const FILES: &[(&str, &[u8])] = &[
    (
        SCRIPT_FILE,
        include_bytes!("../../../scripts/archon_pdf_native_sidecar.py"),
    ),
    (
        "archon_pdf_native/__init__.py",
        include_bytes!("../../../scripts/archon_pdf_native/__init__.py"),
    ),
    (
        "archon_pdf_native/blocks.py",
        include_bytes!("../../../scripts/archon_pdf_native/blocks.py"),
    ),
    (
        "archon_pdf_native/clipped_text.py",
        include_bytes!("../../../scripts/archon_pdf_native/clipped_text.py"),
    ),
    (
        "archon_pdf_native/common.py",
        include_bytes!("../../../scripts/archon_pdf_native/common.py"),
    ),
    (
        "archon_pdf_native/doubled_glyphs.py",
        include_bytes!("../../../scripts/archon_pdf_native/doubled_glyphs.py"),
    ),
    (
        "archon_pdf_native/engines.py",
        include_bytes!("../../../scripts/archon_pdf_native/engines.py"),
    ),
    (
        "archon_pdf_native/equations.py",
        include_bytes!("../../../scripts/archon_pdf_native/equations.py"),
    ),
    (
        "archon_pdf_native/footnotes.py",
        include_bytes!("../../../scripts/archon_pdf_native/footnotes.py"),
    ),
    (
        "archon_pdf_native/front_pages.py",
        include_bytes!("../../../scripts/archon_pdf_native/front_pages.py"),
    ),
    (
        "archon_pdf_native/glyph_repair.py",
        include_bytes!("../../../scripts/archon_pdf_native/glyph_repair.py"),
    ),
    (
        "archon_pdf_native/glyph_tables.py",
        include_bytes!("../../../scripts/archon_pdf_native/glyph_tables.py"),
    ),
    (
        "archon_pdf_native/heading_numbers.py",
        include_bytes!("../../../scripts/archon_pdf_native/heading_numbers.py"),
    ),
    (
        "archon_pdf_native/heading_styles.py",
        include_bytes!("../../../scripts/archon_pdf_native/heading_styles.py"),
    ),
    (
        "archon_pdf_native/headings.py",
        include_bytes!("../../../scripts/archon_pdf_native/headings.py"),
    ),
    (
        "archon_pdf_native/main.py",
        include_bytes!("../../../scripts/archon_pdf_native/main.py"),
    ),
    (
        "archon_pdf_native/model.py",
        include_bytes!("../../../scripts/archon_pdf_native/model.py"),
    ),
    (
        "archon_pdf_native/mupdf_chars.py",
        include_bytes!("../../../scripts/archon_pdf_native/mupdf_chars.py"),
    ),
    (
        "archon_pdf_native/mupdf_layout.py",
        include_bytes!("../../../scripts/archon_pdf_native/mupdf_layout.py"),
    ),
    (
        "archon_pdf_native/native_equations.py",
        include_bytes!("../../../scripts/archon_pdf_native/native_equations.py"),
    ),
    (
        "archon_pdf_native/native_extras.py",
        include_bytes!("../../../scripts/archon_pdf_native/native_extras.py"),
    ),
    (
        "archon_pdf_native/note_signs.py",
        include_bytes!("../../../scripts/archon_pdf_native/note_signs.py"),
    ),
    (
        "archon_pdf_native/output.py",
        include_bytes!("../../../scripts/archon_pdf_native/output.py"),
    ),
    (
        "archon_pdf_native/postprocess.py",
        include_bytes!("../../../scripts/archon_pdf_native/postprocess.py"),
    ),
    (
        "archon_pdf_native/reference_entries.py",
        include_bytes!("../../../scripts/archon_pdf_native/reference_entries.py"),
    ),
    (
        "archon_pdf_native/reference_lines.py",
        include_bytes!("../../../scripts/archon_pdf_native/reference_lines.py"),
    ),
    (
        "archon_pdf_native/references.py",
        include_bytes!("../../../scripts/archon_pdf_native/references.py"),
    ),
    (
        "archon_pdf_native/selftest.py",
        include_bytes!("../../../scripts/archon_pdf_native/selftest.py"),
    ),
    (
        "archon_pdf_native/table_cells.py",
        include_bytes!("../../../scripts/archon_pdf_native/table_cells.py"),
    ),
    (
        "archon_pdf_native/table_columns.py",
        include_bytes!("../../../scripts/archon_pdf_native/table_columns.py"),
    ),
    (
        "archon_pdf_native/table_rows.py",
        include_bytes!("../../../scripts/archon_pdf_native/table_rows.py"),
    ),
    (
        "archon_pdf_native/text_kinds.py",
        include_bytes!("../../../scripts/archon_pdf_native/text_kinds.py"),
    ),
    (
        "archon_pdf_native/tsv.py",
        include_bytes!("../../../scripts/archon_pdf_native/tsv.py"),
    ),
];

/// The folder name for a set of files: `sidecar-` and the first 16 hex digits of the SHA-256 over
/// each file's relative path, a zero byte, its length (8 bytes, little-endian) and its bytes.
pub(super) fn folder_name_for(files: &[(&str, &[u8])]) -> String {
    let mut hash = Sha256::new();
    for (rel, bytes) in files {
        hash.update(rel.as_bytes());
        hash.update([0u8]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    let digest = hex::encode(hash.finalize());
    format!("sidecar-{}", &digest[..16])
}

/// `rel` (`/`-separated) below `dir`, one path component per segment, so the platform's separator
/// is used (`\` on Windows).
pub(super) fn native_path(dir: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(dir.to_path_buf(), |path, part| path.join(part))
}

/// Write the embedded sidecar below `run_dir` (created when missing). `Err` names the path that
/// could not be made or written and the system's reason.
pub(super) fn materialise(run_dir: &Path) -> Result<Placed, String> {
    let placed = materialise_files(run_dir, FILES)?;
    let mut written = WRITTEN.lock().unwrap_or_else(PoisonError::into_inner);
    written.insert(placed.entry.clone(), run_dir.to_path_buf());
    Ok(placed)
}

/// The entry scripts [`materialise`] gave in this process, each with its run directory: a script a
/// user named, which may even be in the same folder, pinned with an edit, is none of them.
static WRITTEN: Mutex<BTreeMap<PathBuf, PathBuf>> = Mutex::new(BTreeMap::new());

/// The run directory of an entry script that [`materialise`] gave; none for any other script.
pub(super) fn run_dir_of(script: &Path) -> Option<PathBuf> {
    let written = WRITTEN.lock().unwrap_or_else(PoisonError::into_inner);
    written.get(script).cloned()
}

/// [`materialise`] again for an entry script it gave; nothing for any other script.
pub(super) fn recheck(script: &Path) -> Result<Option<Placed>, String> {
    run_dir_of(script).map(|dir| materialise(&dir)).transpose()
}

/// Whether the folder of `script`, an entry script that [`materialise`] gave, holds the set. A file that
/// cannot be read now does not speak against it.
pub(super) fn is_whole(script: &Path) -> bool {
    script
        .parent()
        .is_some_and(|folder| place::holds(folder, FILES))
}

#[path = "pdf_native_place.rs"]
mod place;
#[cfg(test)]
pub(super) use place::LOCK;
pub(super) use place::{Placed, materialise_files};

// The writes themselves; the tests that read the checkout (the embedded set against it, the
// resolution order) are in pdf_native_script_tests.rs.
#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::super::RUN_DIR_REL;
    use super::super::pdf_native_script_tests::{names_in, set_folder};
    use super::*;

    /// A two-file sidecar whose module holds `text`.
    fn small_set(text: &'static [u8]) -> [(&'static str, &'static [u8]); 2] {
        [
            (SCRIPT_FILE, b"# entry\n"),
            ("archon_pdf_native/__init__.py", text),
        ]
    }

    #[test]
    fn sidecar_resolution_changed_script_gets_a_new_folder_and_the_old_one_stays() {
        // A rebuild with a changed module: its set goes to a new sidecar-<hash>/ folder, the old
        // folder and its files are left as they were, and each folder holds its own text.
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join(RUN_DIR_REL);
        let old = materialise_files(&run, &small_set(b"# v1\n"))
            .unwrap()
            .entry;
        let new = materialise_files(&run, &small_set(b"# v2\n"))
            .unwrap()
            .entry;

        assert_ne!(old.parent(), new.parent(), "a new folder");
        let module =
            |entry: &Path| std::fs::read(entry.with_file_name("archon_pdf_native/__init__.py"));
        assert_eq!(module(&old).unwrap(), b"# v1\n", "old left");
        assert_eq!(module(&new).unwrap(), b"# v2\n");
        let v2 = [
            (SCRIPT_FILE.to_string(), b"# entry\n".to_vec()),
            (
                "archon_pdf_native/__init__.py".to_string(),
                b"# v2\n".to_vec(),
            ),
        ];
        assert_eq!(
            new.parent().unwrap().file_name().unwrap(),
            set_folder(&v2).as_str()
        );
        assert_eq!(names_in(&run).len(), 2);
    }

    #[test]
    fn sidecar_resolution_replaces_a_set_with_other_bytes() {
        // This binary's folder with an edited entry and a module missing (an edit, a copy cut short
        // by hand) is never run: it is set aside and the embedded set renamed into its place.
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join(RUN_DIR_REL);
        let folder = run.join(folder_name_for(FILES));
        std::fs::create_dir_all(folder.join("archon_pdf_native")).unwrap();
        std::fs::write(folder.join(SCRIPT_FILE), "# half a scri").unwrap();

        let script = materialise(&run).unwrap().entry;

        assert_eq!(script, folder.join(SCRIPT_FILE));
        for (rel, bytes) in FILES {
            let on_disk = std::fs::read(native_path(&folder, rel)).unwrap();
            assert!(on_disk == *bytes, "{rel} rewritten");
        }
        assert_eq!(
            names_in(&run),
            [folder_name_for(FILES)],
            "nothing left aside"
        );
    }

    #[test]
    fn sidecar_resolution_rewrites_a_module_edited_to_the_same_length() {
        // One module edited in place to other bytes of the same length: the folder is found by its
        // bytes, not by its names or sizes, so it is not run as it is, and nothing is left aside.
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join(RUN_DIR_REL);
        let script = materialise(&run).unwrap().entry;
        let folder = script.parent().unwrap().to_path_buf();
        let (rel, bytes) = FILES
            .iter()
            .find(|(rel, bytes)| *rel != SCRIPT_FILE && !bytes.is_empty())
            .unwrap();
        let mut edited = bytes.to_vec();
        edited[0] ^= 1;
        std::fs::write(native_path(&folder, rel), &edited).unwrap();

        assert_eq!(materialise(&run).unwrap().entry, script);

        let on_disk = std::fs::read(native_path(&folder, rel)).unwrap();
        assert!(on_disk == *bytes, "{rel} rewritten");
        assert_eq!(
            names_in(&run),
            [folder_name_for(FILES)],
            "nothing left aside"
        );
    }

    #[test]
    fn sidecar_resolution_a_cut_short_or_older_set_is_never_run() {
        // A temporary folder left by a write cut short, and an older binary's folder: neither is
        // used or touched; this binary's set goes to its own folder.
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join(RUN_DIR_REL);
        let cut = run.join(".sidecar-AbCdEf.tmp");
        std::fs::create_dir_all(&cut).unwrap();
        std::fs::write(cut.join(SCRIPT_FILE), "# half").unwrap();
        let older = materialise_files(&run, &small_set(b"# older\n"))
            .unwrap()
            .entry;

        let script = materialise(&run).unwrap().entry;

        let folder = folder_name_for(FILES);
        assert_eq!(script, run.join(&folder).join(SCRIPT_FILE));
        assert_eq!(std::fs::read(cut.join(SCRIPT_FILE)).unwrap(), b"# half");
        assert_eq!(std::fs::read(&older).unwrap(), b"# entry\n");
    }

    #[test]
    fn sidecar_resolution_archons_starting_together_share_one_complete_set() {
        // Eight writers at once on an empty run directory: each gets the same entry, the folder
        // holds every file with its bytes, and no temporary folder is left.
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join(RUN_DIR_REL);
        let start = std::sync::Barrier::new(8);
        let got: Vec<PathBuf> = std::thread::scope(|s| {
            let writers: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        materialise(&run).unwrap().entry
                    })
                })
                .collect();
            writers.into_iter().map(|w| w.join().unwrap()).collect()
        });
        let folder = run.join(folder_name_for(FILES));
        assert!(
            got.iter().all(|p| *p == folder.join(SCRIPT_FILE)),
            "{got:?}"
        );
        for (rel, bytes) in FILES {
            assert!(
                std::fs::read(native_path(&folder, rel)).unwrap() == *bytes,
                "{rel}"
            );
        }
        assert_eq!(names_in(&run), [folder_name_for(FILES)]);
    }

    #[test]
    fn sidecar_resolution_files_are_written_with_the_platform_separator() {
        // `archon_pdf_native/main.py` is two path components below the folder, so on Windows the
        // path is `...\\archon_pdf_native\\main.py`, never a `/` inside one component.
        let base = Path::new("run").join("sidecar-0123");
        let path = native_path(&base, "archon_pdf_native/main.py");
        assert_eq!(path, base.join("archon_pdf_native").join("main.py"));
        assert_eq!(path.components().count(), base.components().count() + 2);
    }
}
