//! A native sidecar tree with a block of a kind this binary
//! does not know fails the document, on ingest and on reprocess, with the kind and the block named
//! (the sidecar is newer than the binary). Before, the walk passed over the block with its words
//! and the document was Ingested without them; a tree whose only block was of such a kind gave no
//! block at all and the document went to flat text. Its own file: `ingest_pdf_native_tests.rs` is
//! near the 500-line limit.

use super::*;

/// A stand-in sidecar that prints one page (`/page/0/`) holding `blocks` (kind, text), whatever
/// PDF it is given.
fn sidecar_printing(dir: &Path, blocks: &[(&str, &str)]) -> String {
    let children = blocks
        .iter()
        .enumerate()
        .map(|(i, (k, t))| {
            format!(
                r#"{{"block_type": "{k}", "id": "/page/0/{k}/{i}", "html": "<p>{t}</p>",
                "bbox": [72, {}, 540, {}], "children": []}}"#,
                72 + 40 * i,
                100 + 40 * i
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let tree = format!(
        r#"{{"block_type": "Document", "children": [{{"block_type": "Page", "id": "/page/0/Page/0",
        "bbox": [0, 0, 612, 792], "children": [{children}]}}]}}"#
    );
    let script = dir.join("kind_sidecar.py");
    fs::write(&script, format!("print({tree:?})\n")).unwrap();
    script.to_string_lossy().into_owned()
}

fn pdf_in(dir: &Path, name: &str) -> std::path::PathBuf {
    let pdf = dir.join(name);
    let lines: &[&str] = &[
        "Participants walked three times a week.",
        "Body text follows.",
    ];
    fs::write(&pdf, minimal_born_digital_pdf(&[lines])).unwrap();
    pdf
}

fn assert_failed_naming_the_kind(db: &DbInstance, document_id: &str, said: &str, block: &str) {
    assert!(
        said.contains("a block of kind \"MadeUpKind\" that this archon does not know"),
        "{said}"
    );
    assert!(
        said.contains(&format!("(block {block}, page 1: ")),
        "names the block: {said}"
    );
    let doc = store::get_doc_source(db, document_id).unwrap();
    assert_eq!(doc.map(|d| d.status), Some(DocumentStatus::Failed));
    let chunks = store::list_chunks_for_doc(db, document_id).unwrap();
    assert!(chunks.is_empty(), "{} chunk(s) stored", chunks.len());
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_unknown_block_kind_fails_the_document_naming_the_kind_and_the_block() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = pdf_in(dir.path(), "unknown-kind.pdf");
    let blocks = [
        ("Text", "Body text follows."),
        ("MadeUpKind", "Participants walked three times a week."),
    ];
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(sidecar_printing(dir.path(), &blocks));
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();

    // before: Ingested on the native route with the Text block only, the other's words gone
    assert!(result.pipeline_failed, "{:?}", result.warnings);
    let said = result.warnings.join("\n");
    assert!(!said.contains("falling back"), "{said}");
    assert_failed_naming_the_kind(&db, &result.document_id, &said, "/page/0/MadeUpKind/1");
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_a_document_whose_only_block_is_of_an_unknown_kind_fails_instead_of_going_flat() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = pdf_in(dir.path(), "only-unknown.pdf");
    let blocks = [("MadeUpKind", "Participants walked three times a week.")];
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(sidecar_printing(dir.path(), &blocks));
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();

    // before: "returned no blocks; falling back", Ingested on flat text (pdf_coord "none")
    assert!(result.pipeline_failed, "{:?}", result.warnings);
    assert_eq!(result.pdf_coord, None, "no route was taken");
    let said = result.warnings.join("\n");
    assert_failed_naming_the_kind(&db, &result.document_id, &said, "/page/0/MadeUpKind/0");
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_reprocess_with_an_unknown_block_kind_fails_the_document() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    // A kind that only this document's tree has, so the check before the reprocess passed: the
    // document is Failed with the kind named, and the error is the run's, which stops on it.
    let dir = tempfile::tempdir().unwrap();
    let pdf = pdf_in(dir.path(), "reprocess-unknown.pdf");
    let known = dir.path().join("known");
    fs::create_dir(&known).unwrap();
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Tsv;
    let of_any_pdf = sidecar_printing(
        &known,
        &[("Text", "Participants walked three times a week.")],
    );
    policy.docs.pdf.pdf_native_script = Some(of_any_pdf.clone());
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();
    assert!(!result.pipeline_failed, "{:?}", result.warnings);
    assert_eq!(result.pdf_coord, Some("pdf-native"));

    let blocks = [("Text", "Body text."), ("MadeUpKind", "Lost words.")];
    let of_this_pdf = sidecar_printing(dir.path(), &blocks);
    let either = dir.path().join("either.py");
    let body = format!(
        "import os, runpy, sys\nthis = os.path.basename(sys.argv[1]) == 'reprocess-unknown.pdf'\n\
         runpy.run_path({of_this_pdf:?} if this else {of_any_pdf:?})\n"
    );
    fs::write(&either, body).unwrap();
    policy.docs.pdf.pdf_native_script = Some(either.to_string_lossy().into_owned());
    let err = crate::reprocess::reprocess_document_with_policy(&db, &result.document_id, &policy)
        .await
        .expect_err("stops the reprocess");
    assert!(err.stops_a_reprocess() && !err.stops_the_run(), "{err}");
    let said = err.to_string();
    assert!(said.contains("a block of kind \"MadeUpKind\""), "{said}");
    assert!(
        said.contains("(block /page/0/MadeUpKind/1, page 1: \"Lost words.\")"),
        "{said}"
    );
    let doc = store::get_doc_source(&db, &result.document_id).unwrap();
    assert_eq!(doc.map(|d| d.status), Some(DocumentStatus::Failed));
}
