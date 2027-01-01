//! The engine of a stored PDF, read from the extraction record.

use super::*;
use crate::models::ArtifactRecord;

fn document(id: &str, media_type: &str, status: DocumentStatus) -> SourceDocument {
    SourceDocument {
        document_id: id.to_string(),
        source_path: format!("/papers/{id}"),
        media_type: media_type.to_string(),
        content_hash: format!("hash-{id}"),
        discovered_at: String::new(),
        status,
    }
}

fn pdf(id: &str) -> SourceDocument {
    document(id, "application/pdf", DocumentStatus::Ingested)
}

fn store_in_memory() -> DbInstance {
    let db = DbInstance::new("mem", "", "").expect("open a store in memory");
    crate::schema::ensure_doc_schema(&db).expect("the schema");
    db
}

/// The text artifact of `document_id` and the record of the tool that made it, as an ingest writes
/// them.
fn extracted(db: &DbInstance, document_id: &str, run: &str, tool: &str) {
    let artifact = format!("ocr-result-{document_id}-{run}");
    let record = ArtifactRecord {
        artifact_id: artifact.clone(),
        document_id: document_id.to_string(),
        artifact_type: "ocr_text".to_string(),
        content_hash: String::new(),
        created_at: format!("2026-01-0{run}T00:00:00+00:00"),
        provenance_record_id: String::new(),
    };
    crate::store::insert_artifact(db, &record).expect("the artifact");
    crate::provenance_chunks::persist_chunk_integrity(
        db,
        &artifact,
        &[],
        &BTreeMap::new(),
        tool,
        "sha",
        run,
    )
    .expect("the record");
}

#[test]
fn the_tool_name_of_an_ingest_reads_back_as_its_engine() {
    for (engine, _) in ENGINES {
        let tool = tool_name(COORD_PDF_NATIVE, engine);
        assert_eq!(PdfEngine::of(tool), PdfEngine::Native(engine.as_str()));
        assert_eq!(PdfEngine::of(tool).to_string(), engine.as_str());
        // The engine of the policy read nothing of these.
        assert_eq!(
            PdfEngine::of(tool_name(COORD_MARKER, engine)),
            PdfEngine::Marker
        );
        let none = tool_name(crate::block_chunking::COORD_NONE, engine);
        assert_eq!(PdfEngine::of(none), PdfEngine::PlainText);
    }
    assert_eq!(PdfEngine::of(IMAGE_TEXT), PdfEngine::ImageText);
}

#[test]
fn a_store_of_two_engines_says_so_and_calls_an_unnamed_engine_unknown() {
    let db = store_in_memory();
    let tools = [
        ("a", "pdf-native/tsv"),
        ("b", "pdf-native/hybrid"),
        ("c", "pdf-native/tsv"),
        ("d", "pdf-native"),
    ];
    for (id, tool) in tools {
        extracted(&db, id, "1", tool);
    }
    let engines = |documents: &[SourceDocument]| {
        status_lines(&count(&db, documents).expect("count the engines"))
    };
    let unknown = "1 unknown (stored by another version of archon)";
    let all = [pdf("a"), pdf("b"), pdf("c"), pdf("d")];
    let lines = engines(&all);
    assert_eq!(
        lines[0],
        format!("PDF engines:     1 hybrid, 2 tsv, {unknown}")
    );
    assert!(lines[1].contains("More than one engine"), "{lines:?}");
    assert_eq!(lines.len(), 2);
    // One engine, and one that is not known: that they differ cannot be said.
    assert_eq!(
        engines(&[pdf("a"), pdf("d")]),
        [format!("PDF engines:     1 tsv, {unknown}")]
    );
    let of = |id| engine_of(&db, &pdf(id)).expect("the engine");
    assert_eq!(of("b"), Some(PdfEngine::Native("hybrid")));
    assert_eq!(of("d"), Some(PdfEngine::Unknown));
}

#[test]
fn the_last_extraction_of_a_document_names_its_engine() {
    let db = store_in_memory();
    // The ids sort against the times, so the order of the rows alone does not give the answer.
    extracted(&db, "a", "2", "pdf-native/tsv");
    extracted(&db, "a", "1", "pdf-native/hybrid");
    let engine = engine_of(&db, &pdf("a")).expect("the engine");
    assert_eq!(engine, Some(PdfEngine::Native("tsv")));
}

#[test]
fn a_document_without_a_record_has_an_unknown_engine_only_if_it_was_read() {
    let db = DbInstance::new("mem", "", "").expect("a store without any relation");
    let of = |document: &SourceDocument| engine_of(&db, document).expect("the engine");
    assert_eq!(of(&pdf("a")), Some(PdfEngine::Unknown));
    for status in [DocumentStatus::Discovered, DocumentStatus::Failed] {
        assert_eq!(of(&document("a", "application/pdf", status)), None);
    }
    assert_eq!(
        of(&document("a", "text/plain", DocumentStatus::Ingested)),
        None
    );
    assert_eq!(status_lines(&BTreeMap::new()), [""; 0]);
}
