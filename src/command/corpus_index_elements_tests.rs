//! `dump-elements` on a store whose ingest recorded no figure placements: it says that figures are
//! missing and how they come, for a PDF only.
use super::no_figures_note;
use archon_docs::models::{DocumentStatus, SourceDocument};
use archon_docs::pdf_native_source::{FigurePlacement, NativeExtras, persist_native_extras};
use cozo::DbInstance;

fn store_with(id: &str, media_type: &str) -> DbInstance {
    let db = DbInstance::new("mem", "", "").unwrap();
    archon_docs::schema::ensure_doc_schema(&db).unwrap();
    let doc = SourceDocument {
        document_id: id.into(),
        source_path: "/papers/one".into(),
        media_type: media_type.into(),
        content_hash: "h".into(),
        discovered_at: "2026-01-01T00:00:00Z".into(),
        status: DocumentStatus::Ingested,
    };
    archon_docs::store::insert_doc_source(&db, &doc).unwrap();
    db
}

#[test]
fn corpus_index_dump_elements_says_why_a_pdf_lists_no_figure_and_how_it_gets_them() {
    let db = store_with("doc-1", "application/pdf");
    let note = no_figures_note(&db, "doc-1", &[]).unwrap();
    let note = note.expect("no placements were recorded");
    for named in [
        "recorded no figure placements",
        "a table may be missing",
        "pdf_native_engine = \"hybrid\"",
        "`archon docs reprocess doc-1`",
        "archon docs doctor",
    ] {
        assert!(note.contains(named), "{named}: {note}");
    }
}

#[test]
fn corpus_index_dump_elements_is_silent_where_no_engine_would_add_a_figure() {
    let text = store_with("doc-1", "text/plain");
    assert_eq!(no_figures_note(&text, "doc-1", &[]).unwrap(), None);
    assert_eq!(no_figures_note(&text, "unknown", &[]).unwrap(), None);
    // An ingest that looked for figures and placed one, or none that counts as a figure.
    let pdf = store_with("doc-1", "application/pdf");
    let logo = FigurePlacement {
        page: 1,
        xref: 7,
        bbox: [72.0, 72.0, 90.0, 90.0],
        area_share: 0.001,
        rotation: 0,
        skip: Some("small".into()),
    };
    let extras = NativeExtras {
        sizes: vec![],
        figures: vec![logo],
    };
    persist_native_extras(&pdf, "doc-1", &extras).unwrap();
    assert_eq!(no_figures_note(&pdf, "doc-1", &[]).unwrap(), None);
}
