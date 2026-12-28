//! What the native sidecar's exit code does to a document.
//!
//! Exit 4 means a required dependency is missing (poppler, PyMuPDF, pymupdf-layout,
//! pymupdf4llm). It hits every document of the run, so it is fatal like a missing script: the
//! document is Failed, the error names the install step, no fallback route runs and the run
//! stops. Exit 3 means one document's extraction failed: it falls back to flat text with
//! `pdf_bbox_fallback` set, and the admissibility gate reads that flag as it reads a Marker
//! fallback's. The sidecars here are stand-ins run as `sh <script> <pdf> --engine <engine>`.

use std::path::PathBuf;

use super::*;

const MISSING: &str =
    "pdf-native: missing dependency: pymupdf.layout (No module named pymupdf.layout)";
const FAILED: &str = "pdf-native: extraction failed (hybrid): no text on page 1";

/// A policy that asks for the hybrid engine, whose messages these stand-ins write, and whose native
/// sidecar is a stand-in that writes `stderr` and exits `code`. The script sits in `scripts`, outside the folder a directory test ingests.
#[cfg(unix)]
fn stand_in(scripts: &Path, code: i32, stderr: &str) -> archon_policy::EffectivePolicy {
    let script = scripts.join(format!("sidecar_exit_{code}.sh"));
    fs::write(&script, format!("echo '{stderr}' >&2\nexit {code}\n")).unwrap();
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Hybrid;
    policy.docs.pdf.pdf_native_script = Some(script.to_string_lossy().into_owned());
    policy.docs.pdf.pdf_native_python = Some(crate::test_exec::sh_interpreter(scripts));
    policy
}

/// The same for a reprocess, which first runs the sidecar on a test PDF of its own: a Python
/// stand-in that exits `code` for the document `pdf` and prints a one-block tree for any other PDF.
fn stand_in_for(scripts: &Path, pdf: &Path, code: i32, stderr: &str) -> String {
    let script = scripts.join(format!("sidecar_exit_{code}.py"));
    let name = pdf.file_name().unwrap().to_string_lossy();
    let tree = r#"{"block_type": "Document", "children": [{"block_type": "Text",
        "id": "/page/0/Text/0", "html": "<p>Any.</p>", "bbox": [1, 2, 3, 4], "children": []}]}"#;
    let body = format!(
        "import os, sys\nif os.path.basename(sys.argv[1]) == {name:?}:\n    \
         print({stderr:?}, file=sys.stderr)\n    sys.exit({code})\nprint({tree:?})\n"
    );
    fs::write(&script, body).unwrap();
    script.to_string_lossy().into_owned()
}

fn born_digital(dir: &Path, name: &str) -> PathBuf {
    let pdf = dir.join(name);
    let line = format!("Sidecar exit test paragraph in {name} about plain things.");
    fs::write(&pdf, minimal_born_digital_pdf(&[&[line.as_str()]])).unwrap();
    pdf
}

fn doc_for(db: &DbInstance, pdf: &Path) -> SourceDocument {
    let hash = crate::hash::sha256_hex(&fs::read(pdf).unwrap());
    store::get_doc_by_hash(db, &hash)
        .unwrap()
        .expect("the PDF is registered")
}

fn assert_names_the_install_step(err: &DocsError) {
    let msg = err.to_string();
    assert!(matches!(err, DocsError::Validation { .. }), "{msg}");
    assert!(
        msg.contains("pymupdf.layout"),
        "names the dependency: {msg}"
    );
    assert!(
        msg.contains("pip install pymupdf pymupdf-layout pymupdf4llm"),
        "names the install step: {msg}"
    );
}

/// `ARCHON_ADMISSIBILITY` set for one test and put back as it was on drop; the test is serial
/// with every other docs test.
struct AdmissibilityMode(Option<std::ffi::OsString>);
impl AdmissibilityMode {
    fn set(value: &str) -> Self {
        let before = std::env::var_os("ARCHON_ADMISSIBILITY");
        unsafe { std::env::set_var("ARCHON_ADMISSIBILITY", value) };
        AdmissibilityMode(before)
    }
}
impl Drop for AdmissibilityMode {
    fn drop(&mut self) {
        match self.0.take() {
            Some(before) => unsafe { std::env::set_var("ARCHON_ADMISSIBILITY", before) },
            None => unsafe { std::env::remove_var("ARCHON_ADMISSIBILITY") },
        }
    }
}

// unix-only: the stand-in sidecar is a `sh` script, which Windows cannot run. The PDF's text
// layer is read by poppler's pdftotext: without it the test skips, or fails where
// `ARCHON_TEST_REQUIRE_PDF_TOOLS` declares the tools.
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_sidecar_exit_4_fails_the_document_naming_the_install_step() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = born_digital(dir.path(), "exit4.pdf");
    let policy = stand_in(dir.path(), 4, MISSING);
    let db = test_db();

    // Treating every non-zero exit alike, as a warning and the flat-text fallback, would land
    // the document Ingested, bbox-less, and the next document would meet the same missing package.
    let err = ingest_file_with_policy(&db, &pdf, &policy)
        .await
        .expect_err("a missing dependency stops the ingest");
    assert_names_the_install_step(&err);
    let doc = doc_for(&db, &pdf);
    assert_eq!(doc.status, DocumentStatus::Failed);
    let chunks = store::list_chunks_for_doc(&db, &doc.document_id).unwrap();
    assert!(
        chunks.is_empty(),
        "no fallback route ran: {} chunk(s)",
        chunks.len()
    );
}

// unix-only: the stand-in sidecar is a `sh` script, which Windows cannot run. The PDF's text
// layer is read by poppler's pdftotext: without it the test skips, or fails where
// `ARCHON_TEST_REQUIRE_PDF_TOOLS` declares the tools.
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_sidecar_exit_4_stops_a_directory_run() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    let scripts = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    born_digital(folder.path(), "a.pdf");
    born_digital(folder.path(), "b.pdf");
    let policy = stand_in(scripts.path(), 4, MISSING);
    let db = test_db();

    let err = crate::ingest_directory::ingest_directory_with_policy(&db, folder.path(), &policy)
        .await
        .expect_err("the run stops at the first missing dependency");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("pip install pymupdf pymupdf-layout pymupdf4llm"),
        "names the install step: {msg}"
    );
    let docs = store::list_doc_sources(&db).unwrap();
    assert_eq!(docs.len(), 1, "one document reached, then the run stopped");
    assert_eq!(docs[0].status, DocumentStatus::Failed);
}

/// A missing dependency that only the document's own sidecar run shows, after the check passed.
/// The error is the engine's own: its dependency and its install step.
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_sidecar_exit_4_on_reprocess_fails_the_document_and_stops() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    let no_poppler = "pdf-native: missing dependency: pdftotext (not on PATH)";
    let err = reprocess_on_exit_4(archon_policy::PdfNativeEngine::Tsv, no_poppler).await;
    let msg = err.to_string();
    assert!(matches!(err, DocsError::Validation { .. }), "{msg}");
    for named in [
        "for the tsv engine",
        "pdftotext (not on PATH)",
        "`scripts/install-system-deps.sh` (",
    ] {
        assert!(msg.contains(named), "names {named}: {msg}");
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_sidecar_exit_4_on_a_hybrid_reprocess_fails_the_document_and_stops() {
    if !host_has_pdf_tools(PdfNeeds::Sidecar) {
        return;
    }
    let err = reprocess_on_exit_4(archon_policy::PdfNativeEngine::Hybrid, MISSING).await;
    assert_names_the_install_step(&err);
}

/// The error of a reprocess on `engine` whose sidecar exits 4 saying `missing`, with the document
/// seen Failed and without a chunk.
async fn reprocess_on_exit_4(engine: archon_policy::PdfNativeEngine, missing: &str) -> DocsError {
    let dir = tempfile::tempdir().unwrap();
    let pdf = born_digital(dir.path(), "reprocess-exit4.pdf");
    let mut off = archon_policy::EffectivePolicy::default();
    off.docs.pdf.use_pdf_native_extractor = false;
    let db = test_db();
    let first = ingest_file_with_policy(&db, &pdf, &off).await.unwrap();
    assert!(!first.pipeline_failed, "{:?}", first.warnings);

    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(stand_in_for(dir.path(), &pdf, 4, missing));
    policy.docs.pdf.pdf_native_engine = engine;
    let err = crate::reprocess::reprocess_document_with_policy(&db, &first.document_id, &policy)
        .await
        .expect_err("a missing dependency stops the reprocess");
    let doc = store::get_doc_source(&db, &first.document_id)
        .unwrap()
        .unwrap();
    assert_eq!(doc.status, DocumentStatus::Failed);
    let chunks = store::list_chunks_for_doc(&db, &first.document_id).unwrap();
    assert!(
        chunks.is_empty(),
        "no fallback route ran: {} chunk(s)",
        chunks.len()
    );
    err
}

// unix-only: the stand-in sidecar is a `sh` script, which Windows cannot run. The PDF's text
// layer is read by poppler's pdftotext: without it the test skips, or fails where
// `ARCHON_TEST_REQUIRE_PDF_TOOLS` declares the tools.
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_sidecar_exit_3_falls_back_flagged_and_the_gate_reads_the_flag() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = born_digital(dir.path(), "exit3.pdf");
    let policy = stand_in(dir.path(), 3, FAILED);
    let fallback_warnings = |warnings: &[String]| {
        warnings
            .iter()
            .filter(|w| w.contains("pdf-native extractor failed") && w.contains("falling back"))
            .count()
    };

    // The pipeline itself: flat text, no coordinates, the fallback flag set, one warning.
    let db = test_db();
    let bytes = fs::read(&pdf).unwrap();
    let path = pdf.to_string_lossy();
    let registered = SourceDocument {
        document_id: "doc-exit3".into(),
        source_path: path.to_string(),
        media_type: "application/pdf".into(),
        content_hash: crate::hash::sha256_hex(&bytes),
        discovered_at: chrono::Utc::now().to_rfc3339(),
        status: DocumentStatus::Ingesting,
    };
    store::insert_doc_source(&db, &registered).unwrap();
    let outcome =
        run_ingest_pipeline_with_bytes(&db, "doc-exit3", &path, "application/pdf", &bytes, &policy)
            .await
            .unwrap();
    assert_eq!(outcome.pdf_coord, Some(crate::block_chunking::COORD_NONE));
    assert!(outcome.pdf_bbox_fallback, "{:?}", outcome.warnings);
    assert_eq!(
        fallback_warnings(&outcome.warnings),
        1,
        "{:?}",
        outcome.warnings
    );

    // The enforcing gate (the default) reads the flag: a bbox-less PDF is not admitted. Had the
    // native fallback not been flagged, this document would have landed Ingested with no word.
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();
    assert!(result.pipeline_failed, "{:?}", result.warnings);
    assert_eq!(
        fallback_warnings(&result.warnings),
        1,
        "{:?}",
        result.warnings
    );
    let gate = "ADMISSIBILITY: bbox-less fallback extraction";
    assert!(
        result.warnings.iter().any(|w| w.contains(gate)),
        "{:?}",
        result.warnings
    );
    assert_eq!(doc_for(&db, &pdf).status, DocumentStatus::Failed);

    // With the gate downgraded to warnings the document lands Ingested, bbox-less, and the
    // gate's reading of the flag is the one downgraded warning.
    let _warn = AdmissibilityMode::set("warn");
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();
    assert!(!result.pipeline_failed, "{:?}", result.warnings);
    assert_eq!(result.pdf_coord, Some(crate::block_chunking::COORD_NONE));
    assert_eq!(
        fallback_warnings(&result.warnings),
        1,
        "{:?}",
        result.warnings
    );
    let downgraded = "ADMISSIBILITY (downgraded): bbox-less fallback extraction";
    let gate_said = result
        .warnings
        .iter()
        .filter(|w| w.contains(downgraded))
        .count();
    assert_eq!(gate_said, 1, "{:?}", result.warnings);
    let doc = doc_for(&db, &pdf);
    assert_eq!(doc.status, DocumentStatus::Ingested);
    let chunks = store::list_chunks_for_doc(&db, &doc.document_id).unwrap();
    assert!(!chunks.is_empty(), "the flat-text route stored the text");
    for chunk in &chunks {
        let spatial = store::get_chunk_spatial(&db, &chunk.chunk_id).unwrap();
        assert!(spatial.is_none(), "bbox-less: {spatial:?}");
    }
}

/// The repository's sidecar, named so the test does not depend on where its binary was built.
pub(super) fn repository_sidecar() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/archon_pdf_native_sidecar.py")
        .to_string_lossy()
        .into_owned()
}

/// A document ingested natively, then reprocessed by a run that records no sizes and no
/// placements (the `tsv` engine, or the flat text a sidecar's exit 3 ends on), keeps neither the
/// earlier run's sizes, which would attach to another block with the same chunk and index, nor
/// its placements, which `build-elements` would read.
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_reprocess_on_tsv_or_flat_text_leaves_no_size_and_no_placements_row() {
    if !host_has_pdf_tools(PdfNeeds::Sidecar) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = born_digital(dir.path(), "sized.pdf");
    let mut native = archon_policy::EffectivePolicy::default();
    native.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Hybrid;
    native.docs.pdf.pdf_native_script = Some(repository_sidecar());
    let mut tsv = native.clone();
    tsv.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Tsv;
    let mut flat = native.clone();
    flat.docs.pdf.pdf_native_script = Some(stand_in_for(dir.path(), &pdf, 3, FAILED));
    let db = test_db();
    let did = ingest_file_with_policy(&db, &pdf, &native)
        .await
        .unwrap()
        .document_id;
    let recorded = || {
        let sizes = store::list_block_sizes_for_doc(&db, &did).unwrap().len();
        let placed = crate::pdf_native_source::figure_placements_for_doc(&db, &did).unwrap();
        (sizes > 0, placed.is_some())
    };
    for (policy, coord) in [(&tsv, "pdf-native"), (&flat, "none")] {
        crate::reprocess::reprocess_document_with_policy(&db, &did, &native)
            .await
            .unwrap();
        assert_eq!(recorded(), (true, true), "the native run records both");
        let run = crate::reprocess::reprocess_document_with_policy(&db, &did, policy)
            .await
            .unwrap();
        assert_eq!(run.ingest.pdf_coord, Some(coord), "{:?}", run.ingest);
        assert_eq!(recorded(), (false, false), "left after {coord}");
    }
}
