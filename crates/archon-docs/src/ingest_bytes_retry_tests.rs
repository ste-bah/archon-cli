//! A fetched source goes by the rules of a file: one that ended Failed is processed again under its
//! own id, one that is Ingested stays a duplicate, and it is admitted by the same gate, after its
//! sentences are stored.

use super::*;

const SOURCE: &str = "https://example.test/page.txt";

async fn ingest(db: &DbInstance, bytes: &[u8]) -> IngestFileResult {
    let policy = archon_policy::EffectivePolicy::default();
    ingest_bytes_source_with_policy(db, SOURCE, "text/plain", bytes, &policy)
        .await
        .unwrap()
}

fn status(db: &DbInstance, document_id: &str) -> DocumentStatus {
    let doc = store::get_doc_source(db, document_id).unwrap();
    doc.expect("the registration").status
}

fn sentences(db: &DbInstance) -> usize {
    let all = "?[chunk_id, sentence_idx] := *doc_chunk_sentences{chunk_id, sentence_idx}";
    let rows = db.run_script(all, Default::default(), cozo::ScriptMutability::Immutable);
    rows.unwrap().rows.len()
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_byte_source_that_ended_failed_is_processed_again_in_place() {
    let db = super::tests::test_db();
    let bytes = b"Archon reads a page. It keeps its source.";
    let first = ingest(&db, bytes).await;
    let chunks = store::list_chunks_for_doc(&db, &first.document_id).unwrap();
    store::update_doc_status(&db, &first.document_id, &DocumentStatus::Failed).unwrap();

    let again = ingest(&db, bytes).await;
    assert_eq!(again.document_id, first.document_id);
    assert!(again.was_new, "processed, not passed over: {again:?}");
    let note = format!(
        "document {} was Failed; processed again in place",
        first.document_id
    );
    assert!(again.warnings.contains(&note), "{:?}", again.warnings);
    assert_eq!(status(&db, &first.document_id), DocumentStatus::Ingested);
    assert_eq!(store::list_doc_sources(&db).unwrap().len(), 1);
    let now = store::list_chunks_for_doc(&db, &first.document_id).unwrap();
    assert_eq!(now.len(), chunks.len(), "no chunk of the first run is left");

    let third = ingest(&db, bytes).await;
    assert_eq!(third.document_id, first.document_id);
    assert!(!third.was_new, "an Ingested source stays a duplicate");
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_byte_source_is_stored_with_its_sentences() {
    let db = super::tests::test_db();
    let result = ingest(&db, b"Archon reads a page. It keeps its source.").await;
    assert_eq!(
        status(&db, &result.document_id),
        DocumentStatus::Ingested,
        "{result:?}"
    );
    assert_eq!(sentences(&db), 2);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_byte_source_with_damaged_text_is_not_admitted() {
    let db = super::tests::test_db();
    // "significant" without its ligature: the sign of a broken text extraction.
    let result = ingest(&db, b"The difference is signifcant.").await;
    assert_eq!(status(&db, &result.document_id), DocumentStatus::Failed);
    assert!(result.pipeline_failed);
    let said = result.warnings.join("\n");
    assert!(said.contains("ADMISSIBILITY: ligature dropout"), "{said}");
}
