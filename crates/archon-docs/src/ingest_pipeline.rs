//! The per-document ingest pipeline: OCR → page records → chunking →
//! provenance, shared by single-file ingest and reprocessing. A child module
//! of `ingest` (re-exported there as `run_ingest_pipeline_with_bytes`).

use cozo::DbInstance;

use super::{PipelineOutcome, is_image_media_type, media_type};
use crate::chunking::{build_chunk_artifacts, chunk_with_page_anchors};
use crate::embed;
use crate::errors::DocsError;
use crate::hash::{sha256_hex, sha256_str};
use crate::ingest_multimodal::{apply_vlm_description, store_image_embedding_if_supported};
use crate::models::{ArtifactRecord, OcrRun, OcrStatus, PageArtifact};
use crate::ocr::local::LocalOcrProvider;
use crate::ocr::provider::{self as ocr_provider, OcrProvider, OcrRequest};
use crate::provenance::build_doc_lineage_edges;
use crate::retrieval;
use crate::store;

/// Run the full OCR → page records → chunking → provenance pipeline
/// for a single document. All inserts go through the Cozo `db`.
pub(crate) async fn run_ingest_pipeline_with_bytes(
    db: &DbInstance,
    document_id: &str,
    file_path: &str,
    media_type: &str,
    content_bytes: &[u8],
    policy: &archon_policy::EffectivePolicy,
) -> Result<PipelineOutcome, DocsError> {
    let local_provider = LocalOcrProvider;
    let configured_provider = ocr_provider::get_provider();
    let provider: &dyn OcrProvider = configured_provider.as_deref().unwrap_or(&local_provider);
    let ocr_run_id = format!("ocr-{}", uuid::Uuid::new_v4());
    let mut outcome = PipelineOutcome::default();

    // 1. Create OCR run (Running)
    let ocr_run = OcrRun {
        ocr_run_id: ocr_run_id.clone(),
        document_id: document_id.to_string(),
        provider: provider.name().to_string(),
        mode: media_type.to_string(),
        status: OcrStatus::Running,
        started_at: chrono::Utc::now().to_rfc3339(),
        completed_at: None,
        duration_ms: None,
    };
    store::insert_ocr_run(db, &ocr_run).map_err(DocsError::storage)?;

    if media_type == "application/pdf" {
        return crate::ingest_pdf::run_pdf_ingest_pipeline(
            db,
            document_id,
            file_path,
            &ocr_run_id,
            policy,
        )
        .await;
    }

    // 2. Extract text. Spreadsheets render natively (calamine → Markdown
    // tables, one page per sheet) and then reuse the text pipeline below;
    // everything else goes through the OCR provider.
    let mut image_ocr_failed = false;
    let extract_result = if media_type::is_spreadsheet_media_type(media_type) {
        match crate::ingest_spreadsheet::extract_spreadsheet(media_type, content_bytes) {
            Ok(result) => result,
            Err(e) => {
                let _ = store::update_ocr_run_completion(
                    db,
                    &ocr_run_id,
                    &OcrStatus::Failed,
                    &chrono::Utc::now().to_rfc3339(),
                    0,
                );
                return Err(e);
            }
        }
    } else {
        let request = OcrRequest {
            file_path: file_path.to_string(),
            document_id: document_id.to_string(),
            ocr_run_id: ocr_run_id.clone(),
            page_range: None,
            language_hint: None,
        };

        match provider.extract(request).await {
            Ok(result) => result,
            Err(e) => {
                // Mark OCR run as Failed
                let _ = store::update_ocr_run_completion(
                    db,
                    &ocr_run_id,
                    &OcrStatus::Failed,
                    &chrono::Utc::now().to_rfc3339(),
                    0,
                );
                // For IMAGES, OCR is best-effort — the CLIP visual embedding is the primary
                // value (e.g. game frames carry little/no text), so a failed OCR must NOT abort
                // the document. Proceed with empty text + a single page so the image still gets
                // embedded and stored. For all other media, propagate the failure.
                if is_image_media_type(media_type) {
                    image_ocr_failed = true;
                    outcome.warnings.push(format!(
                        "image OCR failed (continuing to image embedding): {e}"
                    ));
                    crate::ocr::provider::OcrExtractResult {
                        full_text: String::new(),
                        page_count: 1,
                        page_offsets: vec![crate::models::PageOffset {
                            page: 1,
                            char_start: 0,
                            char_end: 0,
                        }],
                        processing_duration_ms: 0,
                        quality: None,
                    }
                } else {
                    return Err(e);
                }
            }
        }
    };

    // Update OCR run to Completed — UNLESS image OCR failed above. In that case the run is
    // already (correctly) recorded as Failed; the document still proceeds to image embedding,
    // but the OCR run's provenance status must not be relabeled Completed.
    if !image_ocr_failed {
        let completed_at = chrono::Utc::now().to_rfc3339();
        store::update_ocr_run_completion(
            db,
            &ocr_run_id,
            &OcrStatus::Completed,
            &completed_at,
            extract_result.processing_duration_ms,
        )
        .map_err(DocsError::storage)?;
    }

    let full_text = extract_result.full_text;
    let page_offsets = extract_result.page_offsets;

    // 3. Create page records from page_offsets
    let mut page_ids: Vec<String> = Vec::new();
    for po in &page_offsets {
        let page_id = format!("page-{}-{}", document_id, po.page);
        let page_text = &full_text[po.char_start..po.char_end];
        let page = PageArtifact {
            page_id: page_id.clone(),
            document_id: document_id.to_string(),
            page_number: po.page,
            text_hash: Some(sha256_str(page_text)),
            image_hash: if is_image_media_type(media_type) {
                Some(sha256_hex(content_bytes))
            } else {
                None
            },
            width: None,
            height: None,
            provenance_record_id: String::new(),
        };
        store::insert_page(db, &page).map_err(DocsError::storage)?;
        page_ids.push(page_id);
    }

    // 4. Create OCR-result artifact for provenance chain
    let ocr_artifact_id = format!("ocr-result-{}", ocr_run_id);
    let ocr_artifact = ArtifactRecord {
        artifact_id: ocr_artifact_id.clone(),
        document_id: document_id.to_string(),
        artifact_type: "ocr_text".to_string(),
        content_hash: sha256_str(&full_text),
        created_at: chrono::Utc::now().to_rfc3339(),
        provenance_record_id: String::new(),
    };
    store::insert_artifact(db, &ocr_artifact).map_err(DocsError::storage)?;

    // 5. Chunk text with page anchors
    let page_chunks = chunk_with_page_anchors(&full_text, &page_offsets);

    // 6. Build chunk artifacts keyed to the OCR-result artifact
    let chunk_artifacts = build_chunk_artifacts(document_id, &ocr_artifact_id, &page_chunks);
    for chunk in &chunk_artifacts {
        store::insert_chunk(db, chunk).map_err(DocsError::storage)?;
    }

    // 7. Build and store provenance edges (chunk→page, artifact→document)
    let edges = build_doc_lineage_edges(document_id, &ocr_artifact_id, &chunk_artifacts, &page_ids);
    for edge in &edges {
        store::insert_provenance_edge(db, edge).map_err(DocsError::storage)?;
    }

    if is_image_media_type(media_type) {
        apply_vlm_description(
            db,
            document_id,
            content_bytes,
            policy,
            &page_ids,
            &mut outcome,
        )
        .await?;
    }

    // 8. Eager indexing: embed and store vectors if a provider is configured.
    if let Some(_provider) = embed::get_provider() {
        for chunk in &chunk_artifacts {
            if let Err(e) = retrieval::index_chunk(db, chunk) {
                tracing::warn!(
                    chunk_id = %chunk.chunk_id,
                    error = %e,
                    "failed to index chunk during ingest"
                );
            }
        }
    } else {
        tracing::info!("no embedding provider configured; skipping eager indexing during ingest");
    }

    if is_image_media_type(media_type) {
        store_image_embedding_if_supported(
            db,
            &page_ids,
            content_bytes,
            outcome.vlm_descriptions > 0,
            &mut outcome,
        );
    }

    Ok(outcome)
}
