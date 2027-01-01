//! What one [`super::ingest_path`] call did: the ingest outcome, then one row per stage (and per
//! document for the per-document stages). The rows are the run's record: the CLI prints them as
//! they arrive, so `/api/ingest/run` (which runs the CLI) shows them in the job's log.

use std::fmt;

use archon_docs::errors::DocsError;
use archon_docs::ingest::IngestFileResult;
use archon_docs::ingest::IngestResult;
use archon_docs::models::SourceDocument;
use archon_docs::reprocess::{ReprocessDocumentResult, ReprocessError};

use super::PipelineOptions;

/// The pipeline's stages after ingest, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Semantic indexing of the run's chunks.
    Index,
    /// The completion audit: every chunk of the run's documents is indexed.
    Audit,
    /// The vector snapshot rebuilt from the indexed vectors (`docs vector-compact`).
    Compact,
    /// `doc_paragraphs`, first pass.
    Paragraphs,
    /// The per-block font sizes the heading rule reads (`doc_chunk_block_sizes`).
    BlockSizes,
    /// `doc_paragraphs` again, now that the block sizes are known (the heading rule).
    Headings,
    /// `doc_elements`: tables and figures with their captions.
    Elements,
}

impl Stage {
    /// Every stage, in run order.
    pub const ALL: [Stage; 7] = [
        Stage::Index,
        Stage::Audit,
        Stage::Compact,
        Stage::Paragraphs,
        Stage::BlockSizes,
        Stage::Headings,
        Stage::Elements,
    ];

    /// The four layer stages, which run per document after the index.
    pub const LAYERS: [Stage; 4] = [
        Stage::Paragraphs,
        Stage::BlockSizes,
        Stage::Headings,
        Stage::Elements,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Index => "index",
            Stage::Audit => "audit",
            Stage::Compact => "vector-compact",
            Stage::Paragraphs => "paragraphs",
            Stage::BlockSizes => "block-sizes",
            Stage::Headings => "paragraphs (heading rule)",
            Stage::Elements => "elements",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How a stage ended. `Skipped` always carries the reason; nothing is skipped without one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageStatus {
    Done(String),
    Skipped(String),
    Failed(String),
}

/// One stage, for one document (`document_id` set) or for the whole run (`None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageReport {
    pub stage: Stage,
    pub document_id: Option<String>,
    pub status: StageStatus,
}

impl fmt::Display for StageReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scope = self.document_id.as_deref().unwrap_or("run");
        let (word, detail) = match &self.status {
            StageStatus::Done(d) => ("done", d),
            StageStatus::Skipped(d) => ("skipped", d),
            StageStatus::Failed(d) => ("FAILED", d),
        };
        write!(f, "Pipeline {} [{scope}]: {word}: {detail}", self.stage)
    }
}

/// How one document of a reprocess run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReprocessEnd {
    /// Read again: the new evidence is in the place of the earlier one.
    Reprocessed,
    /// Not read again, and its earlier evidence is gone.
    Failed,
    /// Not read again, and nothing of it was changed.
    LeftAsItWas,
}

/// One document of a reprocess run and what its re-extraction returned.
#[derive(Debug)]
pub struct ReprocessOutcome {
    pub document_id: String,
    pub source_path: String,
    pub result: Result<ReprocessDocumentResult, DocsError>,
    pub end: ReprocessEnd,
}

impl ReprocessOutcome {
    pub(super) fn new(
        document: &SourceDocument,
        result: Result<ReprocessDocumentResult, ReprocessError>,
    ) -> Self {
        let end = match &result {
            Ok(done) if !done.ingest.pipeline_failed => ReprocessEnd::Reprocessed,
            Err(failed) if !failed.evidence_gone => ReprocessEnd::LeftAsItWas,
            _ => ReprocessEnd::Failed,
        };
        Self {
            document_id: document.document_id.clone(),
            source_path: document.source_path.clone(),
            result: result.map_err(|failed| failed.error),
            end,
        }
    }

    /// The document and why it was not reprocessed; `None` when it was.
    pub fn failure(&self) -> Option<String> {
        match &self.result {
            Err(error) => Some(format!("{}: {error}", self.document_id)),
            Ok(done) => done.ingest.failure_line(&self.source_path),
        }
    }
}

/// What the ingest stage did, in the shape of the ingest it ran.
#[derive(Debug)]
pub enum IngestOutcome {
    File(IngestFileResult),
    Directory(IngestResult),
    Reprocess(Vec<ReprocessOutcome>),
    /// The caller stored the documents itself (a fetched URL); the pipeline began at the index.
    Stored,
}

/// The whole run.
#[derive(Debug)]
pub struct PipelineReport {
    pub options: PipelineOptions,
    pub ingest: IngestOutcome,
    /// The documents the stages after ingest ran on (this run's Ingested documents).
    pub documents: Vec<String>,
    /// Documents the ingest stage did not admit, by name, with the reason.
    pub ingest_failures: Vec<String>,
    /// Documents of a reprocess run left as they were because a fault of the run
    /// (`DocsError::stops_the_run`) stopped it before them.
    pub not_attempted: usize,
    pub stages: Vec<StageReport>,
}

impl PipelineReport {
    /// Every stage that failed after ingest, named by stage and document.
    pub fn stage_failures(&self) -> Vec<String> {
        self.stages
            .iter()
            .filter_map(|s| match &s.status {
                StageStatus::Failed(why) => Some(format!(
                    "{} [{}]: {why}",
                    s.stage,
                    s.document_id.as_deref().unwrap_or("run")
                )),
                _ => None,
            })
            .collect()
    }

    /// The rows of one stage.
    pub fn stage(&self, stage: Stage) -> impl Iterator<Item = &StageReport> {
        self.stages.iter().filter(move |s| s.stage == stage)
    }

    /// The row of one stage for one document, if the stage reported one for it.
    pub fn stage_for(&self, stage: Stage, document_id: &str) -> Option<&StageReport> {
        self.stages
            .iter()
            .find(|s| s.stage == stage && s.document_id.as_deref() == Some(document_id))
    }

    /// The documents of a reprocess run that ended as `end`; empty for any other run.
    pub fn reprocess_ended(&self, end: ReprocessEnd) -> Vec<&ReprocessOutcome> {
        match &self.ingest {
            IngestOutcome::Reprocess(all) => all.iter().filter(|o| o.end == end).collect(),
            _ => Vec::new(),
        }
    }

    /// One closing line: what ran, what was deferred, how many failures. A reprocess counts its
    /// documents by how they ended, and claims no stage when none was read again.
    pub fn summary(&self) -> String {
        let docs = match &self.ingest {
            IngestOutcome::Reprocess(_) => self.reprocess_counts(),
            _ => format!("{} document(s)", self.documents.len()),
        };
        if matches!(self.ingest, IngestOutcome::Reprocess(_)) && self.documents.is_empty() {
            return format!("Pipeline: {docs}; no stage ran");
        }
        let failed = self.stage_failures().len();
        let mode = match (self.options.defer_index, self.options.defer_layers) {
            (true, _) => "index and layers deferred (--defer-index)",
            (false, true) => "indexed; layers deferred (--defer-layers)",
            (false, false) => "indexed, compacted, layers built",
        };
        format!("Pipeline: {docs}; {mode}; {failed} stage failure(s)")
    }

    fn reprocess_counts(&self) -> String {
        let count = |end| self.reprocess_ended(end).len();
        let failed = match count(ReprocessEnd::Failed) {
            0 => "0 failed".to_string(),
            failed => format!("{failed} failed (earlier evidence gone)"),
        };
        let mut counts = format!(
            "{} document(s) reprocessed, {failed}, {} left as they were",
            count(ReprocessEnd::Reprocessed),
            count(ReprocessEnd::LeftAsItWas)
        );
        if self.not_attempted > 0 {
            counts.push_str(&format!(", {} not attempted", self.not_attempted));
        }
        counts
    }
}
