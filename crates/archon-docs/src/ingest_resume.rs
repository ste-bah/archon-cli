//! The steps every ingest path shares, so that a file and a fetched source go by the same rules:
//! whether the content is processed or is another document's, and what it takes to be Ingested.
use cozo::DbInstance;
use tracing::info;

use crate::errors::DocsError;
use crate::ingest::{IngestFileResult, PipelineOutcome, is_image_media_type};
use crate::models::{DocumentStatus, SourceDocument};
use crate::store;

/// Where the claim of one ingest lives. A document left Failed is claimed from a slot of its own,
/// because the reservation has borrowed the first.
pub(crate) struct ClaimSlots {
    reservation: store::ClaimSlot,
    retry: store::ClaimSlot,
}

impl ClaimSlots {
    pub(crate) fn for_content(db: &DbInstance, content_hash: &str) -> Result<Self, DocsError> {
        let slot = || store::ClaimSlot::for_content(db, content_hash).map_err(DocsError::storage);
        Ok(Self {
            reservation: slot()?,
            retry: slot()?,
        })
    }
}

/// What an ingest does with the content it was given.
pub(crate) enum Registration<'a> {
    /// Process it as `document_id`, which the claim owns until the final status is stored.
    Process {
        document_id: String,
        claim: store::IngestClaim<'a>,
        /// The document was Failed, and is processed again in place.
        retried_failed: bool,
    },
    /// This other document already holds the content, finished or in a live ingest.
    Duplicate(String),
}

/// Registers `doc` by its content hash. Content that is not stored yet is processed as `doc`; that
/// of an interrupted ingest, and that of a document left Failed, under the id it has, with the rows
/// of the earlier ingest removed first.
pub(crate) fn register<'a>(
    db: &DbInstance,
    doc: &SourceDocument,
    slots: &'a mut ClaimSlots,
) -> Result<Registration<'a>, DocsError> {
    let ClaimSlots { reservation, retry } = slots;
    let reserved =
        store::reserve_doc_source_by_hash(db, doc, reservation).map_err(DocsError::storage)?;
    let existing = match reserved {
        store::HashReservation::Registered(claim) => {
            return Ok(Registration::Process {
                document_id: doc.document_id.clone(),
                claim,
                retried_failed: false,
            });
        }
        store::HashReservation::Resume(existing, claim) => {
            resume_registration(db, &existing, &doc.source_path)?;
            return Ok(Registration::Process {
                document_id: existing.document_id,
                claim,
                retried_failed: false,
            });
        }
        store::HashReservation::Duplicate(existing) => existing,
    };
    if existing.status == DocumentStatus::Failed {
        let claim = store::claim_for_reprocess(db, &existing.document_id, retry)
            .map_err(DocsError::storage)?;
        // Another run may have finished it between the reservation and the claim.
        let now = store::get_doc_source(db, &existing.document_id).map_err(DocsError::storage)?;
        if now.is_some_and(|d| d.status == DocumentStatus::Failed) {
            resume_registration(db, &existing, &doc.source_path)?;
            return Ok(Registration::Process {
                document_id: existing.document_id,
                claim,
                retried_failed: true,
            });
        }
    }
    info!(
        source = %doc.source_path,
        hash = %doc.content_hash,
        existing = %existing.document_id,
        "Skipping duplicate document"
    );
    Ok(Registration::Duplicate(existing.document_id))
}

/// The warning of a document that was processed again in place.
pub(crate) fn retried_note(document_id: &str) -> String {
    format!("document {document_id} was Failed; processed again in place")
}

/// What stands between extracted text and the status Ingested, for every source: the sentence
/// layer is stored (Ingested means that it is there and matches the text), then the admissibility
/// gate refuses a damaged extraction (ligature dropout, no chunks, text without its boxes). Returns
/// the reason on one line when the gate refuses it, each failure also a warning of `outcome`; with a
/// reason the document is to be Failed.
///
/// An error is a fault in building the layer, a pure function of the text just stored: the caller
/// passes it on and releases its claim, so the next run takes the document up again.
pub(crate) fn admit(
    db: &DbInstance,
    document_id: &str,
    media_type: &str,
    outcome: &mut PipelineOutcome,
) -> Result<Option<String>, DocsError> {
    let s = crate::sentence_index::rebuild_document(db, document_id)?;
    outcome.warnings.push(format!(
        "sentence layer: {} sentences ({} bbox, {} page) across {} chunks",
        s.sentences, s.with_bbox, s.with_page, s.chunks
    ));
    let adm = crate::admissibility::check_document(
        db,
        document_id,
        !is_image_media_type(media_type),
        // Boxes are asked only of a PDF that fell back to text-only chunking: a source that has
        // none (plain text, a policy without an extractor) is not refused for it.
        outcome.pdf_bbox_fallback,
    )?;
    outcome.warnings.extend(adm.warnings);
    for failure in &adm.failures {
        outcome.warnings.push(format!("ADMISSIBILITY: {failure}"));
    }
    if !adm.failures.is_empty() {
        info!(
            document_id,
            failures = adm.failures.len(),
            "admissibility gate failed; the document is to be Failed"
        );
    }
    Ok((!adm.failures.is_empty()).then(|| one_line(&adm.failures.join("; "))))
}

/// A reason as the run's report prints it: without line breaks.
pub(crate) fn one_line(reason: &str) -> String {
    reason.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The result for content another document already owns.
pub(crate) fn duplicate_result(document_id: String) -> IngestFileResult {
    IngestFileResult {
        document_id,
        was_new: false,
        ocr_skipped: false,
        pipeline_failed: false,
        failure: None,
        warnings: Vec::new(),
        image_embeddings_stored: 0,
        vlm_descriptions: 0,
        pdf_embedded_images_extracted: 0,
        pdf_embedded_images_skipped_filter: 0,
        pdf_image_ocr_runs: 0,
        pdf_image_vlm_failures: 0,
        pdf_image_ocr_failures: 0,
        pdf_pages_rendered: 0,
        pdf_coord: None,
    }
}

/// Prepare an interrupted registration to be finished in place: the rows its
/// earlier ingest wrote before it stopped are removed, the registration stays.
fn resume_registration(
    db: &DbInstance,
    existing: &SourceDocument,
    source: &str,
) -> Result<(), DocsError> {
    info!(
        document_id = %existing.document_id,
        source,
        status = ?existing.status,
        "Resuming a registration whose earlier ingest stopped before its final status"
    );
    crate::reprocess::clear_generated_evidence(db, &existing.document_id)?;
    Ok(())
}
