//! The CLI side of `archon_knowledge::pipeline::ingest_path`, shared by `docs ingest`,
//! `docs reprocess`, `kb ingest` and `kb reprocess`: the two opt-out flags, the embedding provider
//! the index stage needs, each stage row printed as it is made (`/api/ingest/run` runs this CLI,
//! so the rows land in the job's log), and the closing line with the exit status.

use std::path::Path;

use anyhow::{Result, bail};
use cozo::DbInstance;

use archon_knowledge::pipeline::{
    IngestOutcome, IngestSource, PipelineEvent, PipelineOptions, PipelineReport, ReprocessEnd,
};

pub(crate) fn options(defer_index: bool, defer_layers: bool) -> PipelineOptions {
    PipelineOptions {
        defer_index,
        defer_layers,
    }
}

/// Says where archon 1.9.3 left the vectors, if it did, while the run has written none and the old
/// folder can still be moved. Then loads the embedding provider unless the index is deferred. A
/// provider that does not load is not an error here: the index stage then fails for every document
/// by name, with the reason.
pub(crate) fn prepare_index(db: &DbInstance, options: PipelineOptions) {
    crate::command::docs_vector::print_left_behind_vectors(db);
    if !options.defer_index {
        let _ = crate::command::docs_embedding::init_embedding(db);
    }
}

/// Runs `archon_knowledge::pipeline::ingest_path` on `source`, handing the ingest outcome to
/// `on_ingested` and printing each stage row as it is made.
pub(crate) async fn run(
    db: &DbInstance,
    db_path: &Path,
    source: IngestSource<'_>,
    policy: &archon_policy::EffectivePolicy,
    options: PipelineOptions,
    on_ingested: &mut dyn FnMut(&IngestOutcome),
) -> Result<PipelineReport> {
    archon_knowledge::pipeline::ingest_path(
        db,
        Some(db_path),
        source,
        policy,
        options,
        &mut |event| match &event {
            PipelineEvent::Ingested(outcome) => on_ingested(outcome),
            _ => print_stage(&event),
        },
    )
    .await
}

/// Prints a stage row, and the engine that reads the PDFs; the other events are the caller's to print.
pub(crate) fn print_stage(event: &PipelineEvent<'_>) {
    match event {
        PipelineEvent::Stage(row) => println!("{row}"),
        PipelineEvent::ReadingPdfs {
            pdf,
            read_ahead_jobs,
        } => println!(
            "{}",
            crate::command::docs_reprocess::native_extractor_banner(pdf, *read_ahead_jobs)
        ),
        _ => {}
    }
}

/// The closing line, and the exit status: non-zero, naming each failure, when any document
/// failed at ingest (it ends `Failed`; the others were ingested and went on) or any stage after
/// ingest failed; a reprocess names the documents that lost their evidence apart from those it
/// left as they were, and one that a fault of the run stopped says how many documents it did not
/// attempt. The rule is written in `docs/ingestion/native-extraction-resolution.md`.
pub(crate) fn finish(report: &PipelineReport) -> Result<()> {
    println!("{}", closing_line(report));
    let mut parts = Vec::new();
    let mut named = |what: &str, failures: Vec<String>| {
        if !failures.is_empty() {
            let (count, failures) = (failures.len(), failures.join("; "));
            parts.push(format!("{count} document(s) {what}: {failures}"));
        }
    };
    if let IngestOutcome::Reprocess(_) = &report.ingest {
        let ended = |end| {
            let ended = report.reprocess_ended(end);
            ended.iter().filter_map(|o| o.failure()).collect()
        };
        let failed = "failed, the earlier evidence is gone";
        named(failed, ended(ReprocessEnd::Failed));
        named("left as they were", ended(ReprocessEnd::LeftAsItWas));
    } else {
        named("failed at ingest", report.ingest_failures.clone());
    }
    if report.not_attempted > 0 {
        parts.push(format!(
            "the run stopped there: {} document(s) not attempted, left as they were",
            report.not_attempted
        ));
    }
    let failures = report.stage_failures();
    if !failures.is_empty() {
        parts.push(format!(
            "{} stage failure(s): {}",
            failures.len(),
            failures.join("; ")
        ));
    }
    if parts.is_empty() {
        return Ok(());
    }
    bail!("pipeline: {}", parts.join("; "))
}

/// [`run_line`], and what a folder holds that was not read: files by their type, videos, and links.
fn closing_line(report: &PipelineReport) -> String {
    let mut line = run_line(report);
    if let IngestOutcome::Directory(folder) = &report.ingest {
        for (count, what) in [
            (
                folder.files_passed_over,
                "file(s) passed over for their type",
            ),
            (
                folder.videos_passed_over,
                "video(s) passed over (archon docs ingest <video> reads one)",
            ),
            (folder.links_not_followed, "link(s) not followed"),
        ] {
            if count > 0 {
                line.push_str(&format!("; {count} {what}"));
            }
        }
    }
    line
}

/// The report's summary, unless a document failed at ingest: then it says so, and with nothing
/// ingested it claims no stage, since nothing was indexed or compacted and no layers were built.
/// The summary of a reprocess counts the documents that failed itself.
fn run_line(report: &PipelineReport) -> String {
    let count = report.ingest_failures.len();
    let failed = format!("{count} document(s) failed at ingest");
    if count == 0 || matches!(report.ingest, IngestOutcome::Reprocess(_)) {
        report.summary()
    } else if report.documents.is_empty() {
        format!("Pipeline: no document ingested; {failed}; no stage ran")
    } else {
        format!("{}; {failed}", report.summary())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archon_knowledge::pipeline::{ReprocessOutcome, Stage, StageReport, StageStatus};

    fn report(status: StageStatus) -> PipelineReport {
        PipelineReport {
            options: options(false, false),
            ingest: IngestOutcome::Stored,
            documents: vec!["doc-1".into()],
            ingest_failures: Vec::new(),
            not_attempted: 0,
            stages: vec![StageReport {
                stage: Stage::Paragraphs,
                document_id: Some("doc-1".into()),
                status,
            }],
        }
    }

    #[test]
    fn pipeline_finish_fails_and_names_a_failed_stage() {
        let err = finish(&report(StageStatus::Failed("bad block".into())))
            .expect_err("a failed stage exits non-zero");
        assert_eq!(
            err.to_string(),
            "pipeline: 1 stage failure(s): paragraphs [doc-1]: bad block"
        );
    }

    #[test]
    fn pipeline_finish_passes_done_and_skipped_rows() {
        finish(&report(StageStatus::Done("3 rows".into()))).unwrap();
        finish(&report(StageStatus::Skipped("deferred".into()))).unwrap();
    }

    fn failed_at_ingest(documents: Vec<String>, stage: StageStatus) -> PipelineReport {
        PipelineReport {
            documents,
            ingest_failures: vec!["doc-9: processing failed; the document status is Failed".into()],
            ..report(stage)
        }
    }

    #[test]
    fn pipeline_finish_fails_when_every_document_failed_at_ingest() {
        // Nothing was ingested, so the closing line claims no stage and the run fails.
        let all_failed = failed_at_ingest(
            Vec::new(),
            StageStatus::Skipped("no document was ingested by this run".into()),
        );
        let line = closing_line(&all_failed);
        assert!(!line.contains("indexed, compacted, layers built"), "{line}");
        assert!(line.contains("1 document(s) failed at ingest"), "{line}");
        let err = finish(&all_failed).expect_err("an all-failed ingest exits non-zero");
        assert_eq!(
            err.to_string(),
            "pipeline: 1 document(s) failed at ingest: \
             doc-9: processing failed; the document status is Failed"
        );
    }

    #[test]
    fn pipeline_finish_fails_when_one_document_failed_and_the_others_went_on() {
        // The documented rule: the good documents are ingested and go through the stages; the
        // run still exits non-zero, naming the one that failed.
        let mixed = failed_at_ingest(vec!["doc-1".into()], StageStatus::Done("3 rows".into()));
        let line = closing_line(&mixed);
        assert!(line.starts_with("Pipeline: 1 document(s);"), "{line}");
        assert!(line.ends_with("; 1 document(s) failed at ingest"), "{line}");
        let err = finish(&mixed).expect_err("a failed document exits non-zero");
        assert!(
            err.to_string().contains("doc-9: processing failed"),
            "{err}"
        );
    }

    #[test]
    fn pipeline_finish_says_how_many_documents_a_stopped_run_did_not_attempt() {
        // The run stopped on doc-9; the documents before it went through the stages.
        let refused = |id: &str, end, why: &str| ReprocessOutcome {
            document_id: id.into(),
            source_path: format!("/papers/{id}.pdf"),
            result: Err(archon_docs::errors::DocsError::Validation {
                message: why.into(),
            }),
            end,
        };
        let stopped = PipelineReport {
            not_attempted: 3,
            ingest: IngestOutcome::Reprocess(vec![
                refused("doc-7", ReprocessEnd::LeftAsItWas, "the file changed"),
                refused("doc-9", ReprocessEnd::Failed, "a package is missing"),
            ]),
            ..report(StageStatus::Done("3 rows".into()))
        };
        assert_eq!(
            closing_line(&stopped),
            "Pipeline: 0 document(s) reprocessed, 1 failed (earlier evidence gone), \
             1 left as they were, 3 not attempted; indexed, compacted, layers built; \
             0 stage failure(s)"
        );
        let err = finish(&stopped).expect_err("a stopped run exits non-zero");
        assert_eq!(
            err.to_string(),
            "pipeline: 1 document(s) failed, the earlier evidence is gone: \
             doc-9: Validation error: a package is missing; \
             1 document(s) left as they were: doc-7: Validation error: the file changed; \
             the run stopped there: 3 document(s) not attempted, left as they were"
        );
    }

    #[test]
    fn closing_line_counts_the_files_of_a_folder_that_were_passed_over() {
        let folder = |files_passed_over| {
            IngestOutcome::Directory(archon_docs::ingest::IngestResult {
                files_passed_over,
                ..Default::default()
            })
        };
        let with = |ingest, report| closing_line(&PipelineReport { ingest, ..report });
        let done = || report(StageStatus::Done("3 rows".into()));
        let tail = "; 2 file(s) passed over for their type";
        assert_eq!(with(folder(0), done()), closing_line(&done()));
        assert_eq!(
            with(folder(2), done()),
            format!("{}{tail}", closing_line(&done()))
        );
        let rest = IngestOutcome::Directory(archon_docs::ingest::IngestResult {
            files_passed_over: 2,
            videos_passed_over: 1,
            links_not_followed: 3,
            ..Default::default()
        });
        assert_eq!(
            with(rest, done()),
            format!(
                "{}{tail}; 1 video(s) passed over (archon docs ingest <video> reads one); \
                 3 link(s) not followed",
                closing_line(&done())
            )
        );
        // Also when no document of the folder was ingested.
        let failed = || failed_at_ingest(Vec::new(), StageStatus::Skipped("none".into()));
        assert_eq!(
            with(folder(2), failed()),
            format!(
                "Pipeline: no document ingested; 1 document(s) failed at ingest; no stage ran{tail}"
            )
        );
    }

    #[test]
    fn pipeline_finish_names_ingest_and_stage_failures_together() {
        let both = failed_at_ingest(
            vec!["doc-1".into()],
            StageStatus::Failed("bad block".into()),
        );
        let err = finish(&both).expect_err("both kinds exit non-zero");
        assert_eq!(
            err.to_string(),
            "pipeline: 1 document(s) failed at ingest: \
             doc-9: processing failed; the document status is Failed; \
             1 stage failure(s): paragraphs [doc-1]: bad block"
        );
    }
}
