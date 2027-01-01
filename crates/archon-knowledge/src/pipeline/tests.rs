//! Pipeline tests. Each runs `ingest_path` against an on-disk store in a temporary directory and
//! checks the store's relations directly (the source of truth), not only the report.
//!
//! Every test runs on every platform; the PDF tests skip by name on a host without the native
//! sidecar's tools (`test_support::write_pdf`), and fail where the runner declares them
//! (`ARCHON_TEST_REQUIRE_PDF_TOOLS=1`; for the hybrid engine's packages
//! `ARCHON_TEST_REQUIRE_PDF_PACKAGES=1`), where a skip would prove nothing.

use cozo::DbInstance;
use serial_test::serial;

use super::test_support::*;
use super::*;

fn no_progress() -> impl FnMut(PipelineEvent<'_>) {
    |_| {}
}

async fn run(
    db: &DbInstance,
    db_path: &Path,
    source: IngestSource<'_>,
    options: PipelineOptions,
) -> PipelineReport {
    let policy = EffectivePolicy::default();
    ingest_path(
        db,
        Some(db_path),
        source,
        &policy,
        options,
        &mut no_progress(),
    )
    .await
    .expect("the ingest stage runs")
}

fn status<'a>(report: &'a PipelineReport, stage: Stage, doc: &str) -> &'a StageStatus {
    &report
        .stage_for(stage, doc)
        .unwrap_or_else(|| panic!("no {stage} row for {doc}: {:#?}", report.stages))
        .status
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_default_runs_every_stage_on_a_pdf() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let Some(pdf) = write_pdf(tmp.path(), "paper.pdf", "one") else {
        return;
    };

    let report = run(
        &db,
        &db_path,
        IngestSource::Path(&pdf),
        PipelineOptions::default(),
    )
    .await;

    assert_eq!(report.stage_failures(), Vec::<String>::new());
    assert_eq!(report.documents.len(), 1, "one new document: {report:#?}");
    let doc = report.documents[0].clone();
    // The store, read directly: every chunk indexed, paragraph and element rows present.
    let (chunks, indexed) = chunk_counts(&db, &doc);
    assert!(chunks > 0, "the ingest stored chunks");
    assert_eq!(indexed, chunks, "the index stage indexed every chunk");
    assert_eq!(
        archon_docs::store::count_unindexed_ingested_chunks(&db).unwrap(),
        0,
        "the corpus-wide completion audit is green"
    );
    assert!(
        layer_rows(&db, "doc_paragraphs", &doc) >= 2,
        "body paragraphs"
    );
    let elements = crate::elements::list_document(&db, &doc).unwrap();
    assert!(
        elements.iter().any(|e| e.kind == "table"),
        "the ruled table became an element: {elements:#?}"
    );
    // Every stage reported, in order, and the vector snapshot was rebuilt.
    let order: Vec<Stage> = report.stages.iter().map(|s| s.stage).collect();
    let mut deduped = order.clone();
    deduped.dedup();
    assert_eq!(deduped, Stage::ALL.to_vec());
    assert!(matches!(
        status(&report, Stage::Audit, &doc),
        StageStatus::Done(_)
    ));
    let compact = report.stage(Stage::Compact).next().unwrap();
    assert!(
        matches!(&compact.status, StageStatus::Done(d) if d.contains("vector")),
        "{compact}"
    );
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_defer_index_stores_chunks_and_nothing_after() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let Some(pdf) = write_pdf(tmp.path(), "paper.pdf", "deferred") else {
        return;
    };
    let options = PipelineOptions {
        defer_index: true,
        defer_layers: false,
    };

    let report = run(&db, &db_path, IngestSource::Path(&pdf), options).await;

    let doc = report.documents[0].clone();
    let (chunks, _) = chunk_counts(&db, &doc);
    assert!(chunks > 0, "chunks stored");
    // No index stage ran (chunks left pending are counted in the row; with the tests' shared
    // provider loaded the ingest embeds inline, see `mark_chunks_pending`).
    assert_eq!(layer_rows(&db, "doc_paragraphs", &doc), 0);
    assert_eq!(layer_rows(&db, "doc_elements", &doc), 0);
    // The report says so, for every stage, and nothing failed (no provider was needed).
    assert_eq!(report.stage_failures(), Vec::<String>::new());
    for stage in Stage::ALL {
        let row = report.stage(stage).next().expect("a row per stage");
        assert!(
            matches!(&row.status, StageStatus::Skipped(why) if why.contains("--defer-index")),
            "{row}"
        );
    }
    assert!(report.summary().contains("deferred (--defer-index)"));
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_defer_layers_indexes_without_layer_rows() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let Some(pdf) = write_pdf(tmp.path(), "paper.pdf", "layers-deferred") else {
        return;
    };
    let options = PipelineOptions {
        defer_index: false,
        defer_layers: true,
    };

    let report = run(&db, &db_path, IngestSource::Path(&pdf), options).await;

    let doc = report.documents[0].clone();
    let (chunks, indexed) = chunk_counts(&db, &doc);
    assert_eq!(indexed, chunks, "indexed");
    assert!(matches!(
        status(&report, Stage::Audit, &doc),
        StageStatus::Done(_)
    ));
    assert_eq!(layer_rows(&db, "doc_paragraphs", &doc), 0, "no paragraphs");
    assert_eq!(layer_rows(&db, "doc_elements", &doc), 0, "no elements");
    for stage in Stage::LAYERS {
        let row = report.stage(stage).next().expect("a row per layer stage");
        assert!(
            matches!(&row.status, StageStatus::Skipped(why) if why.contains("--defer-layers")),
            "{row}"
        );
    }
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_paragraph_failure_is_named_and_earlier_stages_stay() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let deferred = PipelineOptions {
        defer_index: true,
        defer_layers: false,
    };
    let Some(a) = write_pdf(tmp.path(), "a.pdf", "good") else {
        return;
    };
    let Some(b) = write_pdf(tmp.path(), "b.pdf", "broken") else {
        return;
    };
    let good = run(&db, &db_path, IngestSource::Path(&a), deferred)
        .await
        .documents[0]
        .clone();
    let bad = run(&db, &db_path, IngestSource::Path(&b), deferred)
        .await
        .documents[0]
        .clone();
    corrupt_one_block(&db, &bad);

    let ids = [good.clone(), bad.clone()];
    let report = run(
        &db,
        &db_path,
        IngestSource::Stored(&ids),
        PipelineOptions::default(),
    )
    .await;

    // The failure is named, by stage and document, and only that one.
    let failures = report.stage_failures();
    assert_eq!(failures.len(), 1, "{failures:#?}");
    assert!(
        failures[0].starts_with(&format!("paragraphs [{bad}]")),
        "{failures:#?}"
    );
    // The broken document's later stages did not run, and say why.
    for stage in [Stage::BlockSizes, Stage::Headings, Stage::Elements] {
        assert!(
            matches!(status(&report, stage, &bad), StageStatus::Skipped(w) if w.contains("paragraphs stage failed"))
        );
    }
    // What the earlier stages wrote stays: its chunks are indexed.
    let (chunks, indexed) = chunk_counts(&db, &bad);
    assert!(chunks > 0);
    assert_eq!(indexed, chunks);
    // The other document went all the way.
    assert!(layer_rows(&db, "doc_paragraphs", &good) > 0);
    assert!(layer_rows(&db, "doc_elements", &good) > 0);
    assert_eq!(layer_rows(&db, "doc_paragraphs", &bad), 0);
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_runs_the_stages_on_the_reextracted_document() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let Some(pdf) = write_pdf(tmp.path(), "paper.pdf", "reprocessed") else {
        return;
    };
    let deferred = PipelineOptions {
        defer_index: true,
        defer_layers: false,
    };
    let doc = run(&db, &db_path, IngestSource::Path(&pdf), deferred)
        .await
        .documents[0]
        .clone();
    assert_eq!(
        layer_rows(&db, "doc_paragraphs", &doc),
        0,
        "before: no layers"
    );
    let source = archon_docs::store::get_doc_source(&db, &doc)
        .unwrap()
        .unwrap();

    let docs = [source];
    let report = run(
        &db,
        &db_path,
        IngestSource::Reprocess(&docs),
        PipelineOptions::default(),
    )
    .await;

    assert_eq!(report.stage_failures(), Vec::<String>::new());
    assert!(matches!(report.ingest, IngestOutcome::Reprocess(ref o) if o.len() == 1));
    let (chunks, indexed) = chunk_counts(&db, &doc);
    assert_eq!(indexed, chunks, "after: indexed");
    assert!(
        layer_rows(&db, "doc_paragraphs", &doc) > 0,
        "after: paragraphs"
    );
    assert!(layer_rows(&db, "doc_elements", &doc) > 0, "after: elements");
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_without_a_provider_fails_the_index_by_document() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let note = tmp.path().join("note.md");
    std::fs::write(
        &note,
        "# A note\n\nBody text of a note about the pipeline.\n",
    )
    .unwrap();
    let deferred = PipelineOptions {
        defer_index: true,
        defer_layers: false,
    };
    let doc = run(&db, &db_path, IngestSource::Path(&note), deferred)
        .await
        .documents[0]
        .clone();
    mark_chunks_pending(&db, &doc);

    // The stages after ingest with no embedding provider configured.
    let mut rows = Vec::new();
    let docs = [doc.clone()];
    let options = PipelineOptions::default();
    stages::run_after_ingest_with(&db, Some(&db_path), &docs, options, None, &mut |r| {
        rows.push(r)
    });

    let row = |stage: Stage| {
        rows.iter()
            .find(|r| r.stage == stage && r.document_id.as_deref() == Some(doc.as_str()))
            .unwrap_or_else(|| panic!("no {stage} row: {rows:#?}"))
            .status
            .clone()
    };
    assert!(
        matches!(row(Stage::Index), StageStatus::Failed(w) if w.contains("--defer-index")),
        "{rows:#?}"
    );
    assert!(matches!(row(Stage::Audit), StageStatus::Failed(_)));
    assert!(
        matches!(row(Stage::Paragraphs), StageStatus::Skipped(w) if w.contains("index is incomplete"))
    );
    // The ingest transaction stays: the chunks are stored, pending.
    let (chunks, indexed) = chunk_counts(&db, &doc);
    assert!(chunks > 0);
    assert_eq!(indexed, 0);
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_duplicate_ingest_runs_no_stage_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let note = tmp.path().join("note.md");
    std::fs::write(&note, "# A note\n\nThe same note twice.\n").unwrap();
    let deferred = PipelineOptions {
        defer_index: true,
        defer_layers: false,
    };
    run(&db, &db_path, IngestSource::Path(&note), deferred).await;

    let report = run(
        &db,
        &db_path,
        IngestSource::Path(&note),
        PipelineOptions::default(),
    )
    .await;

    assert!(report.documents.is_empty());
    assert_eq!(report.stage_failures(), Vec::<String>::new());
    for stage in Stage::ALL {
        let row = report.stage(stage).next().expect("a row per stage");
        assert!(
            matches!(&row.status, StageStatus::Skipped(w) if w.contains("no document")),
            "{row}"
        );
    }
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_missing_path_is_an_error_not_an_empty_run() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let missing = tmp.path().join("absent.pdf");
    let policy = EffectivePolicy::default();
    let err = ingest_path(
        &db,
        Some(&db_path),
        IngestSource::Path(&missing),
        &policy,
        PipelineOptions::default(),
        &mut no_progress(),
    )
    .await
    .expect_err("a missing path must not be a successful empty run");
    assert!(err.to_string().contains("does not exist"), "{err}");
}

#[test]
fn pipeline_stage_rows_print_stage_scope_and_status() {
    let row = StageReport {
        stage: Stage::Headings,
        document_id: Some("doc-1".into()),
        status: StageStatus::Skipped("why".into()),
    };
    assert_eq!(
        row.to_string(),
        "Pipeline paragraphs (heading rule) [doc-1]: skipped: why"
    );
    let row = StageReport {
        stage: Stage::Compact,
        document_id: None,
        status: StageStatus::Failed("boom".into()),
    };
    assert_eq!(
        row.to_string(),
        "Pipeline vector-compact [run]: FAILED: boom"
    );
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reports_the_ingest_before_the_stage_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let note = tmp.path().join("note.md");
    std::fs::write(&note, "# A note\n\nEvents in order.\n").unwrap();
    let policy = EffectivePolicy::default();
    let mut seen: Vec<String> = Vec::new();
    let options = PipelineOptions {
        defer_index: true,
        defer_layers: false,
    };
    let report = ingest_path(
        &db,
        Some(&db_path),
        IngestSource::Path(&note),
        &policy,
        options,
        &mut |event| {
            seen.push(match event {
                PipelineEvent::Ingested(_) => "ingested".to_string(),
                PipelineEvent::Stage(row) => row.stage.to_string(),
                other => format!("{other:?}"),
            })
        },
    )
    .await
    .unwrap();
    assert_eq!(seen[0], "ingested", "{seen:?}");
    assert_eq!(
        seen.len(),
        1 + report.stages.len(),
        "every row was handed out"
    );
}

/// The figure placements that the ingest recorded (only the hybrid and pymupdf engines do) reach
/// the elements stage.
#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_elements_take_the_ingests_figure_placements() {
    use archon_docs::pdf_native_source::{FigurePlacement, NativeExtras, persist_native_extras};
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let Some(pdf) = write_pdf_for_hybrid(tmp.path(), "paper.pdf", "figured") else {
        return;
    };
    let deferred = PipelineOptions {
        defer_index: true,
        defer_layers: false,
    };
    let (source, policy) = (IngestSource::Path(&pdf), hybrid_policy());
    let mut quiet = no_progress();
    let first = ingest_path(&db, Some(&db_path), source, &policy, deferred, &mut quiet).await;
    let doc = first.unwrap().documents[0].clone();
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
    let ids = [doc.clone()];
    let report = run(
        &db,
        &db_path,
        IngestSource::Stored(&ids),
        PipelineOptions::default(),
    )
    .await;

    assert_eq!(report.stage_failures(), Vec::<String>::new());
    let elements = crate::elements::list_document(&db, &doc).unwrap();
    assert!(elements.iter().any(|e| e.kind == "figure"), "{elements:#?}");
    let row = status(&report, Stage::Elements, &doc);
    assert!(
        matches!(row, StageStatus::Done(d) if d.contains("from the ingest's placements")),
        "{row:?}"
    );
}
