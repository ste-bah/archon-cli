//! Document ingestion engine.
//!
//! File-type detection, direct text/Markdown ingest, directory walking,
//! duplicate detection by content hash, and the full OCR → chunk →
//! page → provenance pipeline (Phase 1).
//!
//! Implements REQ-DOCS-001, REQ-DOCS-002, REQ-DOCS-004.

use std::fs;
use std::path::Path;

use cozo::DbInstance;
use tracing::info;

use crate::errors::DocsError;
use crate::hash::sha256_hex;
use crate::ingest_resume::Registration;
use crate::models::{DocumentStatus, ProcessingJob, SourceDocument};
use crate::schema::ensure_doc_schema;
use crate::store;

pub use crate::ingest_directory::{
    IngestResult, ingest_directory, ingest_directory_telling, ingest_directory_with_policy,
};

/// Result of a single-file ingest.
#[derive(Clone, Debug)]
pub struct IngestFileResult {
    pub document_id: String,
    pub was_new: bool,
    pub ocr_skipped: bool,
    pub pipeline_failed: bool,
    /// Why the document is Failed, on one line; `None` unless `pipeline_failed`.
    pub failure: Option<String>,
    pub warnings: Vec<String>,
    pub image_embeddings_stored: usize,
    pub vlm_descriptions: usize,
    pub pdf_embedded_images_extracted: usize,
    pub pdf_embedded_images_skipped_filter: usize,
    pub pdf_image_ocr_runs: usize,
    pub pdf_image_vlm_failures: usize,
    pub pdf_image_ocr_failures: usize,
    pub pdf_pages_rendered: usize,
    /// For a PDF through the token-aware chunker: which coordinate space the chunks got —
    /// `COORD_MARKER` (real per-block bboxes) or `COORD_NONE` (bbox-less text fallback). `None`
    /// when no coord was assigned (non-PDF, page_anchor chunker, or skipped). Drives the
    /// end-of-run COORD integrity summary so a silent degradation to text fallback is visible.
    pub pdf_coord: Option<&'static str>,
}

impl IngestFileResult {
    /// For a document that failed: its source, its id and the reason, on one line.
    pub fn failure_line(&self, source: &str) -> Option<String> {
        let why = self.failure.as_deref()?;
        Some(format!("{source}: {} is Failed: {why}", self.document_id))
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PipelineOutcome {
    pub(crate) warnings: Vec<String>,
    pub(crate) image_embeddings_stored: usize,
    pub(crate) vlm_descriptions: usize,
    pub(crate) pdf_embedded_images_extracted: usize,
    pub(crate) pdf_embedded_images_skipped_filter: usize,
    pub(crate) pdf_image_ocr_runs: usize,
    pub(crate) pdf_image_vlm_failures: usize,
    pub(crate) pdf_image_ocr_failures: usize,
    pub(crate) pdf_pages_rendered: usize,
    /// Coordinate space the PDF's chunks landed in (`COORD_MARKER`/`COORD_NONE`); see
    /// `IngestFileResult::pdf_coord`.
    pub(crate) pdf_coord: Option<&'static str>,
    /// True when a coordinate extractor (Marker, or the native sidecar for one document) failed
    /// and the PDF fell back to text-only chunking (no bboxes). Drives the admissibility spatial
    /// gate: a PDF in this state has chunks but zero spatial rows and must not be admitted
    /// silently as Ingested. The field is named for the bboxes it lost, not for Marker, since the
    /// native fallback sets it too.
    pub(crate) pdf_bbox_fallback: bool,
}

#[path = "ingest_media_type.rs"]
mod media_type;
pub use media_type::{detect_media_type, is_supported_media_type, is_video_path};
pub(crate) use media_type::{is_image_media_type, is_ocr_runnable};

#[path = "ingest_pipeline.rs"]
mod pipeline;
pub(crate) use pipeline::run_ingest_pipeline_with_bytes;
// The test modules below read these through `use super::*`; they were in scope
// here while the pipeline lived in this file.
#[cfg(test)]
use crate::{
    models::OcrStatus,
    ocr::provider::{OcrProvider, OcrRequest},
};

/// page + provenance pipeline, update status to Ingested.
pub async fn ingest_file(db: &DbInstance, path: &Path) -> Result<IngestFileResult, DocsError> {
    ingest_file_with_policy(db, path, &archon_policy::EffectivePolicy::default()).await
}

/// Ingest a single file with an explicit policy. The policy gates optional
/// multimodal enrichment such as VLM descriptions.
pub async fn ingest_file_with_policy(
    db: &DbInstance,
    path: &Path,
    policy: &archon_policy::EffectivePolicy,
) -> Result<IngestFileResult, DocsError> {
    ensure_doc_schema(db).map_err(DocsError::storage)?;

    let source_path = path.to_string_lossy().to_string();
    let media_type = detect_media_type(path);

    if !is_supported_media_type(media_type) {
        return Err(DocsError::UnsupportedMediaType {
            media_type: media_type.to_string(),
        });
    }
    crate::tool_path::check_variables(media_type)?;

    // Read and hash file content
    let content_bytes = fs::read(path).map_err(|e| DocsError::OcrFile {
        path: source_path.clone(),
        message: e.to_string(),
    })?;

    let content_hash = sha256_hex(&content_bytes);

    // Claim the content hash. Registering the document is part of the same
    // reservation, so a concurrent ingest of identical bytes deduplicates
    // against it rather than minting a second document for the same hash.
    let document_id = format!("doc-{}", uuid::Uuid::new_v4());
    let now = chrono::Utc::now().to_rfc3339();

    let doc = SourceDocument {
        document_id: document_id.clone(),
        source_path: source_path.clone(),
        media_type: media_type.to_string(),
        content_hash: content_hash.clone(),
        discovered_at: now.clone(),
        status: DocumentStatus::Discovered,
    };

    let mut slots = crate::ingest_resume::ClaimSlots::for_content(db, &content_hash)?;
    let (document_id, claim, retried_failed) =
        match crate::ingest_resume::register(db, &doc, &mut slots)? {
            Registration::Process {
                document_id,
                claim,
                retried_failed,
            } => (document_id, claim, retried_failed),
            Registration::Duplicate(existing) => {
                return Ok(crate::ingest_resume::duplicate_result(existing));
            }
        };

    // Create processing job
    let job = ProcessingJob {
        job_id: format!("job-{}", uuid::Uuid::new_v4()),
        document_id: document_id.clone(),
        job_type: "ingest".to_string(),
        status: "pending".to_string(),
        started_at: now,
        completed_at: None,
        error_message: None,
    };
    store::insert_processing_job(db, &job).map_err(DocsError::storage)?;

    // ── OCR → chunk → page → provenance pipeline ──────────────────
    let mut ocr_skipped = false;
    let mut failure = None;
    let mut outcome = PipelineOutcome::default();
    if is_ocr_runnable(media_type) {
        // Transition to Ingesting before starting the pipeline
        store::update_doc_status(db, &document_id, &DocumentStatus::Ingesting)
            .map_err(DocsError::storage)?;

        match run_ingest_pipeline_with_bytes(
            db,
            &document_id,
            &source_path,
            media_type,
            &content_bytes,
            policy,
        )
        .await
        {
            Ok(pipeline_outcome) => {
                outcome = pipeline_outcome;
                failure = crate::ingest_resume::admit(db, &document_id, media_type, &mut outcome)?;
                let status = if failure.is_some() {
                    DocumentStatus::Failed
                } else {
                    DocumentStatus::Ingested
                };
                store::finish_claimed_ingest(db, &document_id, &status, claim)
                    .map_err(DocsError::storage)?;
            }
            // The claim is released, not completed: the next run resumes it.
            Err(e @ DocsError::StoreBusy(_)) => return Err(e),
            Err(e) => {
                failure = Some(crate::ingest_resume::one_line(&e.to_string()));
                outcome.warnings.push(format!("OCR pipeline failed: {e}"));
                store::finish_claimed_ingest(db, &document_id, &DocumentStatus::Failed, claim)
                    .map_err(DocsError::storage)?;
                info!(
                    document_id = %document_id,
                    error = %e,
                    "OCR pipeline failed; document set to Failed"
                );
                // A fault of the run (a missing environment, an equations folder that is not
                // there) would fail every document after this one: the document is Failed and the
                // ingest stops with the error, which names the way out.
                if e.stops_the_run() {
                    return Err(e);
                }
                // Otherwise don't fail the ingest — document is registered, pipeline can be retried
            }
        }
    } else {
        ocr_skipped = true;
        tracing::warn!(
            document_id = %document_id,
            path = %source_path,
            media_type = %media_type,
            "OCR pipeline skipped for supported non-OCR media"
        );
        store::finish_claimed_ingest(db, &document_id, &DocumentStatus::Ingested, claim)
            .map_err(DocsError::storage)?;
    }

    if retried_failed {
        let note = crate::ingest_resume::retried_note(&document_id);
        outcome.warnings.insert(0, note);
    }
    Ok(IngestFileResult {
        document_id,
        was_new: true,
        ocr_skipped,
        pipeline_failed: failure.is_some(),
        failure,
        warnings: outcome.warnings,
        image_embeddings_stored: outcome.image_embeddings_stored,
        vlm_descriptions: outcome.vlm_descriptions,
        pdf_embedded_images_extracted: outcome.pdf_embedded_images_extracted,
        pdf_embedded_images_skipped_filter: outcome.pdf_embedded_images_skipped_filter,
        pdf_image_ocr_runs: outcome.pdf_image_ocr_runs,
        pdf_image_vlm_failures: outcome.pdf_image_vlm_failures,
        pdf_image_ocr_failures: outcome.pdf_image_ocr_failures,
        pdf_pages_rendered: outcome.pdf_pages_rendered,
        pdf_coord: outcome.pdf_coord,
    })
}

#[cfg(test)]
#[path = "ingest_embedding_tests.rs"]
mod embedding_tests;
#[cfg(test)]
#[path = "ingest_multimodal_tests.rs"]
mod multimodal_tests;
#[cfg(test)]
#[path = "ingest_pdf_ingest_tests.rs"]
mod pdf_ingest_tests;
#[cfg(test)]
#[path = "ingest_pdf_native_tests.rs"]
mod pdf_native_ingest_tests;
#[cfg(test)]
#[path = "ingest_spreadsheet_tests.rs"]
mod spreadsheet_tests;
#[cfg(test)]
#[path = "ingest_test_support.rs"]
mod test_support;
#[cfg(test)]
#[path = "ingest_tests.rs"]
pub(crate) mod tests;
