//! A store written by archon 1.9.3 opens with the current code, gains the new relations and keeps
//! its data.
//!
//! `tests/fixtures/store-1.9.3/archon-data.db` was written by an unchanged 1.9.3 binary; the README
//! beside it has the commands. Every test works on a copy in a temporary folder. The checks read the
//! relations themselves, every column of every row, before and after.
//!
//! To look at the upgraded store afterwards, set `STORE_UPGRADE_KEEP` to a folder: the reprocess test
//! copies the store there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use archon_docs::embed::LocalEmbeddingProvider;
use archon_docs::errors::DocsError;
use archon_docs::models::{DocumentStatus, SourceDocument};
use archon_knowledge::pipeline::{
    IngestOutcome, IngestSource, PipelineOptions, PipelineReport, Stage, StageStatus, ingest_path,
};
use archon_knowledge::{corpus, elements, paragraphs};
use archon_policy::{EffectivePolicy, PdfNativeEngine};
use cozo::{DataValue, DbInstance, ScriptMutability};
use serial_test::serial;

/// Relations that 1.9.3 does not have and that opening the store and `corpus-index ensure-schema`
/// create.
const NEW_RELATIONS: &[&str] = &[
    "corpus_claims",
    "corpus_clauses",
    "corpus_edges",
    "corpus_groups",
    "corpus_imports",
    "corpus_sources",
    "corpus_tensions",
    "corpus_terms",
    "doc_chunk_block_sizes",
    "doc_chunk_blocks",
    "doc_chunk_page_breaks",
    "doc_chunk_sentences",
    "doc_image_ocr_status",
];

/// Relations of the paragraph and element layers: created by the first build.
const LAYER_RELATIONS: &[&str] = &["doc_element_parts", "doc_elements", "doc_paragraphs"];

/// A relation's columns and all its rows.
type Relation = (Vec<String>, Vec<Vec<DataValue>>);
type Contents = BTreeMap<String, Relation>;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/store-1.9.3")
}

/// A copy of the 1.9.3 store and of its papers; the copied store names the copied papers.
struct Copy {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Copy {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        std::fs::create_dir_all(root.join("papers")).unwrap();
        std::fs::create_dir_all(root.join("store")).unwrap();
        for paper in ["garden-survey.pdf", "meeting-notes.txt"] {
            let from = fixture().join("papers").join(paper);
            std::fs::copy(from, root.join("papers").join(paper)).unwrap();
        }
        let copy = Self { _tmp: tmp, root };
        std::fs::copy(fixture().join("archon-data.db"), copy.db_path()).unwrap();
        // The fixture was ingested from /tmp/fixture/papers, which is not there. A user's papers are
        // where the store says, so the copy's two paths are changed, and nothing else.
        let db = open_raw(&copy.db_path());
        for old in first_column(&db, "?[source_path] := *doc_sources{source_path}") {
            let path = copy.papers().join(old.rsplit('/').next().unwrap());
            let script = "?[document_id, source_path] := *doc_sources{document_id, source_path: $old}, \
                          source_path = $new :update doc_sources {document_id => source_path}";
            let new = path.to_string_lossy();
            let params = [("old", old.as_str()), ("new", new.as_ref())]
                .map(|(k, v)| (k.to_string(), DataValue::from(v)));
            db.run_script(script, params.into(), ScriptMutability::Mutable)
                .unwrap();
        }
        copy
    }

    fn db_path(&self) -> PathBuf {
        self.root.join("store").join("archon-data.db")
    }

    fn papers(&self) -> PathBuf {
        self.root.join("papers")
    }
}

/// Opens the file with the database engine only: no archon code runs, so no relation is created.
fn open_raw(path: &Path) -> DbInstance {
    DbInstance::new("sqlite", path.to_string_lossy().as_ref(), "").unwrap()
}

/// What `archon corpus-index ensure-schema` does.
fn ensure_schema(path: &Path) -> Arc<DbInstance> {
    let db = archon_docs::acquire_docs_db(path).expect("the store opens");
    corpus::ensure_corpus_schema(&db).expect("the corpus relations are ensured");
    db
}

fn read(db: &DbInstance, script: &str) -> Vec<Vec<DataValue>> {
    db.run_script(script, Default::default(), ScriptMutability::Immutable)
        .unwrap_or_else(|e| panic!("{script}: {e}"))
        .rows
}

fn first_column(db: &DbInstance, script: &str) -> Vec<String> {
    let rows = read(db, script);
    rows.iter()
        .map(|r| r[0].get_str().unwrap().to_string())
        .collect()
}

/// Every relation of the store. An index (`relation:index`) has no rows that a script can read.
fn contents(db: &DbInstance) -> Contents {
    let mut all = Contents::new();
    for name in first_column(db, "::relations") {
        let columns = first_column(db, &format!("::columns {name}"));
        let rows = if name.contains(':') {
            Vec::new()
        } else {
            let list = columns.join(", ");
            read(db, &format!("?[{list}] := *{name}{{{list}}}"))
        };
        all.insert(name, (columns, rows));
    }
    all
}

fn sources(db: &DbInstance) -> Vec<SourceDocument> {
    archon_docs::store::list_doc_sources(db).unwrap()
}

fn document(db: &DbInstance, name: &str) -> SourceDocument {
    let found = sources(db)
        .into_iter()
        .find(|d| d.source_path.ends_with(name));
    found.unwrap_or_else(|| panic!("no document {name}"))
}

/// `(chunk id, content, sha256)` of a document's chunks, the hash checked against the content.
fn chunks(db: &DbInstance, document_id: &str) -> Vec<(String, String, String)> {
    let mut chunks = archon_docs::store::list_chunks_for_doc(db, document_id).unwrap();
    chunks.sort_by_key(|c| c.chunk_index);
    assert!(!chunks.is_empty(), "{document_id} has chunks");
    chunks
        .into_iter()
        .map(|c| {
            assert_eq!(
                archon_docs::hash::sha256_hex(c.content.as_bytes()),
                c.content_hash
            );
            (c.chunk_id, c.content, c.content_hash)
        })
        .collect()
}

/// Every relation of `before` is in `after` with the same columns and rows.
fn assert_kept(before: &Contents, after: &Contents) {
    for (name, (columns, rows)) in before {
        let (now_columns, now_rows) = after
            .get(name)
            .unwrap_or_else(|| panic!("relation {name} is gone"));
        assert_eq!(now_columns, columns, "columns of {name}");
        assert_eq!(now_rows, rows, "rows of {name}");
    }
}

/// Every row of `before` that does not name `document_id` is still in `after`, unchanged.
fn assert_other_rows_kept(before: &Contents, after: &Contents, document_id: &str) {
    for (name, (_, rows)) in before {
        for row in rows {
            let of_document = format!("{row:?}").contains(document_id);
            assert!(
                of_document || after[name].1.contains(row),
                "{name} lost {row:?}"
            );
        }
    }
}

async fn run(db: &DbInstance, db_path: &Path, source: IngestSource<'_>) -> PipelineReport {
    run_with(db, db_path, source, &EffectivePolicy::default()).await
}

async fn run_with(
    db: &DbInstance,
    db_path: &Path,
    source: IngestSource<'_>,
    policy: &EffectivePolicy,
) -> PipelineReport {
    let options = PipelineOptions::default();
    let report = ingest_path(db, Some(db_path), source, policy, options, &mut |_| {}).await;
    report.expect("the ingest stage runs")
}

/// Embeds a text as its folded byte histogram, in place of the downloaded model.
struct HistogramProvider;

impl LocalEmbeddingProvider for HistogramProvider {
    fn embed_chunks(&self, chunks: &[String]) -> Result<Vec<Vec<f32>>, DocsError> {
        let embed = |text: &String| {
            let mut v = [1e-3_f32; 8];
            text.bytes().for_each(|b| v[usize::from(b) % 8] += 1.0);
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.iter().map(|x| x / norm).collect()
        };
        Ok(chunks.iter().map(embed).collect())
    }

    fn embed_query(&self, query: &str) -> Result<Vec<f32>, DocsError> {
        Ok(self.embed_chunks(&[query.to_string()])?.remove(0))
    }

    fn dimension(&self) -> usize {
        8
    }

    fn backend_name(&self) -> &'static str {
        "store-upgrade-test-histogram"
    }
}

/// Whether this host can run the native PDF route of `policy`. Without it a test says so and stops;
/// where the runner declares what is missing (`ARCHON_TEST_REQUIRE_PDF_TOOLS=1` for poppler and
/// Python, `ARCHON_TEST_REQUIRE_PDF_PACKAGES=1` for the packages of an engine other than `tsv`) it
/// fails, because a skipped test proves nothing there (`archon_test_support::pdf_test_gate`).
fn native_pdf_route(test: &str, policy: &EffectivePolicy) -> bool {
    use archon_test_support::pdf_test_gate::{Lack, PdfTool};
    let pdf = &policy.docs.pdf;
    let python = archon_docs::pdf_native_source::PdfNativeSource::interpreter_for(pdf).0;
    let imports = match pdf.pdf_native_engine {
        PdfNativeEngine::Tsv => None,
        _ => Some("import pymupdf, pymupdf.layout, pymupdf4llm"),
    };
    let mut lacks = Vec::new();
    let pdftotext = std::process::Command::new("pdftotext").arg("-v").output();
    if !pdftotext.is_ok_and(|o| o.status.success()) {
        lacks.push(Lack::new(PdfTool::Poppler, "poppler's pdftotext"));
    }
    lacks.extend(archon_test_support::pdf_test_gate::missing_python(
        &python, &python, imports,
    ));
    archon_test_support::pdf_test_gate::pdf_tools_present(test, &lacks)
}

#[test]
fn store_upgrade_opens_with_the_new_relations_and_every_old_row() {
    let copy = Copy::new();
    let before = contents(&open_raw(&copy.db_path()));
    for name in NEW_RELATIONS.iter().chain(LAYER_RELATIONS) {
        assert!(
            !before.contains_key(*name),
            "{name} is in the fixture: a newer archon wrote it, so it tests no upgrade"
        );
    }
    let rows = |name: &str| before[name].1.len();
    assert_eq!((rows("doc_sources"), rows("doc_chunks")), (2, 3));
    assert_eq!((rows("doc_kb_memberships"), rows("kb_claims")), (2, 5));

    let db = ensure_schema(&copy.db_path());

    let after = contents(&db);
    assert_kept(&before, &after);
    for name in NEW_RELATIONS {
        let (_, rows) = after
            .get(*name)
            .unwrap_or_else(|| panic!("new relation {name} is missing"));
        assert_eq!(rows.len(), 0, "new relation {name} starts empty");
    }
    // The text of the old documents can be searched, through the index that 1.9.3 wrote.
    let hits = read(
        &db,
        "?[chunk_id] := ~doc_chunks:chunk_content_fts{chunk_id | query: 'moss', k: 5}",
    );
    assert_eq!(hits.len(), 1, "{hits:?}");
}

#[test]
fn store_upgrade_a_second_ensure_schema_changes_nothing() {
    let copy = Copy::new();
    let first = ensure_schema(&copy.db_path());
    let upgraded = contents(&first);
    let bytes = std::fs::read(copy.db_path()).unwrap();

    // Again in the same process.
    ensure_schema(&copy.db_path());
    assert_eq!(contents(&first), upgraded);
    assert!(
        std::fs::read(copy.db_path()).unwrap() == bytes,
        "the file changed"
    );

    // Again as a later run does it: an open of its own. An open store is shared inside a process, so
    // this one is a copy under another path.
    let later = copy.root.join("later.db");
    std::fs::copy(copy.db_path(), &later).unwrap();
    let second = ensure_schema(&later);
    assert_eq!(contents(&second), upgraded);
    assert!(std::fs::read(&later).unwrap() == bytes, "the file changed");
}

/// 1.9.3 stored text without layout blocks. The build commands have nothing to build from: they
/// succeed, write no row and leave the old rows alone.
#[test]
fn store_upgrade_layer_builds_on_old_documents_write_no_rows() {
    let copy = Copy::new();
    let before = contents(&open_raw(&copy.db_path()));
    let db = ensure_schema(&copy.db_path());
    let path = copy.db_path();

    for doc in sources(&db) {
        let built = paragraphs::build_document(&db, Some(&path), &doc.document_id).unwrap();
        assert_eq!((built.blocks_seen, built.rows_written), (0, 0));
        let built = elements::build_document(&db, Some(&path), &doc.document_id, &[]).unwrap();
        assert_eq!((built.tables, built.figures), (0, 0));
    }

    let after = contents(&db);
    assert_kept(&before, &after);
    for name in LAYER_RELATIONS {
        assert_eq!(after[*name].1.len(), 0, "{name}");
    }
}

/// Ingesting the same folder again does not read the old documents anew.
#[tokio::test]
#[serial(store_upgrade_embed)]
async fn store_upgrade_ingesting_the_folder_again_skips_the_old_documents() {
    let copy = Copy::new();
    let before = contents(&open_raw(&copy.db_path()));
    let db = ensure_schema(&copy.db_path());

    let report = run(&db, &copy.db_path(), IngestSource::Path(&copy.papers())).await;

    assert_eq!(report.documents, Vec::<String>::new());
    assert_eq!(report.ingest_failures, Vec::<String>::new());
    let IngestOutcome::Directory(result) = &report.ingest else {
        panic!("a folder was ingested: {:?}", report.ingest);
    };
    assert_eq!(
        (result.sources_registered, result.sources_skipped_duplicate),
        (0, 2),
        "{result:?}"
    );
    assert_kept(&before, &contents(&db));
}

/// A reprocess reads the source file. When the file is gone, the document stays as it was.
#[tokio::test]
#[serial(store_upgrade_embed)]
async fn store_upgrade_reprocess_without_the_source_file_changes_nothing() {
    let copy = Copy::new();
    std::fs::remove_dir_all(copy.papers()).unwrap();
    let before = contents(&open_raw(&copy.db_path()));
    let db = ensure_schema(&copy.db_path());

    let docs = sources(&db);
    let report = run(&db, &copy.db_path(), IngestSource::Reprocess(&docs)).await;

    assert_eq!(report.ingest_failures.len(), 2, "{report:#?}");
    for failure in &report.ingest_failures {
        assert!(
            failure.contains("source file no longer exists"),
            "{failure}"
        );
    }
    assert_kept(&before, &contents(&db));
}

/// A text file has no layout: a reprocess keeps its chunks as they were and gives it sentences, but
/// no paragraph rows.
#[tokio::test]
#[serial(store_upgrade_embed)]
async fn store_upgrade_reprocess_of_a_text_file_keeps_its_chunks() {
    archon_docs::embed::set_provider(Box::new(HistogramProvider));
    let copy = Copy::new();
    let db = ensure_schema(&copy.db_path());
    let before = contents(&db);
    let notes = document(&db, "meeting-notes.txt");
    let old_chunks = chunks(&db, &notes.document_id);

    let docs = [notes.clone()];
    let report = run(&db, &copy.db_path(), IngestSource::Reprocess(&docs)).await;

    assert_eq!(report.ingest_failures, Vec::<String>::new());
    assert_eq!(report.stage_failures(), Vec::<String>::new());
    assert_eq!(chunks(&db, &notes.document_id), old_chunks);
    let after = contents(&db);
    assert!(!after["doc_chunk_sentences"].1.is_empty(), "sentences");
    let rows = paragraphs::list_document(&db, &notes.document_id).unwrap();
    assert_eq!(rows, Vec::new());
    assert_other_rows_kept(&before, &after, &notes.document_id);
}

/// A reprocess gives an old PDF its paragraph and element rows with boxes. The document keeps its id
/// and its knowledge base, and no row of another document changes. A second one changes nothing.
#[tokio::test]
#[serial(store_upgrade_embed)]
async fn store_upgrade_reprocess_gives_an_old_pdf_paragraphs_and_tables() {
    reprocess_the_old_pdf(&EffectivePolicy::default()).await;
}

#[tokio::test]
#[serial(store_upgrade_embed)]
async fn store_upgrade_reprocess_gives_an_old_pdf_paragraphs_and_tables_on_the_hybrid_engine() {
    let mut policy = EffectivePolicy::default();
    policy.docs.pdf.pdf_native_engine = PdfNativeEngine::Hybrid;
    reprocess_the_old_pdf(&policy).await;
}

async fn reprocess_the_old_pdf(policy: &EffectivePolicy) {
    if !native_pdf_route("store_upgrade_reprocess", policy) {
        return;
    }
    archon_docs::embed::set_provider(Box::new(HistogramProvider));
    let copy = Copy::new();
    let path = copy.db_path();
    let db = ensure_schema(&path);
    let before = contents(&db);
    let survey = document(&db, "garden-survey.pdf");
    let id = survey.document_id.as_str();

    let docs = [survey.clone()];
    let report = run_with(&db, &path, IngestSource::Reprocess(&docs), policy).await;

    assert_eq!(report.ingest_failures, Vec::<String>::new());
    assert_eq!(report.stage_failures(), Vec::<String>::new());
    let built = report.stage_for(Stage::Paragraphs, id).unwrap();
    assert!(matches!(built.status, StageStatus::Done(_)), "{built}");

    // The new rows, read from the store. Each one cuts its text out of a stored chunk.
    let new_chunks = chunks(&db, id);
    let rows = paragraphs::list_document(&db, id).unwrap();
    let text: BTreeMap<&str, &str> = new_chunks
        .iter()
        .map(|(chunk_id, content, _)| (chunk_id.as_str(), content.as_str()))
        .collect();
    for row in &rows {
        let slice = &text[row.chunk_id.as_str()][row.byte_start..row.byte_end];
        let sha256 = archon_docs::hash::sha256_hex(slice.as_bytes());
        assert_eq!(sha256, row.text_sha256, "{row:?}");
        assert!(
            !row.bbox_json.contains("[0,0,0,0]"),
            "a box on the page: {row:?}"
        );
    }
    let moss = rows.iter().find(|r| {
        r.role == "body"
            && text[r.chunk_id.as_str()][r.byte_start..r.byte_end].contains("Moss kept more")
    });
    let moss = moss.expect("the results paragraph has a row");
    assert_eq!(
        (moss.page, moss.section_path.as_str()),
        (2, "3 Results"),
        "{moss:?}"
    );
    let tables = elements::list_document(&db, id).unwrap();
    assert_eq!(tables.len(), 1, "{tables:#?}");
    assert!(
        tables[0].caption_text.starts_with("Table 1. Soil depth"),
        "{tables:#?}"
    );

    // What the user had around the document.
    let after = contents(&db);
    let now = document(&db, "garden-survey.pdf");
    assert_eq!(now.document_id, survey.document_id);
    assert_eq!(now.status, DocumentStatus::Ingested);
    for (name, relation) in &before {
        if name.starts_with("kb_") || name == "doc_kb_memberships" {
            assert_eq!(&after[name], relation, "{name}");
        }
    }
    assert_other_rows_kept(&before, &after, id);

    let again = run_with(&db, &path, IngestSource::Reprocess(&docs), policy).await;
    assert_eq!(again.stage_failures(), Vec::<String>::new());
    assert_eq!(chunks(&db, id), new_chunks);
    assert_eq!(paragraphs::list_document(&db, id).unwrap(), rows);
    assert_eq!(elements::list_document(&db, id).unwrap(), tables);

    if let Some(folder) = std::env::var_os("STORE_UPGRADE_KEEP") {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(&path, Path::new(&folder).join("archon-data.db")).unwrap();
    }
}
