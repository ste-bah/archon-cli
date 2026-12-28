use super::test_support::*;
use super::*;

#[test]
fn test_detect_media_type() {
    assert_eq!(detect_media_type(Path::new("doc.pdf")), "application/pdf");
    assert_eq!(detect_media_type(Path::new("readme.md")), "text/markdown");
    assert_eq!(detect_media_type(Path::new("notes.txt")), "text/plain");
    assert_eq!(detect_media_type(Path::new("page.html")), "text/html");
    assert_eq!(
        detect_media_type(Path::new("data.json")),
        "application/json"
    );
    assert_eq!(detect_media_type(Path::new("feed.xml")), "application/xml");
    assert_eq!(detect_media_type(Path::new("cfg.yaml")), "application/yaml");
    assert_eq!(detect_media_type(Path::new("app.toml")), "application/toml");
    assert_eq!(detect_media_type(Path::new("img.png")), "image/png");
    assert_eq!(
        detect_media_type(Path::new("book.xlsx")),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    );
    assert_eq!(
        detect_media_type(Path::new("legacy.xls")),
        "application/vnd.ms-excel"
    );
    assert_eq!(detect_media_type(Path::new("rows.csv")), "text/csv");
    assert_eq!(
        detect_media_type(Path::new("rows.tsv")),
        "text/tab-separated-values"
    );
    assert_eq!(
        detect_media_type(Path::new("unknown.xyz")),
        "application/octet-stream"
    );
}

#[test]
fn test_is_supported() {
    assert!(is_supported_media_type("text/plain"));
    assert!(is_supported_media_type("text/markdown"));
    assert!(is_supported_media_type("text/html"));
    assert!(is_supported_media_type("application/json"));
    assert!(is_supported_media_type("application/xml"));
    assert!(is_supported_media_type("application/yaml"));
    assert!(is_supported_media_type("application/toml"));
    assert!(is_supported_media_type("application/pdf"));
    assert!(is_supported_media_type(
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    ));
    assert!(is_supported_media_type("application/vnd.ms-excel"));
    assert!(is_supported_media_type("text/csv"));
    assert!(is_supported_media_type("text/tab-separated-values"));
    assert!(!is_supported_media_type("application/octet-stream"));
    assert!(!is_supported_media_type(
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    ));
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_ingest_text_file() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("test.txt");
    fs::write(&file_path, "Hello world").unwrap();

    let r = ingest_file(&db, &file_path).await.unwrap();
    assert!(r.was_new);
    assert!(r.document_id.starts_with("doc-"));
    let doc_id = r.document_id;

    // Verify source in Cozo
    let doc = store::get_doc_source(&db, &doc_id).unwrap().unwrap();
    assert_eq!(doc.media_type, "text/plain");
    assert_eq!(doc.status, DocumentStatus::Ingested);
    assert!(!doc.content_hash.is_empty());

    // Verify duplicate detection — returns existing doc_id, not empty
    let dup = ingest_file(&db, &file_path).await.unwrap();
    assert!(!dup.was_new);
    assert_eq!(dup.document_id, doc_id);
}

#[tokio::test]
async fn test_ingest_empty_file() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("empty.txt");
    fs::write(&file_path, "").unwrap();

    let r = ingest_file(&db, &file_path).await.unwrap();
    assert!(r.was_new);

    let sources = store::list_doc_sources(&db).unwrap();
    assert_eq!(sources.len(), 1);
}

#[tokio::test]
async fn test_ingest_unsupported_format() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("data.bin");
    fs::write(&file_path, b"binary content").unwrap();

    let result = ingest_file(&db, &file_path).await;
    assert!(result.is_err());
    match result.unwrap_err() {
        DocsError::UnsupportedMediaType { .. } => {}
        e => panic!("expected UnsupportedMediaType, got {}", e),
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_ingest_directory() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "content a").unwrap();
    fs::write(dir.path().join("b.md"), "# content b").unwrap();
    fs::write(dir.path().join("skip.bin"), "binary").unwrap();

    let result = ingest_directory(&db, dir.path()).await.unwrap();
    assert_eq!(result.sources_registered, 2); // a.txt + b.md
    assert_eq!(result.sources_skipped_duplicate, 0);
    assert_eq!(result.sources_failed, 0);

    let sources = store::list_doc_sources(&db).unwrap();
    assert_eq!(sources.len(), 2);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_ingest_directory_with_duplicate() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("first.txt"), "same content").unwrap();
    fs::write(dir.path().join("second.txt"), "same content").unwrap();

    let result = ingest_directory(&db, dir.path()).await.unwrap();
    assert_eq!(result.sources_registered, 1);
    assert_eq!(result.sources_skipped_duplicate, 1);

    let sources = store::list_doc_sources(&db).unwrap();
    assert_eq!(sources.len(), 1);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_ingest_produces_pages_chunks_and_edges() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("doc.txt");
    fs::write(
        &file_path,
        "First paragraph with enough content to matter.\n\n\
         Second paragraph also has some good content here.\n\n\
         Third paragraph is here too.",
    )
    .unwrap();

    let r = ingest_file(&db, &file_path).await.unwrap();
    assert!(r.was_new);
    let doc_id = r.document_id;

    // Status must be Ingested
    let doc = store::get_doc_source(&db, &doc_id).unwrap().unwrap();
    assert_eq!(doc.status, DocumentStatus::Ingested);

    // Must have pages
    let pages = store::list_pages_for_doc(&db, &doc_id).unwrap();
    assert!(!pages.is_empty(), "expected at least one page");
    assert_eq!(pages[0].page_number, 1);

    // Must have OCR run
    let ocr_runs = store::list_ocr_runs_for_doc(&db, &doc_id).unwrap();
    assert!(!ocr_runs.is_empty(), "expected at least one OCR run");
    assert_eq!(ocr_runs[0].status, OcrStatus::Completed);

    // Chunks may be 1 for short text (<200 chars) but must exist
    let chunks = store::list_chunks_for_doc(&db, &doc_id).unwrap();
    assert!(!chunks.is_empty(), "expected at least one chunk");

    // Must have provenance edges connected to this document
    let edges_from_chunks = store::list_provenance_from(&db, &chunks[0].chunk_id).unwrap();
    assert!(
        !edges_from_chunks.is_empty(),
        "expected chunk→page provenance edges"
    );
    // Verify an edge connects chunk to page
    let has_chunk_to_page = edges_from_chunks
        .iter()
        .any(|e| e.to_artifact_id == pages[0].page_id);
    assert!(has_chunk_to_page, "expected chunk→page edge");

    // Verify an edge connects ocr-result artifact to document
    let artifact_id = format!("ocr-result-{}", ocr_runs[0].ocr_run_id);
    let edges_from_artifact = store::list_provenance_from(&db, &artifact_id).unwrap();
    let has_artifact_to_doc = edges_from_artifact
        .iter()
        .any(|e| e.to_artifact_id == doc_id);
    assert!(has_artifact_to_doc, "expected ocr-artifact→document edge");

    // Verify inspect picks up all edges
    let inspect_output = crate::inspect::inspect_document(&db, &doc_id).unwrap();
    assert!(
        inspect_output.provenance_edges.len() >= 2,
        "inspect must surface ≥2 edges, got {}",
        inspect_output.provenance_edges.len()
    );
}

// ── The PDF tests run on every platform; a host without poppler or Python says so ──

/// What a PDF test needs of the host besides the crate.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PdfNeeds {
    /// poppler's `pdftotext`: the route test reads the PDF's text layer with it.
    Poppler,
    /// That and the sidecar's interpreter, to run a stand-in sidecar script.
    Python,
    /// That and the hybrid engine's packages, to run the real sidecar.
    Sidecar,
}

/// Whether the host has what the calling PDF test `needs`. A host without it skips the test with
/// a line naming the test (libtest's name for its thread) and what is missing, `SKIP <test>: ...`,
/// never by compiling it out for a platform. On a runner that declares what is missing
/// (`ARCHON_TEST_REQUIRE_PDF_TOOLS=1` for poppler and Python, `ARCHON_TEST_REQUIRE_PDF_PACKAGES=1`
/// for the packages) the test fails naming it instead, because a skip there would prove nothing:
/// a runner declares only what it has (`archon_test_support::pdf_test_gate`).
pub(crate) fn host_has_pdf_tools(needs: PdfNeeds) -> bool {
    let test = archon_test_support::pdf_test_gate::this_test();
    archon_test_support::pdf_test_gate::pdf_tools_present(&test, &missing_pdf_tools(needs))
}

/// What of `needs` the host lacks, each named with the program or interpreter tried. pdftotext
/// is looked up as the ingest looks it up (`ARCHON_PDFTOTEXT_BIN`, the PATH, the common
/// folders) and the interpreter as the sidecar's is (`PdfNativeSource::interpreter_for`).
fn missing_pdf_tools(needs: PdfNeeds) -> Vec<archon_test_support::pdf_test_gate::Lack> {
    use archon_test_support::pdf_test_gate::{Lack, PdfTool};
    let mut missing = Vec::new();
    let pdftotext = crate::tool_path::command_path("pdftotext", "ARCHON_PDFTOTEXT_BIN");
    let run = |tool| std::process::Command::new(tool).arg("-v").output();
    if let Err(why) = pdftotext.and_then(run) {
        missing.push(Lack::new(
            PdfTool::Poppler,
            format!("poppler's pdftotext ({why})"),
        ));
    }
    if needs == PdfNeeds::Poppler {
        return missing;
    }
    let pdf = archon_policy::EffectivePolicy::default().docs.pdf;
    let (python, from) = crate::pdf_native_source::PdfNativeSource::interpreter_for(&pdf);
    let imports =
        (needs == PdfNeeds::Sidecar).then_some("import pymupdf, pymupdf.layout, pymupdf4llm");
    let named = format!(
        "the sidecar's interpreter {python} (from {})",
        from.describe()
    );
    missing.extend(archon_test_support::pdf_test_gate::missing_python(
        &python, &named, imports,
    ));
    missing
}

// ── What a re-ingest and a configuration fault do to the run ──

/// A copy of the repository's rotated-90 fixture (a born-digital PDF) in `dir`.
fn copied_fixture_pdf(dir: &Path) -> std::path::PathBuf {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/tests/fixtures/rotated-90.pdf");
    let pdf = dir.join("doc.pdf");
    fs::copy(&fixture, &pdf).unwrap();
    pdf
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_missing_sidecar_script_stops_the_ingest_like_a_missing_environment() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    // The extractor on with no sidecar script found fails every born-digital PDF, as a missing
    // environment does, so the ingest stops with the error rather than returning Ok with a Failed
    // document and a warning (exit 0 in the CLI).
    let dir = tempfile::tempdir().unwrap();
    let pdf = copied_fixture_pdf(dir.path());
    let missing = dir.path().join("no_such_sidecar.py");
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(missing.to_string_lossy().into_owned());
    let db = test_db();

    let err = ingest_file_with_policy(&db, &pdf, &policy)
        .await
        .expect_err("a sidecar script that is not found stops the ingest");
    assert!(err.is_missing_environment(), "{err}");
    let said = err.to_string();
    assert!(said.contains("sidecar script was not found"), "{said}");
    assert!(!said.contains("OCR pipeline failed"), "{said}");
    let docs = store::list_doc_sources(&db).unwrap();
    assert_eq!(docs.len(), 1, "the document it stopped on stays registered");
    assert_eq!(docs[0].status, DocumentStatus::Failed);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_missing_sidecar_script_stops_a_directory_ingest_at_the_first_pdf() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    // The directory walk stops on it too, naming the fault once: the second PDF is never tried.
    let dir = tempfile::tempdir().unwrap();
    let first = copied_fixture_pdf(dir.path());
    let mut second_bytes = fs::read(&first).unwrap();
    second_bytes.extend_from_slice(b"\n% another document\n");
    fs::write(dir.path().join("doc2.pdf"), second_bytes).unwrap();
    let missing = tempfile::tempdir()
        .unwrap()
        .path()
        .join("no_such_sidecar.py");
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(missing.to_string_lossy().into_owned());
    let db = test_db();

    let err = ingest_directory_with_policy(&db, dir.path(), &policy)
        .await
        .expect_err("the directory ingest stops on the missing script");
    assert!(
        format!("{err:#}").contains("sidecar script was not found"),
        "{err:#}"
    );
    assert_eq!(store::list_doc_sources(&db).unwrap().len(), 1);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_reingest_of_a_failed_document_reprocesses_it_in_place() {
    // A document left Failed (by a missing environment, a configuration fault, a gate) is
    // processed again by a re-ingest of the same content, in place. Skipped as a duplicate for
    // ever, it would wait for `docs reprocess <id>` to be run.
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("doc.txt");
    fs::write(
        &file,
        "A paragraph about failed documents.\n\nAnother one here.",
    )
    .unwrap();
    let first = ingest_file(&db, &file).await.unwrap();
    let chunks_before = store::list_chunks_for_doc(&db, &first.document_id)
        .unwrap()
        .len();
    store::update_doc_status(&db, &first.document_id, &DocumentStatus::Failed).unwrap();

    let again = ingest_file(&db, &file).await.unwrap();

    assert_eq!(
        again.document_id, first.document_id,
        "the same registration"
    );
    assert!(again.was_new, "processed, not a duplicate: {again:?}");
    assert!(!again.pipeline_failed, "{:?}", again.warnings);
    let said = again.warnings.join("\n");
    assert!(said.contains("was Failed"), "says why it ran again: {said}");
    let doc = store::get_doc_source(&db, &first.document_id)
        .unwrap()
        .unwrap();
    assert_eq!(doc.status, DocumentStatus::Ingested);
    let chunks_after = store::list_chunks_for_doc(&db, &first.document_id)
        .unwrap()
        .len();
    assert_eq!(
        chunks_after, chunks_before,
        "the earlier evidence was cleared, not doubled"
    );
    assert_eq!(store::list_doc_sources(&db).unwrap().len(), 1);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_reingest_of_an_ingested_document_stays_a_duplicate() {
    // The other side: a Ready (Ingested) duplicate is still skipped, untouched.
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("doc.txt");
    fs::write(&file, "A paragraph about duplicate documents.").unwrap();
    let first = ingest_file(&db, &file).await.unwrap();

    let again = ingest_file(&db, &file).await.unwrap();

    assert_eq!(again.document_id, first.document_id);
    assert!(!again.was_new && !again.pipeline_failed, "{again:?}");
    let doc = store::get_doc_source(&db, &first.document_id)
        .unwrap()
        .unwrap();
    assert_eq!(doc.status, DocumentStatus::Ingested);
}
