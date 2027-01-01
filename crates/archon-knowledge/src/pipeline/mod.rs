//! The default ingest pipeline.
//!
//! [`ingest_path`] is the one path every caller that adds a source takes (`docs ingest`,
//! `docs reprocess`, `kb ingest` for a path and for a URL, `kb reprocess`; `/api/ingest/run` and
//! the `DocIngest` tool run `docs ingest`/`kb ingest`). It runs, in order:
//!
//! ingest → index → completion audit → vector-compact → paragraphs → block sizes →
//! paragraphs (heading rule) → elements
//!
//! The two opt-outs are [`PipelineOptions::defer_index`] (chunks stored, nothing after: the
//! layers need the index) and [`PipelineOptions::defer_layers`] (indexed, audited and compacted;
//! no paragraph, block-size or element rows). Every stage reports a row — done, skipped with its
//! reason, or failed with its error — per document where it runs per document. A failed stage
//! does not undo what the stages before it wrote: the ingest transaction, the vectors and the
//! earlier layers stay, and the failure is named in [`PipelineReport::stage_failures`].
//!
//! The caller initialises the embedding provider (`archon_docs::embed`) before the call unless
//! the index is deferred; with no provider the index stage fails for every document, by name.
//! With `defer_index` the caller must NOT load one: `archon_docs` ingest embeds each chunk as it
//! stores it whenever a provider is loaded. The deferred index row reports the chunks actually
//! left pending.

mod report;
mod stages;

#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod failure_tests;
#[cfg(test)]
mod reprocess_stop_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use cozo::DbInstance;

use archon_docs::models::{DocumentStatus, SourceDocument};
use archon_policy::{EffectivePolicy, PdfPolicy};

pub use report::{
    IngestOutcome, PipelineReport, ReprocessEnd, ReprocessOutcome, Stage, StageReport, StageStatus,
};

/// The two opt-outs; the default runs every stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PipelineOptions {
    /// Store the chunks and stop: no index, no audit, no compact, no layers.
    pub defer_index: bool,
    /// Index, audit and compact; build no paragraph, block-size or element rows.
    pub defer_layers: bool,
}

/// What the ingest stage ingests.
#[derive(Clone, Copy, Debug)]
pub enum IngestSource<'a> {
    /// A file or a directory, through `archon_docs::ingest`.
    Path(&'a Path),
    /// Documents already in the store, re-extracted in place (`docs reprocess`, `kb reprocess`).
    Reprocess(&'a [SourceDocument]),
    /// Documents the caller stored itself (`kb ingest <url>` fetches and stores the page); the
    /// pipeline checks they are Ingested and runs the stages after ingest on them.
    Stored(&'a [String]),
}

/// Progress, handed to the caller while the run goes (the CLI prints it, so a job log shows it).
#[derive(Debug)]
pub enum PipelineEvent<'a> {
    /// An ingest is about to read its first PDF, under `pdf`; `read_ahead_jobs` sidecars run at
    /// once. Given once for a run, and not at all for one without a PDF.
    ReadingPdfs {
        pdf: &'a PdfPolicy,
        read_ahead_jobs: usize,
    },
    /// A reprocess run is about to start; `read_ahead_jobs` sidecars run ahead at once.
    ReprocessStarted {
        total: usize,
        read_ahead_jobs: usize,
    },
    /// One document of a reprocess run is about to be re-extracted.
    Reprocessing {
        position: usize,
        document: &'a SourceDocument,
    },
    /// One document of a reprocess run was re-extracted (or failed to be).
    Reprocessed(&'a ReprocessOutcome),
    /// The ingest stage finished; the stage rows follow.
    Ingested(&'a IngestOutcome),
    /// A stage row, as it is made.
    Stage(&'a StageReport),
}

/// Runs the pipeline on `source`. An error is returned only when the ingest stage itself cannot
/// run (a missing path, a store that cannot be read); every later failure is a row of the report.
pub async fn ingest_path(
    db: &DbInstance,
    db_path: Option<&Path>,
    source: IngestSource<'_>,
    policy: &EffectivePolicy,
    options: PipelineOptions,
    progress: &mut dyn FnMut(PipelineEvent<'_>),
) -> Result<PipelineReport> {
    let (ingest, documents, ingest_failures) = match source {
        IngestSource::Path(path) => ingest_fs_path(db, path, policy, progress).await?,
        IngestSource::Reprocess(docs) => reprocess(db, docs, policy, progress).await,
        IngestSource::Stored(ids) => {
            let (documents, failures) = admitted(db, ids)?;
            (IngestOutcome::Stored, documents, failures)
        }
    };
    let not_attempted = match (source, &ingest) {
        (IngestSource::Reprocess(docs), IngestOutcome::Reprocess(tried)) => {
            docs.len() - tried.len()
        }
        _ => 0,
    };
    progress(PipelineEvent::Ingested(&ingest));
    let mut rows = Vec::new();
    stages::run_after_ingest(db, db_path, &documents, options, &mut |row| {
        progress(PipelineEvent::Stage(&row));
        rows.push(row);
    });
    Ok(PipelineReport {
        options,
        ingest,
        documents,
        ingest_failures,
        not_attempted,
        stages: rows,
    })
}

type Ingested = (IngestOutcome, Vec<String>, Vec<String>);

async fn ingest_fs_path(
    db: &DbInstance,
    path: &Path,
    policy: &EffectivePolicy,
    progress: &mut dyn FnMut(PipelineEvent<'_>),
) -> Result<Ingested> {
    let pdf = &policy.docs.pdf;
    let mut reading_pdfs = |read_ahead_jobs| {
        progress(PipelineEvent::ReadingPdfs {
            pdf,
            read_ahead_jobs,
        })
    };
    if !path.exists() {
        bail!("Path does not exist: {}", path.display());
    }
    archon_docs::check_program_variables(path)?;
    if path.is_dir() {
        // A directory result carries counts, not ids: the run's documents are the ones that
        // became Ingested during it.
        archon_docs::schema::ensure_doc_schema(db)?;
        let before = ingested_ids(db)?;
        let result =
            archon_docs::ingest::ingest_directory_telling(db, path, policy, reading_pdfs).await?;
        let documents = ingested_ids(db)?.difference(&before).cloned().collect();
        let failures = result.errors.clone();
        return Ok((IngestOutcome::Directory(result), documents, failures));
    }
    if archon_docs::ingest::detect_media_type(path) == "application/pdf" {
        reading_pdfs(1);
    }
    let r = archon_docs::ingest::ingest_file_with_policy(db, path, policy).await?;
    let (documents, failures) = if r.pipeline_failed {
        let why = r.failure_line(&path.display().to_string());
        (Vec::new(), why.into_iter().collect())
    } else if r.was_new {
        (vec![r.document_id.clone()], Vec::new())
    } else {
        (Vec::new(), Vec::new())
    };
    Ok((IngestOutcome::File(r), documents, failures))
}

async fn reprocess(
    db: &DbInstance,
    docs: &[SourceDocument],
    policy: &EffectivePolicy,
    progress: &mut dyn FnMut(PipelineEvent<'_>),
) -> Ingested {
    // The next PDFs' sidecars run ahead, at most J at once; the store writes stay one document
    // at a time, in this order.
    let read_ahead = archon_docs::pdf_native_source::ReadAhead::start(
        docs.iter()
            .map(|d| {
                (
                    PathBuf::from(&d.source_path),
                    d.media_type == "application/pdf",
                )
            })
            .collect(),
        &policy.docs.pdf,
        archon_docs::pdf_native_source::read_ahead_jobs(),
    );
    progress(PipelineEvent::ReprocessStarted {
        total: docs.len(),
        read_ahead_jobs: read_ahead.as_ref().map_or(1, |r| r.jobs()),
    });
    let (mut outcomes, mut documents, mut failures) = (Vec::new(), Vec::new(), Vec::new());
    let native = archon_docs::pdf_native_source::NativeRouteCheck::default();
    for (position, doc) in docs.iter().enumerate() {
        if let Some(r) = &read_ahead {
            r.advance(position);
        }
        progress(PipelineEvent::Reprocessing {
            position,
            document: doc,
        });
        let result = archon_docs::reprocess::reprocess_document_in_run(
            db,
            &doc.document_id,
            policy,
            &native,
        )
        .await;
        // A fault of the run would fail every later document too: they stay as they are.
        let stopped = matches!(&result, Err(e) if e.error.stops_a_reprocess());
        let outcome = ReprocessOutcome::new(doc, result);
        match outcome.failure() {
            Some(failure) => failures.push(failure),
            None => documents.push(doc.document_id.clone()),
        }
        progress(PipelineEvent::Reprocessed(&outcome));
        outcomes.push(outcome);
        if stopped {
            break;
        }
    }
    drop(read_ahead);
    (IngestOutcome::Reprocess(outcomes), documents, failures)
}

/// The ids among `ids` that are Ingested, and a named failure for each that is not.
fn admitted(db: &DbInstance, ids: &[String]) -> Result<(Vec<String>, Vec<String>)> {
    let (mut documents, mut failures) = (Vec::new(), Vec::new());
    for id in ids {
        match archon_docs::store::get_doc_source(db, id)? {
            Some(doc) if doc.status == DocumentStatus::Ingested => documents.push(id.clone()),
            Some(doc) => failures.push(format!(
                "{id}: status {:?}, not Ingested; the stages after ingest need an Ingested document",
                doc.status
            )),
            None => failures.push(format!("{id}: not in the store")),
        }
    }
    Ok((documents, failures))
}

fn ingested_ids(db: &DbInstance) -> Result<BTreeSet<String>> {
    Ok(archon_docs::store::list_doc_sources(db)?
        .into_iter()
        .filter(|d| d.status == DocumentStatus::Ingested)
        .map(|d| d.document_id)
        .collect())
}
