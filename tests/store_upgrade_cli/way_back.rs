//! The way back to the old vectors: the commands that the note gives are typed as they are printed,
//! and afterwards the vectors are found.

use std::path::{Path, PathBuf};
use std::process::Command;

use archon_docs::vector_store::DocVectorStore;

use super::{DOCS_DB, Ran, Scratch, VECTOR_COMMANDS, VECTOR_DIR, files, put_vectors};

const STATUS: &[&str] = &["docs", "vector-status"];

/// The commands below the note, as printed.
fn steps(ran: &Ran) -> Vec<String> {
    let lines = ran.stderr.lines().skip_while(|l| !l.starts_with("Note: "));
    let steps = lines.skip(1).map_while(|l| l.strip_prefix("  "));
    steps.map(str::to_string).collect()
}

/// Types `line` in the system's shell. Its exit status is not looked at: robocopy reports success
/// with others than 0, and what counts is whether the vectors are found.
fn type_in_shell(line: &str) {
    #[cfg(windows)]
    let mut shell = {
        use std::os::windows::process::CommandExt;
        let mut shell = Command::new("cmd");
        shell.raw_arg(format!("/S /C \"{line}\""));
        shell
    };
    #[cfg(not(windows))]
    let mut shell = {
        let mut shell = Command::new("sh");
        shell.args(["-c", line]);
        shell
    };
    shell.output().expect("run the shell");
}

/// Whether `note` names `folder` itself, and not one below it or one with a longer name. Windows
/// takes either slash in a path: the tests join some with `/`, and archon prints `\`. It also prints
/// the path with its links resolved, and macOS has one in the temporary folder's path.
fn names(note: &str, folder: &Path) -> bool {
    let slashes = |text: &str| text.replace('\\', "/");
    let folder = archon_cozo::canonical_resource_path(folder).expect("resolve the folder");
    let folder = slashes(&folder.to_string_lossy());
    slashes(note).contains(&format!(", {folder}. "))
}

/// A 1.9.3 store outside the workspace, in a folder whose name a shell would take apart, and its
/// vectors in the workspace.
fn upgraded() -> (Scratch, PathBuf) {
    let scratch = Scratch::new();
    let folder = scratch.root.join("elsewhere").join("Ann's store");
    std::fs::create_dir(&folder).expect("create folder");
    let db = scratch.indexed_store("elsewhere/Ann's store/docs.db");
    scratch.write_vectors(&scratch.old_vectors());
    (scratch, db)
}

#[test]
fn the_steps_of_the_note_typed_as_printed_bring_the_old_vectors_back() {
    // The note of the first command, which found no folder beside the database, and of a later one.
    for commands_before in [0, 2] {
        let (scratch, db) = upgraded();
        let only_db: &[(&str, &Path)] = &[(DOCS_DB, &db)];
        for _ in 0..commands_before {
            scratch.run(STATUS, only_db);
        }
        let ran = scratch.run(STATUS, only_db);
        let note = ran.notes().join("\n");
        assert!(note.contains(" move ") && !note.contains("copy"), "{note}");
        let steps = steps(&ran);
        assert_eq!(steps.len(), 2, "{}", ran.stderr);
        steps.iter().for_each(|step| type_in_shell(step));

        assert_eq!(scratch.run(STATUS, only_db).vectors(), "3", "{steps:#?}");
        scratch.assert_no_note(only_db);
        assert!(!scratch.old_vectors().exists(), "the folder was moved");
    }
}

#[test]
fn a_folder_moved_one_level_too_deep_is_named_until_its_vectors_are_found() {
    let (scratch, db) = upgraded();
    let only_db: &[(&str, &Path)] = &[(DOCS_DB, &db)];
    scratch.run(STATUS, only_db);

    // The plain move, into the folder that the first command made.
    let store = db.with_file_name("doc-vector-store");
    let inner = store.join("doc-vector-store");
    std::fs::rename(scratch.old_vectors(), &inner).expect("move the old folder");
    let named = Path::new("Ann's store")
        .join("doc-vector-store")
        .join("doc-vector-store");
    for args in VECTOR_COMMANDS.iter().chain(VECTOR_COMMANDS) {
        let ran = scratch.run(args, only_db);
        let notes = ran.notes();
        assert_eq!(notes.len(), 1, "archon {args:?}:\n{}", ran.stderr);
        for part in ["3 chunk(s)", "one level too deep", &named.to_string_lossy()] {
            assert!(notes[0].contains(part), "`{part}` is not in {}", notes[0]);
        }
    }
    scratch.assert_no_note(&[(DOCS_DB, &db), (VECTOR_DIR, &inner)]);

    // An earlier first step left a folder under the name that the step would give.
    std::fs::create_dir(db.with_file_name("doc-vector-store-aside")).expect("take the name");
    let steps = steps(&scratch.run(STATUS, only_db));
    steps.iter().for_each(|step| type_in_shell(step));
    assert_eq!(scratch.run(STATUS, only_db).vectors(), "3", "{steps:#?}");
    scratch.assert_no_note(only_db);
}

#[test]
fn the_steps_of_the_note_typed_again_leave_a_note_that_brings_the_vectors_back() {
    let (scratch, db) = upgraded();
    let only_db: &[(&str, &Path)] = &[(DOCS_DB, &db)];
    let mut steps = steps(&scratch.run(STATUS, only_db));
    // Two rounds: the way back from a set-aside folder can be typed twice as well.
    for aside in ["doc-vector-store-aside", "doc-vector-store-aside-2"] {
        steps.iter().for_each(|step| type_in_shell(step));
        assert_eq!(scratch.run(STATUS, only_db).vectors(), "3", "{steps:#?}");
        steps.iter().for_each(|step| type_in_shell(step));

        let inner = Path::new(aside).join("doc-vector-store");
        let folder = db.with_file_name(&inner);
        let before = files(&folder);
        for args in VECTOR_COMMANDS.iter().chain(VECTOR_COMMANDS) {
            let ran = scratch.run(args, only_db);
            let notes = ran.notes();
            assert_eq!(notes.len(), 1, "archon {args:?}:\n{}", ran.stderr);
            for part in ["3 chunk(s)", "set aside", &inner.to_string_lossy()] {
                assert!(notes[0].contains(part), "`{part}` is not in {}", notes[0]);
            }
        }
        assert!(files(&folder) == before, "a command changed {aside}");
        scratch.assert_no_note(&[(DOCS_DB, &db), (VECTOR_DIR, &folder)]);
        steps = self::steps(&scratch.run(STATUS, only_db));
    }
    steps.iter().for_each(|step| type_in_shell(step));
    assert_eq!(scratch.run(STATUS, only_db).vectors(), "3", "{steps:#?}");
    scratch.assert_no_note(only_db);
}

#[test]
fn of_several_set_aside_folders_the_one_with_the_most_vectors_of_the_database_is_named() {
    let (scratch, db) = upgraded();
    let only_db: &[(&str, &Path)] = &[(DOCS_DB, &db)];
    let ids = scratch.chunk_ids();
    let others: Vec<String> = (0..9)
        .map(|n| format!("chunk-of-another-store-{n}"))
        .collect();
    let aside = |name: &str| db.with_file_name(format!("doc-vector-store-aside{name}"));
    std::fs::remove_dir_all(scratch.old_vectors()).expect("remove the old folder");

    // Folders without a vector of this database: an empty store, another database's vectors.
    drop(DocVectorStore::open(aside("")).expect("create an empty vector store"));
    put_vectors(&aside("-2").join("doc-vector-store"), &others);
    scratch.assert_no_note(only_db);

    put_vectors(&aside("-3"), &ids[..1]);
    put_vectors(&aside("-4"), &ids);
    put_vectors(&aside("-5").join("doc-vector-store"), &ids[..2]);
    // The workspace's folder may be another database's, so it comes after them.
    put_vectors(&scratch.old_vectors(), &others);
    let ran = scratch.run(STATUS, only_db);
    let note = ran.notes().join("\n");
    assert!(names(&note, &aside("-4")), "{note}");
    assert_eq!(note.matches("doc-vector-store-aside").count(), 1, "{note}");
    let steps = steps(&ran);
    steps.iter().for_each(|step| type_in_shell(step));
    assert_eq!(scratch.run(STATUS, only_db).vectors(), "3", "{steps:#?}");

    // The others stay for as long as somebody wants to keep them, and nothing is said of them.
    for folder in [aside("-3"), aside("-5").join("doc-vector-store")] {
        assert!(folder.exists(), "{}", folder.display());
    }
    scratch.assert_no_note(only_db);
}

#[test]
fn a_workspace_with_indexed_chunks_of_its_own_is_told_to_copy() {
    let (scratch, db) = upgraded();
    let only_db: &[(&str, &Path)] = &[(DOCS_DB, &db)];

    // A store of the workspace without indexed chunks needs no vectors.
    scratch.store("ws/.archon/archon-data.db");
    let note = scratch.run(STATUS, only_db).notes().join("\n");
    assert!(note.contains(" move ") && !note.contains("copy"), "{note}");

    scratch.indexed_store("ws/.archon/archon-data.db");
    let ran = scratch.run(STATUS, only_db);
    let note = ran.notes().join("\n");
    assert!(note.contains("copy") && !note.contains(" move "), "{note}");
    let steps = steps(&ran);
    steps.iter().for_each(|step| type_in_shell(step));
    assert_eq!(scratch.run(STATUS, only_db).vectors(), "3", "{steps:#?}");
    scratch.assert_no_note(only_db);
    // The workspace's own store still finds its vectors.
    assert_eq!(scratch.run(STATUS, &[]).vectors(), "3");
    scratch.assert_no_note(&[]);
}
