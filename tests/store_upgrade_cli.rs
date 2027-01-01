//! What archon tells a person whose document store was written by archon 1.9.3: where the old
//! vectors are when the store lies outside the workspace, what `corpus-index ensure-schema` created,
//! and which documents have to be read again before they can have paragraphs.
//!
//! Each test runs the built binary in a scratch workspace with its own home folder, on a copy of
//! `tests/fixtures/store-1.9.3/archon-data.db`. The fixture has no vectors, so the tests that need
//! some write them, and mark its chunks as indexed, the way an index run does. No embedding model is
//! needed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use archon_docs::vector_store::{DocVectorStore, VectorWrite};
use cozo::{DbInstance, ScriptMutability};

#[path = "store_upgrade_cli/missing_vectors.rs"]
mod missing_vectors;
#[path = "store_upgrade_cli/way_back.rs"]
mod way_back;

const DOCS_DB: &str = "ARCHON_DOCS_DB_PATH";
const EVIDENCE_DB: &str = "ARCHON_EVIDENCE_DB_PATH";
const VECTOR_DIR: &str = "ARCHON_DOC_VECTOR_STORE_DIR";

/// The commands that look for vectors.
const VECTOR_COMMANDS: &[&[&str]] = &[
    &["docs", "index"],
    &["docs", "search", "roof"],
    &["docs", "search", "--mode", "semantic", "roof"],
    &["docs", "vector-status"],
];

/// What a successful run printed.
struct Ran {
    stdout: String,
    stderr: String,
}

impl Ran {
    /// The lines on standard error that say where the old vectors are.
    fn notes(&self) -> Vec<&str> {
        let lines = self.stderr.lines();
        lines.filter(|l| l.starts_with("Note: ")).collect()
    }

    /// The last two lines of the standard output.
    fn last_two(&self) -> Vec<&str> {
        let lines: Vec<&str> = self.stdout.lines().collect();
        lines[lines.len().saturating_sub(2)..].to_vec()
    }

    /// The vectors that `docs vector-status` counted.
    fn vectors(&self) -> &str {
        let mut lines = self.stdout.lines();
        let count = lines.find_map(|l| l.strip_prefix("Raw vectors:"));
        count.expect("a count of vectors").trim()
    }
}

/// A workspace `ws`, a home folder and a folder `elsewhere` beside it.
struct Scratch {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().to_path_buf();
        for folder in ["home", "ws/.archon", "elsewhere"] {
            std::fs::create_dir_all(root.join(folder)).expect("create folder");
        }
        Self { _tmp: tmp, root }
    }

    /// A copy of the 1.9.3 store at `relative`.
    fn store(&self, relative: &str) -> PathBuf {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-1.9.3/archon-data.db");
        let path = self.root.join(relative);
        std::fs::copy(fixture, &path).expect("copy the 1.9.3 store");
        path
    }

    /// [`Self::store`] with every chunk marked as indexed, also in the index queue.
    fn indexed_store(&self, relative: &str) -> PathBuf {
        let path = self.store(relative);
        let db = open_raw(&path);
        for (relation, column) in [
            ("doc_chunks", "embedding_status"),
            ("doc_index_queue", "status"),
        ] {
            let script = format!(
                "?[chunk_id, {column}] := *{relation}{{chunk_id}}, {column} = 'indexed' \
                 :update {relation} {{chunk_id => {column}}}"
            );
            db.run_script(&script, Default::default(), ScriptMutability::Mutable)
                .expect("mark the chunks as indexed");
        }
        path
    }

    /// The ids of the store's three chunks.
    fn chunk_ids(&self) -> Vec<String> {
        let copy = self.store("home/ids.db");
        let rows = read(&copy, "?[chunk_id] := *doc_chunks{chunk_id}");
        let ids = rows.iter().filter_map(|row| row[0].get_str());
        ids.map(str::to_string).collect()
    }

    /// A vector store at `dir` with a vector for each chunk of the store.
    fn write_vectors(&self, dir: &Path) {
        put_vectors(dir, &self.chunk_ids());
    }

    /// Where 1.9.3 keeps the vectors, wherever the database is.
    fn old_vectors(&self) -> PathBuf {
        self.root
            .join("ws")
            .join(".archon")
            .join("doc-vector-store")
    }

    fn vectors_beside_the_database(&self) -> PathBuf {
        self.root.join("elsewhere").join("doc-vector-store")
    }

    /// Runs archon, which has to succeed.
    fn run(&self, args: &[&str], envs: &[(&str, &Path)]) -> Ran {
        let home = self.root.join("home");
        let output = Command::new(env!("CARGO_BIN_EXE_archon"))
            .args(args)
            .current_dir(self.root.join("ws"))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env_remove(DOCS_DB)
            .env_remove(EVIDENCE_DB)
            .env_remove(VECTOR_DIR)
            .env("ARCHON_DOCS_EMBEDDING_PROVIDER", "disabled")
            .envs(envs.iter().copied())
            .stdin(std::process::Stdio::null())
            .output()
            .expect("run archon");
        let ran = Ran {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        let ok = output.status.success();
        assert!(ok, "archon {args:?}: {}\n{}", ran.stdout, ran.stderr);
        ran
    }

    /// No command that looks for vectors says anything about an old folder.
    fn assert_no_note(&self, envs: &[(&str, &Path)]) {
        for args in VECTOR_COMMANDS {
            let ran = self.run(args, envs);
            assert_eq!(ran.notes(), [""; 0], "archon {args:?}");
        }
    }
}

/// Opens the file with the database engine only: no archon code runs, so no relation is created.
fn open_raw(path: &Path) -> DbInstance {
    DbInstance::new("sqlite", path.to_string_lossy().as_ref(), "").expect("open the store")
}

fn read(path: &Path, script: &str) -> Vec<Vec<cozo::DataValue>> {
    let result = open_raw(path).run_script(script, Default::default(), ScriptMutability::Immutable);
    result.expect("read the store").rows
}

/// Writes a vector for each of `ids` to the vector store at `dir`.
fn put_vectors(dir: &Path, ids: &[String]) {
    let store = DocVectorStore::open(dir).expect("open a vector store");
    let rows: Vec<_> = ids
        .iter()
        .map(|id| VectorWrite {
            chunk_id: id,
            content_hash: id,
            provider: "openai-compatible",
            embedding: &[0.6, 0.8],
        })
        .collect();
    store.put_vectors(&rows).expect("write the vectors");
}

/// Every file below `dir` with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("list the folder") {
        let path = entry.expect("folder entry").path();
        if path.is_dir() {
            all.extend(files(&path));
        } else {
            let bytes = std::fs::read(&path).expect("read a file");
            all.insert(path, bytes);
        }
    }
    all
}

#[test]
fn old_vectors_in_the_workspace_are_named_once_with_the_move_and_left_alone() {
    // Only the ends of the paths: the command resolves links in the temporary folder's own path.
    let old = Path::new("ws").join(".archon").join("doc-vector-store");
    let new = Path::new("elsewhere").join("doc-vector-store");
    let (old, new) = (old.to_string_lossy(), new.to_string_lossy());
    for variable in [DOCS_DB, EVIDENCE_DB] {
        let scratch = Scratch::new();
        let db = scratch.indexed_store("elsewhere/docs.db");
        scratch.write_vectors(&scratch.old_vectors());
        let before = files(&scratch.old_vectors());

        // Twice: the first round leaves an empty vector store beside the database.
        for args in VECTOR_COMMANDS.iter().chain(VECTOR_COMMANDS) {
            let ran = scratch.run(args, &[(variable, &db)]);
            let notes = ran.notes();
            assert_eq!(
                notes.len(),
                1,
                "{variable}: archon {args:?} says once where the old vectors are:\n{}",
                ran.stderr
            );
            for part in ["3 chunk(s)", &old, "move the old one into its place", &new] {
                assert!(notes[0].contains(part), "`{part}` is not in {}", notes[0]);
            }
            assert!(ran.stderr.contains(VECTOR_DIR), "{}", ran.stderr);
            assert!(!ran.stdout.contains("Note: "), "{}", ran.stdout);
        }
        assert!(
            files(&scratch.old_vectors()) == before,
            "a command changed the old folder"
        );
    }
}

#[test]
fn both_ways_out_bring_the_old_vectors_back_and_end_the_note() {
    let scratch = Scratch::new();
    let db = scratch.indexed_store("elsewhere/docs.db");
    let (old, new) = (scratch.old_vectors(), scratch.vectors_beside_the_database());
    scratch.write_vectors(&old);
    let status = ["docs", "vector-status"];
    let only_db: &[(&str, &Path)] = &[(DOCS_DB, &db)];
    let ran = scratch.run(&status, only_db);
    assert_eq!((ran.vectors(), ran.notes().len()), ("0", 1));

    let named: &[(&str, &Path)] = &[(DOCS_DB, &db), (VECTOR_DIR, &old)];
    assert_eq!(scratch.run(&status, named).vectors(), "3");
    scratch.assert_no_note(named);
    // Whoever names a folder means it, also one without vectors.
    let third = scratch.root.join("third");
    scratch.assert_no_note(&[(DOCS_DB, &db), (VECTOR_DIR, &third)]);

    std::fs::remove_dir_all(&new).expect("remove the empty folder");
    std::fs::rename(&old, &new).expect("move the old folder");
    assert_eq!(scratch.run(&status, only_db).vectors(), "3");
    scratch.assert_no_note(only_db);
}

#[test]
fn a_store_in_the_workspace_never_gets_the_note() {
    let scratch = Scratch::new();
    let db = scratch.indexed_store("ws/.archon/archon-data.db");
    let relative = Path::new(".archon").join("archon-data.db");
    scratch.assert_no_note(&[]);
    scratch.write_vectors(&scratch.old_vectors());
    // The default store, also when a variable names it.
    scratch.assert_no_note(&[]);
    scratch.assert_no_note(&[(DOCS_DB, &db)]);
    scratch.assert_no_note(&[(DOCS_DB, &relative)]);

    // A store that lost its vectors and still has other rows.
    let store = DocVectorStore::open(scratch.old_vectors()).expect("open the vector store");
    let ids = scratch.chunk_ids();
    assert_eq!(store.remove_chunk_vectors(&ids).expect("remove them"), 3);
    drop(store);
    scratch.assert_no_note(&[]);
}

#[test]
fn nothing_is_said_when_no_old_vector_is_missing() {
    // The vectors are beside the database; the workspace has a vector store of its own.
    let scratch = Scratch::new();
    let db = scratch.indexed_store("elsewhere/docs.db");
    scratch.write_vectors(&scratch.old_vectors());
    scratch.write_vectors(&scratch.vectors_beside_the_database());
    scratch.assert_no_note(&[(DOCS_DB, &db)]);

    // No chunk was ever indexed.
    let scratch = Scratch::new();
    let db = scratch.store("elsewhere/docs.db");
    scratch.write_vectors(&scratch.old_vectors());
    let ran = scratch.run(&["docs", "vector-status"], &[(DOCS_DB, &db)]);
    assert_eq!(ran.notes(), [""; 0]);

    // An exact search uses no vectors.
    let scratch = Scratch::new();
    let db = scratch.indexed_store("elsewhere/docs.db");
    scratch.write_vectors(&scratch.old_vectors());
    let exact = ["docs", "search", "--mode", "exact", "roof"];
    let ran = scratch.run(&exact, &[(DOCS_DB, &db)]);
    assert_eq!(ran.notes(), [""; 0]);
}

#[test]
fn an_old_folder_without_vectors_is_not_named() {
    let scratch = Scratch::new();
    let db = scratch.indexed_store("elsewhere/docs.db");
    scratch.assert_no_note(&[(DOCS_DB, &db)]);

    std::fs::create_dir_all(scratch.old_vectors()).expect("an empty folder");
    scratch.assert_no_note(&[(DOCS_DB, &db)]);

    // What a command leaves that opened the store and wrote no vector, once and once more.
    for _ in 0..2 {
        drop(DocVectorStore::open(scratch.old_vectors()).expect("create an empty vector store"));
        scratch.assert_no_note(&[(DOCS_DB, &db)]);
    }
}

#[test]
fn ensure_schema_says_how_many_relations_it_created() {
    let ensure = ["corpus-index", "ensure-schema"];
    let scratch = Scratch::new();
    let db = scratch.store("elsewhere/docs.db");
    assert_eq!(
        scratch.run(&ensure, &[(DOCS_DB, &db)]).last_two(),
        ["search indexes created: 2", "relations created: 13"]
    );
    assert_eq!(
        scratch.run(&ensure, &[(DOCS_DB, &db)]).last_two(),
        ["search indexes created: 0", "relations created: 0"]
    );

    // A store that is not there yet: everything in the new store counts.
    let new = scratch.root.join("elsewhere").join("new.db");
    let ran = scratch.run(&ensure, &[(DOCS_DB, &new)]);
    let names = read(&new, "::relations");
    let is_index = |row: &&Vec<cozo::DataValue>| row[0].get_str().unwrap_or("").contains(':');
    let indexes = names.iter().filter(is_index).count();
    let relations = names.len() - indexes;
    assert!(relations > 13, "{relations} relations in a new store");
    assert_eq!(
        ran.last_two(),
        [
            format!("search indexes created: {indexes}"),
            format!("relations created: {relations}")
        ]
    );
}

#[test]
fn build_paragraphs_names_the_reprocess_for_an_old_pdf_and_is_silent_for_a_text_file() {
    let scratch = Scratch::new();
    let db = scratch.store("elsewhere/docs.db");
    let documents = read(
        &db,
        "?[document_id, media_type] := *doc_sources{document_id, media_type}",
    );
    let id = |media_type: &str| {
        let mut rows = documents.iter();
        let row = rows.find(|r| r[1].get_str() == Some(media_type));
        let row = row.unwrap_or_else(|| panic!("no {media_type} in the store"));
        row[0].get_str().expect("an id").to_string()
    };
    let (pdf, text) = (id("application/pdf"), id("text/plain"));
    let build = |which: &[&str]| {
        let args = [&["corpus-index", "build-paragraphs"], which].concat();
        let ran = scratch.run(&args, &[(DOCS_DB, &db)]);
        let lines = ran.stderr.lines();
        let lines = lines.filter(|l| l.starts_with("build-paragraphs: "));
        lines.map(str::to_string).collect::<Vec<_>>()
    };

    let expected = format!(
        "build-paragraphs: WARNING {pdf} produced 0 paragraph rows: the PDF was stored without layout. \
         Run `archon docs reprocess {pdf}` to read it again (a scan also needs Marker)"
    );
    assert_eq!(build(&["--doc", &pdf]), [expected.as_str()]);
    assert_eq!(
        build(&["--doc", &text]),
        [""; 0],
        "a text file has no layout"
    );
    assert_eq!(build(&["--all"]), [expected.as_str()]);
}
