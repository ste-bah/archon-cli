use cozo::DbInstance;

use super::*;
use crate::ingest::ingest_file_with_policy;

fn test_db() -> DbInstance {
    let db = DbInstance::new("mem", "", "").unwrap();
    ensure_doc_schema(&db).unwrap();
    db
}

// Serial with the docs_global_state group: ingest touches the process-global OCR/VLM/embedding
// provider registries (and cozo's shared in-memory engine), so running concurrently with the
// serial PDF tests let a mock provider's output leak into this doc's chunks — a flaky content
// assertion. Serializing removes the race.
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn reprocess_preserves_source_and_kb_membership() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("elliott-notes.md");
    fs::write(&path, "Wave one starts the impulse.\nWave two retraces.\n").unwrap();
    let policy = archon_policy::EffectivePolicy::default();

    let original = ingest_file_with_policy(&db, &path, &policy).await.unwrap();
    store::assign_document_to_kb(&db, "trading-elliott-wave", &original.document_id).unwrap();
    let old_chunks = store::list_chunks_for_doc(&db, &original.document_id).unwrap();
    assert!(!old_chunks.is_empty());

    let result = reprocess_document_with_policy(&db, &original.document_id, &policy)
        .await
        .unwrap();

    assert_eq!(result.ingest.document_id, original.document_id);
    assert!(!result.ingest.was_new);
    assert_eq!(result.cleared.chunks, old_chunks.len());
    let doc = store::get_doc_source(&db, &original.document_id)
        .unwrap()
        .unwrap();
    assert_eq!(doc.status, DocumentStatus::Ingested);
    let kb_docs = store::list_kb_document_ids(&db, "trading-elliott-wave").unwrap();
    assert_eq!(kb_docs, vec![original.document_id.clone()]);
    let new_chunks = store::list_chunks_for_doc(&db, &original.document_id).unwrap();
    assert!(!new_chunks.is_empty());
    assert_eq!(old_chunks[0].content, new_chunks[0].content);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn reprocess_rejects_changed_source_content() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.md");
    fs::write(&path, "original").unwrap();
    let policy = archon_policy::EffectivePolicy::default();
    let original = ingest_file_with_policy(&db, &path, &policy).await.unwrap();

    fs::write(&path, "changed").unwrap();
    let err = reprocess_document_with_policy(&db, &original.document_id, &policy)
        .await
        .unwrap_err();

    assert!(err.to_string().contains("source file content changed"));
    let chunks = store::list_chunks_for_doc(&db, &original.document_id).unwrap();
    assert_eq!(chunks.len(), 1);
}

/// Goharinejad regression (Tier-1a gate, 2026-08-05): a reprocess that yields a
/// degenerate document (zero chunks) must land Failed via the same admissibility
/// gate as fresh ingest — the old code flipped status to Ingested on pipeline
/// success alone, minting "Ingested" docs with no content.
// unix-only: the mock poppler tools are bash scripts written through `sh`
// (`test_exec::write_executable`), which Windows cannot run.
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn reprocess_zero_chunk_document_lands_failed_not_ingested() {
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("hollow.pdf");
    fs::write(&pdf, b"%PDF hollow fixture").unwrap();
    // Mock the poppler toolchain: no text layer, no images, no renderable pages.
    for (name, body) in [
        ("pdftotext", "#!/usr/bin/env bash\nexit 0\n"),
        ("pdfimages", "#!/usr/bin/env bash\nexit 0\n"),
        ("pdftoppm", "#!/usr/bin/env bash\nexit 0\n"),
    ] {
        crate::test_exec::write_executable(&dir.path().join(name), body);
    }
    unsafe {
        std::env::set_var("ARCHON_PDFTOTEXT_BIN", dir.path().join("pdftotext"));
        std::env::set_var("ARCHON_PDFIMAGES_BIN", dir.path().join("pdfimages"));
        std::env::set_var("ARCHON_PDFTOPPM_BIN", dir.path().join("pdftoppm"));
    }
    struct EnvGuard;
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            unsafe {
                std::env::remove_var("ARCHON_PDFTOTEXT_BIN");
                std::env::remove_var("ARCHON_PDFIMAGES_BIN");
                std::env::remove_var("ARCHON_PDFTOPPM_BIN");
            }
        }
    }
    let _guard = EnvGuard;
    let policy = archon_policy::EffectivePolicy::default();

    // Fresh ingest of the hollow PDF already lands Failed (existing gate).
    let original = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();
    let doc = store::get_doc_source(&db, &original.document_id)
        .unwrap()
        .unwrap();
    assert_eq!(doc.status, DocumentStatus::Failed, "fresh ingest gate");

    // Reprocess must apply the SAME gate — Failed, never warn-and-Ingested.
    let result = reprocess_document_with_policy(&db, &original.document_id, &policy)
        .await
        .unwrap();
    assert!(result.ingest.pipeline_failed, "gate marks pipeline failed");
    assert!(
        result
            .ingest
            .warnings
            .iter()
            .any(|w| w.contains("ADMISSIBILITY")),
        "admissibility failure surfaced: {:?}",
        result.ingest.warnings
    );
    let doc = store::get_doc_source(&db, &original.document_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        doc.status,
        DocumentStatus::Failed,
        "zero-chunk reprocess must land Failed (Goharinejad class)"
    );
}

/// Rows of a native ingest for `document_id`, as `persist_native_extras` keys them: two block
/// sizes and the one placements row.
fn put_native_rows(db: &DbInstance, document_id: &str) {
    crate::pdf_native_source::ensure_figure_placements(db).unwrap();
    for script in [
        format!(
            "?[chunk_id, block_idx, font_size, lines, source] <- \
             [['chunk-{document_id}-0', 0, 18.0, 1, 't'], ['chunk-{document_id}-7', 3, 10.0, 2, 't']] \
             :put doc_chunk_block_sizes {{chunk_id, block_idx => font_size, lines, source}}"
        ),
        format!(
            "?[document_id, placements, kept, skipped, source] <- \
             [['{document_id}', '[]', 0, 0, 'sidecar']] \
             :put doc_figure_placements {{document_id => placements, kept, skipped, source}}"
        ),
    ] {
        db.run_script(&script, Default::default(), ScriptMutability::Mutable)
            .unwrap();
    }
}

/// The keys left in `doc_chunk_block_sizes` (its chunk ids) and `doc_figure_placements`, sorted.
fn native_rows(db: &DbInstance) -> Vec<String> {
    let mut left = Vec::new();
    for script in [
        "?[k, i] := *doc_chunk_block_sizes{chunk_id: k, block_idx: i}",
        "?[k] := *doc_figure_placements{document_id: k}",
    ] {
        let rows = db
            .run_script(script, Default::default(), ScriptMutability::Immutable)
            .unwrap();
        left.extend(
            rows.rows
                .iter()
                .map(|r| r[0].get_str().unwrap().to_string()),
        );
    }
    left.sort();
    left
}

#[test]
fn clearing_a_document_takes_its_native_sizes_and_placements_and_no_other_s() {
    // Both are removed directly, not only where the next native run writes them again. The size
    // of chunk 7 has no chunk row any more: it is found by the id prefix, not through doc_chunks.
    let db = test_db();
    for did in ["doc-a", "doc-ab"] {
        put_native_rows(&db, did);
    }
    assert_eq!(native_rows(&db).len(), 6);
    clear_generated_evidence(&db, "doc-a").unwrap();
    assert_eq!(
        native_rows(&db),
        ["chunk-doc-ab-0", "chunk-doc-ab-7", "doc-ab"]
    );
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn deleting_a_document_takes_its_native_sizes_and_placements() {
    // A bare `docs delete` used to leave size rows behind.
    let db = test_db();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    fs::write(&path, "Figure 1 shows the impulse.\n").unwrap();
    let policy = archon_policy::EffectivePolicy::default();
    let doc = ingest_file_with_policy(&db, &path, &policy).await.unwrap();
    put_native_rows(&db, &doc.document_id);
    crate::delete::delete_document(&db, &doc.document_id).unwrap();
    assert_eq!(native_rows(&db), Vec::<String>::new());
}

#[test]
fn clearing_a_document_in_a_store_without_the_native_relations_is_not_an_error() {
    // A store made before the two relations existed.
    let db = test_db();
    crate::pdf_native_source::ensure_figure_placements(&db).unwrap();
    for relation in ["doc_chunk_block_sizes", "doc_figure_placements"] {
        db.run_script(
            &format!("::remove {relation}"),
            Default::default(),
            ScriptMutability::Mutable,
        )
        .unwrap();
    }
    clear_generated_evidence(&db, "doc-a").unwrap();
    let relations = db
        .run_script(
            "::relations",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .unwrap();
    let names: Vec<_> = relations
        .rows
        .iter()
        .filter_map(|r| r[0].get_str())
        .collect();
    assert!(names.contains(&"doc_chunks"), "{names:?}");
    assert!(
        !names.contains(&"doc_chunk_block_sizes") && !names.contains(&"doc_figure_placements"),
        "the removal creates neither relation: {names:?}"
    );
}
