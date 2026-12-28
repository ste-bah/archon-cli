//! The pipeline on the `hybrid` engine, which a policy names, and what a change of engine leaves of
//! a document. The other pipeline tests run the default engine, `tsv`.

use cozo::DbInstance;
use serial_test::serial;

use archon_docs::pdf_native_source::figure_placements_for_doc;
use archon_docs::store as docs_store;

use super::test_support::*;
use super::*;

async fn run(
    db: &DbInstance,
    db_path: &Path,
    source: IngestSource<'_>,
    policy: &EffectivePolicy,
) -> PipelineReport {
    let options = PipelineOptions::default();
    let report = ingest_path(db, Some(db_path), source, policy, options, &mut |_| {})
        .await
        .expect("the ingest stage runs");
    assert_eq!(report.ingest_failures, Vec::<String>::new());
    assert_eq!(report.stage_failures(), Vec::<String>::new());
    report
}

fn done(report: &PipelineReport, stage: Stage, doc: &str) -> String {
    let row = report.stage_for(stage, doc).expect("a row per stage");
    match &row.status {
        StageStatus::Done(said) => said.clone(),
        other => panic!("{stage}: {other:?}"),
    }
}

/// With the engine named, the ruled table is an element, the blocks have font sizes that the
/// heading rule reads, and the ingest recorded where the figures are (here: none).
#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_on_the_hybrid_engine_stores_the_table_the_sizes_and_the_placements() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let Some(pdf) = write_pdf_for_hybrid(tmp.path(), "paper.pdf", "hybrid") else {
        return;
    };
    let report = run(&db, &db_path, IngestSource::Path(&pdf), &hybrid_policy()).await;
    let doc = report.documents[0].clone();

    assert!(layer_rows(&db, "doc_paragraphs", &doc) >= 2, "paragraphs");
    let elements = crate::elements::list_document(&db, &doc).unwrap();
    assert!(elements.iter().any(|e| e.kind == "table"), "{elements:#?}");
    let sizes = docs_store::list_block_sizes_for_doc(&db, &doc).unwrap();
    assert!(sizes.values().any(|(_, lines)| *lines > 0), "{sizes:?}");
    assert_eq!(figure_placements_for_doc(&db, &doc).unwrap(), Some(vec![]));
    done(&report, Stage::Headings, &doc);
    let said = done(&report, Stage::Elements, &doc);
    assert!(said.contains("from the ingest's placements"), "{said}");
}

/// A row of every layer without what names the document: ids of chunks and documents are made anew
/// by every ingest.
fn rows(db: &DbInstance, doc: &str) -> (Vec<String>, Vec<String>) {
    let nameless = |text: String| text.replace(doc, "<doc>");
    let paragraphs = crate::paragraphs::list_document(db, doc).unwrap();
    let elements = crate::elements::list_document(db, doc).unwrap();
    (
        paragraphs
            .iter()
            .map(|r| nameless(format!("{r:?}")))
            .collect(),
        elements
            .iter()
            .map(|r| nameless(format!("{r:?}")))
            .collect(),
    )
}

/// A document stored with the hybrid engine and read again under the default one is what an ingest
/// under the default engine gives: no row of the engine it had before is left, in any layer, and
/// the rows say that no figure placements were recorded.
#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_on_the_default_engine_leaves_no_row_of_the_hybrid_engine() {
    use archon_docs::pdf_native_source::{FigurePlacement, NativeExtras, persist_native_extras};
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let Some(pdf) = write_pdf_for_hybrid(tmp.path(), "paper.pdf", "again") else {
        return;
    };
    let hybrid = hybrid_policy();
    let first = run(&db, &db_path, IngestSource::Path(&pdf), &hybrid).await;
    let doc = first.documents[0].clone();
    // A figure, as the hybrid engine records one, and the element of it.
    let figure = FigurePlacement {
        page: 1,
        xref: 7,
        bbox: [72.0, 400.0, 300.0, 600.0],
        area_share: 0.2,
        rotation: 0,
        skip: None,
    };
    let extras = NativeExtras {
        sizes: vec![],
        figures: vec![figure],
    };
    persist_native_extras(&db, &doc, &extras).unwrap();
    let stored = [doc.clone()];
    run(&db, &db_path, IngestSource::Stored(&stored), &hybrid).await;
    let kinds = |db: &DbInstance, doc: &str| -> Vec<String> {
        let elements = crate::elements::list_document(db, doc).unwrap();
        elements.into_iter().map(|e| e.kind).collect()
    };
    assert!(kinds(&db, &doc).contains(&"figure".to_string()));

    let default = EffectivePolicy::default();
    let source = [docs_store::get_doc_source(&db, &doc).unwrap().unwrap()];
    let again = run(&db, &db_path, IngestSource::Reprocess(&source), &default).await;

    let other = tempfile::tempdir().unwrap();
    let (fresh_db, fresh_path) = store(other.path());
    let fresh = run(&fresh_db, &fresh_path, IngestSource::Path(&pdf), &default).await;
    let fresh_doc = fresh.documents[0].clone();
    assert_eq!(rows(&db, &doc), rows(&fresh_db, &fresh_doc));
    assert!(!kinds(&db, &doc).contains(&"figure".to_string()));
    let sizes = docs_store::list_block_sizes_for_doc(&db, &doc).unwrap();
    assert!(sizes.is_empty(), "{sizes:?}");
    assert_eq!(figure_placements_for_doc(&db, &doc).unwrap(), None);
    let said = done(&again, Stage::Elements, &doc);
    let why = "no figure placements recorded by the ingest: the hybrid engine records them";
    assert!(said.contains(why), "{said}");
    let headings = again.stage_for(Stage::Headings, &doc).unwrap().to_string();
    assert!(
        headings.contains("the hybrid engine records sizes"),
        "{headings}"
    );
}
