//! What a reprocess over several documents does on a fault of the run (a missing script, an
//! equations folder that is not there, a missing dependency): it stops there, and the documents
//! after it stay as they were. A fault of one document is not one: the run goes on past it.

use serial_test::serial;

use archon_docs::pdf_native_source::{EQUATIONS_DIR_ENV, PdfNativeSource};
use archon_docs::store as docs_store;
use archon_docs::vector_store::DocVectorStore;

use super::test_support::*;
use super::*;

#[path = "reprocess_setting_tests.rs"]
mod setting_tests;

const DEFERRED: PipelineOptions = PipelineOptions {
    defer_index: true,
    defer_layers: false,
};

/// `ARCHON_EQUATIONS_DIR` set for one test and put back on drop; every test of this crate that
/// runs a sidecar is serial with it (`pipeline_embed`).
struct EquationsDir(Option<std::ffi::OsString>);
impl EquationsDir {
    fn set(value: &Path) -> Self {
        let before = std::env::var_os(EQUATIONS_DIR_ENV);
        unsafe { std::env::set_var(EQUATIONS_DIR_ENV, value) };
        EquationsDir(before)
    }
}
impl Drop for EquationsDir {
    fn drop(&mut self) {
        match self.0.take() {
            Some(before) => unsafe { std::env::set_var(EQUATIONS_DIR_ENV, before) },
            None => unsafe { std::env::remove_var(EQUATIONS_DIR_ENV) },
        }
    }
}

async fn run(
    db: &DbInstance,
    db_path: &Path,
    source: IngestSource<'_>,
    policy: &EffectivePolicy,
    options: PipelineOptions,
) -> PipelineReport {
    ingest_path(db, Some(db_path), source, policy, options, &mut |_| {})
        .await
        .expect("the ingest stage runs")
}

/// Ingests `path` (with the index and the layers unless `options` defers them) and returns its
/// registration, whatever its status.
async fn ingested(
    db: &DbInstance,
    db_path: &Path,
    path: &Path,
    options: PipelineOptions,
) -> SourceDocument {
    let policy = EffectivePolicy::default();
    run(db, db_path, IngestSource::Path(path), &policy, options).await;
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap();
    docs_store::list_doc_sources(db)
        .unwrap()
        .into_iter()
        .find(|d| canonical(Path::new(&d.source_path)) == canonical(path))
        .expect("registered")
}

/// A document's evidence: its status, its chunk and page ids, and how many vectors it has.
fn evidence(db: &DbInstance, id: &str) -> (DocumentStatus, Vec<String>, Vec<String>, usize) {
    let status = docs_store::get_doc_source(db, id).unwrap().unwrap().status;
    let chunks = docs_store::list_chunks_for_doc(db, id).unwrap();
    let chunks: Vec<String> = chunks.into_iter().map(|c| c.chunk_id).collect();
    let pages = docs_store::list_pages_for_doc(db, id).unwrap();
    let pages = pages.into_iter().map(|p| p.page_id).collect();
    let vectors = match DocVectorStore::existing_for_db(db).unwrap() {
        Some(store) => store
            .list_vector_chunk_ids()
            .unwrap()
            .iter()
            .filter(|(_provider, chunk_id)| chunks.contains(chunk_id))
            .count(),
        None => 0,
    };
    (status, chunks, pages, vectors)
}

fn outcomes(report: &PipelineReport) -> &[ReprocessOutcome] {
    match &report.ingest {
        IngestOutcome::Reprocess(outcomes) => outcomes,
        other => panic!("not a reprocess: {other:?}"),
    }
}

fn ends(report: &PipelineReport) -> Vec<ReprocessEnd> {
    outcomes(report).iter().map(|o| o.end).collect()
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_stops_on_an_equations_dir_that_is_no_folder() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let mut docs = Vec::new();
    for name in ["a", "b"] {
        let Some(pdf) = write_pdf(tmp.path(), &format!("{name}.pdf"), name) else {
            return;
        };
        docs.push(ingested(&db, &db_path, &pdf, PipelineOptions::default()).await);
    }
    let before: Vec<_> = docs.iter().map(|d| evidence(&db, &d.document_id)).collect();
    for (status, chunks, pages, vectors) in &before {
        assert_eq!(*status, DocumentStatus::Ingested);
        assert!(!chunks.is_empty() && !pages.is_empty() && *vectors > 0);
    }

    let named = tmp.path().join("no-such-equations");
    let _env = EquationsDir::set(&named);
    let policy = EffectivePolicy::default();
    let source = IngestSource::Reprocess(&docs);
    let report = run(&db, &db_path, source, &policy, PipelineOptions::default()).await;

    let after: Vec<_> = docs.iter().map(|d| evidence(&db, &d.document_id)).collect();
    assert_eq!(after, before, "both documents keep their status and rows");
    assert_eq!(
        ends(&report),
        [ReprocessEnd::LeftAsItWas],
        "the second is never attempted"
    );
    assert_eq!(report.not_attempted, 1);
    assert!(report.documents.is_empty(), "{:?}", report.documents);
    let failures = report.ingest_failures.join("\n");
    assert!(failures.starts_with(&docs[0].document_id), "{failures}");
    let fault = format!("ARCHON_EQUATIONS_DIR is set to {}", named.display());
    assert_eq!(failures.matches(&fault).count(), 1, "{failures}");
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_stops_on_a_sidecar_exit_4_and_the_second_document_is_untouched() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let mut docs = Vec::new();
    for name in ["a", "b"] {
        let Some(pdf) = write_pdf(tmp.path(), &format!("{name}.pdf"), name) else {
            return;
        };
        docs.push(ingested(&db, &db_path, &pdf, PipelineOptions::default()).await);
    }
    let second = evidence(&db, &docs[1].document_id);
    assert!(second.0 == DocumentStatus::Ingested && second.3 > 0);

    // A stand-in sidecar, run by the interpreter the real one gets. It reads every PDF but these
    // two, so the check before the first document passes.
    let script = tmp.path().join("exit_4.py");
    let body = format!(
        "import os, sys\nif os.path.basename(sys.argv[1]) in ('a.pdf', 'b.pdf'):\n    \
         print('pdf-native: missing dependency: pymupdf', file=sys.stderr)\n    sys.exit(4)\n\
         print({:?})\n",
        setting_tests::GOOD_TREE
    );
    std::fs::write(&script, body).unwrap();
    let mut policy = EffectivePolicy::default();
    policy.docs.pdf.pdf_native_python = Some(PdfNativeSource::interpreter_for(&policy.docs.pdf).0);
    policy.docs.pdf.pdf_native_script = Some(script.to_string_lossy().into_owned());
    let source = IngestSource::Reprocess(&docs);
    let report = run(&db, &db_path, source, &policy, DEFERRED).await;

    assert_eq!(
        evidence(&db, &docs[1].document_id),
        second,
        "the second document stays as it was"
    );
    assert_eq!(ends(&report), [ReprocessEnd::Failed]);
    assert_eq!(report.not_attempted, 1);
    // Exit 4 shows at the first sidecar run, after that document's rows were cleared.
    let first = evidence(&db, &docs[0].document_id);
    assert_eq!((first.0, first.1.len()), (DocumentStatus::Failed, 0));
    let failures = report.ingest_failures.join("\n");
    let fault = "a required dependency is missing";
    assert_eq!(failures.matches(fault).count(), 1, "{failures}");
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_goes_on_past_a_fault_of_one_document_and_finishes_those_done() {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let broken = tmp.path().join("broken.pdf");
    std::fs::write(&broken, b"%PDF-1.4\nnot a PDF after all\n").unwrap();
    let note = tmp.path().join("note.md");
    std::fs::write(&note, "# A note\n\nBody text about plain things.\n").unwrap();
    let mut docs = Vec::new();
    for path in [&broken, &note] {
        docs.push(ingested(&db, &db_path, path, DEFERRED).await);
    }
    for name in ["a", "b"] {
        let Some(pdf) = write_pdf(tmp.path(), &format!("{name}.pdf"), name) else {
            return;
        };
        docs.push(ingested(&db, &db_path, &pdf, DEFERRED).await);
    }
    let before: Vec<_> = docs.iter().map(|d| evidence(&db, &d.document_id)).collect();
    assert_eq!(before[0].0, DocumentStatus::Failed, "an unreadable PDF");

    let mut policy = EffectivePolicy::default();
    let missing = tmp.path().join("no_such_sidecar.py");
    policy.docs.pdf.pdf_native_script = Some(missing.to_string_lossy().into_owned());
    let source = IngestSource::Reprocess(&docs);
    let report = run(&db, &db_path, source, &policy, PipelineOptions::default()).await;

    // The unreadable PDF fails on its own and the note is done; the first PDF that would run the
    // sidecar stops the run, and the last is not attempted.
    let ids = |docs: &[SourceDocument]| -> Vec<String> {
        docs.iter().map(|d| d.document_id.clone()).collect()
    };
    let tried: Vec<_> = outcomes(&report)
        .iter()
        .map(|o| o.document_id.clone())
        .collect();
    assert_eq!(tried, ids(&docs[..3]));
    let [failed, done, left] = [
        ReprocessEnd::Failed,
        ReprocessEnd::Reprocessed,
        ReprocessEnd::LeftAsItWas,
    ];
    assert_eq!(ends(&report), [failed, done, left]);
    assert_eq!(report.not_attempted, 1);
    assert_eq!(report.documents, ids(&docs[1..2]));
    assert_eq!(report.ingest_failures.len(), 2, "{report:#?}");
    for k in [2, 3] {
        assert_eq!(evidence(&db, &docs[k].document_id), before[k], "{k}");
    }
    // The note's rows were cleared and written again, so the stages run on it all the same.
    let (chunks, indexed) = chunk_counts(&db, &docs[1].document_id);
    assert!(chunks > 0 && indexed == chunks, "{indexed} of {chunks}");
    let audit = report.stage_for(Stage::Audit, &docs[1].document_id);
    assert!(
        matches!(audit.map(|r| &r.status), Some(StageStatus::Done(_))),
        "{audit:?}"
    );
}
