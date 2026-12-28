use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::errors::{COZO_RELATION_NOT_FOUND, DocsError};
use crate::hash::sha256_hex;
use crate::ingest::{IngestFileResult, run_ingest_pipeline_with_bytes};
use crate::models::{DocumentStatus, ProcessingJob};
use crate::pdf_native_source::NativeRouteCheck;
use crate::schema::ensure_doc_schema;
use crate::store;

#[derive(Clone, Debug, Default)]
pub struct ClearedEvidence {
    pub chunks: usize,
    pub pages: usize,
    pub artifacts: usize,
    pub image_descriptions: usize,
}

#[derive(Clone, Debug)]
pub struct ReprocessDocumentResult {
    pub ingest: IngestFileResult,
    pub source_path: String,
    pub cleared: ClearedEvidence,
}

pub async fn reprocess_document_with_policy(
    db: &DbInstance,
    document_id: &str,
    policy: &archon_policy::EffectivePolicy,
) -> Result<ReprocessDocumentResult, DocsError> {
    reprocess_document_in_run(db, document_id, policy, &NativeRouteCheck::default())
        .await
        .map_err(|failed| failed.error)
}

/// Why a document was not reprocessed, and what that cost it.
#[derive(Debug)]
pub struct ReprocessError {
    pub error: DocsError,
    /// The document's earlier evidence is gone, or a part of it. When false, nothing of the
    /// document was changed.
    pub evidence_gone: bool,
}

/// [`reprocess_document_with_policy`] for one document of a run over several: `native` is the
/// run's, so the interpreter and the script of the native route are tried once for all of them.
pub async fn reprocess_document_in_run(
    db: &DbInstance,
    document_id: &str,
    policy: &archon_policy::EffectivePolicy,
    native: &NativeRouteCheck,
) -> Result<ReprocessDocumentResult, ReprocessError> {
    let mut evidence_gone = false;
    reprocess_document(db, document_id, policy, native, &mut evidence_gone)
        .await
        .map_err(|error| ReprocessError {
            error,
            evidence_gone,
        })
}

/// `evidence_gone` is set as soon as a row of the document may be removed.
async fn reprocess_document(
    db: &DbInstance,
    document_id: &str,
    policy: &archon_policy::EffectivePolicy,
    native: &NativeRouteCheck,
    evidence_gone: &mut bool,
) -> Result<ReprocessDocumentResult, DocsError> {
    ensure_doc_schema(db).map_err(storage)?;
    let doc = store::get_doc_source(db, document_id)
        .map_err(storage)?
        .ok_or_else(|| DocsError::Validation {
            message: format!("document not found: {document_id}"),
        })?;
    let path = Path::new(&doc.source_path);
    if !path.exists() {
        return Err(DocsError::OcrFile {
            path: doc.source_path.clone(),
            message: "source file no longer exists; cannot reprocess in place".into(),
        });
    }
    let content_bytes = fs::read(path).map_err(|e| DocsError::OcrFile {
        path: doc.source_path.clone(),
        message: e.to_string(),
    })?;
    let current_hash = sha256_hex(&content_bytes);
    if current_hash != doc.content_hash {
        return Err(DocsError::Validation {
            message: format!(
                "source file content changed for {}; ingest it as a new document instead",
                doc.source_path
            ),
        });
    }

    crate::tool_path::check_variables(&doc.media_type)?;
    native.before_clearing(&doc, &policy.docs.pdf).await?;

    // Own the document's ingest claim, so no other run resumes it meanwhile.
    let mut claim_slot =
        store::ClaimSlot::for_content(db, &doc.content_hash).map_err(DocsError::storage)?;
    let claim =
        store::claim_for_reprocess(db, document_id, &mut claim_slot).map_err(DocsError::storage)?;
    let cleared = count_evidence(db, document_id)?;
    remove_vectors(db, document_id)?;
    *evidence_gone = true;
    remove_rows(db, document_id)?;
    store::update_doc_status(db, document_id, &DocumentStatus::Ingesting).map_err(storage)?;
    let job_id = insert_reprocess_job(db, document_id, "running", None)?;

    // The pipeline's error, if it failed; the terminal status and the claim are settled once,
    // below, after the gate.
    let (mut outcome, pipeline_error) = match run_ingest_pipeline_with_bytes(
        db,
        document_id,
        &doc.source_path,
        &doc.media_type,
        &content_bytes,
        policy,
    )
    .await
    {
        Ok(outcome) => (outcome, None),
        // A busy store is a resumable pause, as in ingest: the claim is
        // released, not completed, so the next run resumes this document.
        Err(e @ DocsError::StoreBusy(_)) => return Err(e),
        // A fault of the run that only this document's sidecar shows (the others are refused above):
        // the document is Failed, as on ingest, and the reprocess stops.
        Err(err) if err.stops_a_reprocess() => {
            store::finish_claimed_ingest(db, document_id, &DocumentStatus::Failed, claim)
                .map_err(DocsError::storage)?;
            update_reprocess_job(db, &job_id, document_id, "failed", Some(&err.to_string()))?;
            return Err(err);
        }
        Err(err) => {
            let mut outcome = crate::ingest::PipelineOutcome::default();
            outcome.warnings.push(format!("reprocess failed: {err}"));
            (outcome, Some(err.to_string()))
        }
    };
    // The same gate as a fresh ingest: text that does not pass leaves the document Failed, never
    // Ingested with no chunks, for instance.
    let failure = match pipeline_error {
        Some(error) => Some(crate::ingest_resume::one_line(&error)),
        None => crate::ingest_resume::admit(db, document_id, &doc.media_type, &mut outcome)?,
    };
    let pipeline_failed = failure.is_some();
    native.document_done(&outcome, pipeline_failed);
    match &failure {
        None => {
            store::finish_claimed_ingest(db, document_id, &DocumentStatus::Ingested, claim)
                .map_err(DocsError::storage)?;
            update_reprocess_job(db, &job_id, document_id, "completed", None)?;
        }
        Some(error) => {
            store::finish_claimed_ingest(db, document_id, &DocumentStatus::Failed, claim)
                .map_err(DocsError::storage)?;
            update_reprocess_job(db, &job_id, document_id, "failed", Some(error))?;
        }
    }

    Ok(ReprocessDocumentResult {
        source_path: doc.source_path,
        cleared,
        ingest: IngestFileResult {
            document_id: document_id.to_string(),
            was_new: false,
            ocr_skipped: false,
            pipeline_failed,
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
        },
    })
}

/// Remove every row the ingest pipeline generated for `document_id`, leaving the registration
/// rows (`doc_sources`, KB membership) intact so the document can be re-run in place.
///
/// Shared with [`crate::delete`], which clears the same evidence and then drops the registration
/// rows this deliberately preserves.
pub(crate) fn clear_generated_evidence(
    db: &DbInstance,
    document_id: &str,
) -> Result<ClearedEvidence, DocsError> {
    let cleared = count_evidence(db, document_id)?;
    remove_vectors(db, document_id)?;
    remove_rows(db, document_id)?;
    Ok(cleared)
}

fn count_evidence(db: &DbInstance, document_id: &str) -> Result<ClearedEvidence, DocsError> {
    Ok(ClearedEvidence {
        chunks: store::list_chunks_for_doc(db, document_id)
            .map_err(storage)?
            .len(),
        pages: store::list_pages_for_doc(db, document_id)
            .map_err(storage)?
            .len(),
        artifacts: store::list_artifacts_for_doc(db, document_id)
            .map_err(storage)?
            .len(),
        image_descriptions: store::list_image_descriptions_for_doc(db, document_id)
            .map_err(storage)?
            .len(),
    })
}

/// Removes the document's vectors, all or none, and comes before [`remove_rows`].
fn remove_vectors(db: &DbInstance, document_id: &str) -> Result<(), DocsError> {
    // the RocksDB raw vector store is keyed by chunk id and is NOT covered by the
    // Cozo removals below. Drop this document's chunk vectors before the chunk rows go, or
    // the previous chunking's vectors survive every reprocess and bloat each HNSW snapshot.
    let chunk_ids: Vec<String> = store::list_chunks_for_doc(db, document_id)
        .map_err(storage)?
        .into_iter()
        .map(|chunk| chunk.chunk_id)
        .collect();
    // The store is the one this database's writers use (`store_dir_for_db`), never one under
    // the process's working directory, and a store that does not exist is nothing to
    // remove. It goes first, before any row: a store that cannot be opened fails the reprocess
    // with its name and leaves the document's rows as they were, instead of a log line and
    // vectors left behind.
    if !chunk_ids.is_empty()
        && let Some(vector_store) = crate::vector_store::DocVectorStore::existing_for_db(db)
            .map_err(|error| storage(format!("{error:#}")))?
    {
        vector_store
            .remove_chunk_vectors(&chunk_ids)
            .map_err(|error| {
                storage(format!(
                    "remove vectors from vector store {}: {error:#}",
                    crate::vector_store::store_dir_for_db(db).display()
                ))
            })?;
    }
    Ok(())
}

fn remove_rows(db: &DbInstance, document_id: &str) -> Result<(), DocsError> {
    crate::index_queue::remove_document_queue_rows(db, document_id).map_err(storage)?;
    let params = params(document_id);
    // Rows keyed by an id that starts with the document's, and no document_id column.
    // CLIP image/figure embeddings are page-keyed (page-{doc}-N and per-figure {page_id}-imgM):
    // left behind, `search-images` would still return them as stale results. The native sidecar's
    // block sizes are chunk-keyed: a run that records none (`tsv`, flat text) would leave the
    // earlier run's to attach to another block with the same chunk and index.
    for (relation, key, keys, id) in [
        ("vec_page_images", "page_id", "page_id", "page"),
        (
            "doc_chunk_block_sizes",
            "chunk_id",
            "chunk_id, block_idx",
            "chunk",
        ),
    ] {
        let mut by_prefix = params.clone();
        // Removing by prefix is safe: no id the program makes — a document id is `doc-` plus a
        // UUID — is the start of another one followed by a dash.
        let prefix = format!("{id}-{document_id}-");
        by_prefix.insert("prefix".into(), DataValue::from(prefix.as_str()));
        let script = format!(
            "?[{keys}] := *{relation}{{{keys}}}, starts_with({key}, $prefix)
             :rm {relation} {{ {keys} }}"
        );
        run_rm_optional(db, &script, by_prefix, relation)?;
    }
    // The document's one row of figure placements, which `build-elements` prefers to a folder.
    run_rm_optional(
        db,
        "?[document_id] := *doc_figure_placements{document_id}, document_id = $did
         :rm doc_figure_placements { document_id }",
        params.clone(),
        "doc_figure_placements",
    )?;
    // Chunk-keyed satellites have no document_id column → join through doc_chunks and
    // remove BEFORE the doc_chunks rows are deleted below (else the join finds nothing).
    for relation in ["vec_text_chunks", "doc_chunk_spatial", "doc_chunk_hashes"] {
        let script = format!(
            "?[chunk_id] := *doc_chunks{{chunk_id, document_id}}, document_id = $did
             :rm {relation} {{ chunk_id }}"
        );
        run_rm_optional(db, &script, params.clone(), relation)?;
    }
    // Block and page-break rows are keyed on (chunk_id, block_idx) / (chunk_id, offset):
    // a re-chunking that yields FEWER rows would leave the higher keys of the previous
    // run in place (stale spans, empty hashes, wrong pages). Remove them all.
    run_rm_optional(
        db,
        "?[chunk_id, block_idx] := *doc_chunks{chunk_id, document_id}, document_id = $did, \
         *doc_chunk_blocks{chunk_id, block_idx}
         :rm doc_chunk_blocks { chunk_id, block_idx }",
        params.clone(),
        "doc_chunk_blocks",
    )?;
    run_rm_optional(
        db,
        "?[chunk_id, offset_in_chunk] := *doc_chunks{chunk_id, document_id}, document_id = $did, \
         *doc_chunk_page_breaks{chunk_id, offset_in_chunk}
         :rm doc_chunk_page_breaks { chunk_id, offset_in_chunk }",
        params.clone(),
        "doc_chunk_page_breaks",
    )?;
    for (relation, key) in [
        ("doc_artifacts", "artifact_id"),
        ("doc_pages", "page_id"),
        ("doc_chunks", "chunk_id"),
        ("doc_image_descriptions", "artifact_id"),
    ] {
        remove_provenance_edges_for_targets(db, relation, key, &params)?;
    }
    for (relation, key) in [
        ("doc_image_descriptions", "artifact_id"),
        ("doc_pdf_metrics", "document_id"),
        ("doc_processing_jobs", "job_id"),
        ("doc_ocr_runs", "ocr_run_id"),
        ("doc_locators", "locator_id"),
        ("doc_pages", "page_id"),
        ("doc_artifacts", "artifact_id"),
        ("doc_chunks", "chunk_id"),
    ] {
        remove_doc_rows(db, relation, key, params.clone())?;
    }
    remove_direct_document_edges(db, params)?;
    Ok(())
}

fn remove_provenance_edges_for_targets(
    db: &DbInstance,
    relation: &str,
    key: &str,
    params: &BTreeMap<String, DataValue>,
) -> Result<(), DocsError> {
    for edge_column in ["from_artifact_id", "to_artifact_id"] {
        run_rm(
            db,
            &format!(
                "?[edge_id] := *{relation}{{{key}: target_id, document_id}}, document_id = $did,
                 *doc_provenance_edges{{edge_id, {edge_column}: target_id}}
                 :rm doc_provenance_edges {{ edge_id }}"
            ),
            params.clone(),
            "doc_provenance_edges",
        )?;
    }
    Ok(())
}

fn remove_doc_rows(
    db: &DbInstance,
    relation: &str,
    key: &str,
    params: BTreeMap<String, DataValue>,
) -> Result<(), DocsError> {
    let script = if key == "document_id" {
        format!(
            "?[document_id] <- [[$did]]
             :rm {relation} {{ document_id }}"
        )
    } else {
        format!(
            "?[{key}] := *{relation}{{{key}, document_id}}, document_id = $did
             :rm {relation} {{ {key} }}"
        )
    };
    run_rm(db, &script, params, relation)
}

fn remove_direct_document_edges(
    db: &DbInstance,
    params: BTreeMap<String, DataValue>,
) -> Result<(), DocsError> {
    for edge_column in ["from_artifact_id", "to_artifact_id"] {
        run_rm(
            db,
            &format!(
                "?[edge_id] := *doc_provenance_edges{{edge_id, {edge_column}}}, {edge_column} = $did
                 :rm doc_provenance_edges {{ edge_id }}"
            ),
            params.clone(),
            "doc_provenance_edges",
        )?;
    }
    Ok(())
}

fn insert_reprocess_job(
    db: &DbInstance,
    document_id: &str,
    status: &str,
    error: Option<&str>,
) -> Result<String, DocsError> {
    let job_id = format!("job-{}", uuid::Uuid::new_v4());
    let job = ProcessingJob {
        job_id: job_id.clone(),
        document_id: document_id.to_string(),
        job_type: "reprocess".into(),
        status: status.into(),
        started_at: chrono::Utc::now().to_rfc3339(),
        completed_at: None,
        error_message: error.map(ToString::to_string),
    };
    store::insert_processing_job(db, &job).map_err(storage)?;
    Ok(job_id)
}

fn update_reprocess_job(
    db: &DbInstance,
    job_id: &str,
    document_id: &str,
    status: &str,
    error: Option<&str>,
) -> Result<(), DocsError> {
    let job = ProcessingJob {
        job_id: job_id.to_string(),
        document_id: document_id.to_string(),
        job_type: "reprocess".into(),
        status: status.into(),
        started_at: chrono::Utc::now().to_rfc3339(),
        completed_at: Some(chrono::Utc::now().to_rfc3339()),
        error_message: error.map(ToString::to_string),
    };
    store::insert_processing_job(db, &job).map_err(storage)
}

fn params(document_id: &str) -> BTreeMap<String, DataValue> {
    let mut params = BTreeMap::new();
    params.insert("did".into(), DataValue::from(document_id));
    params
}

fn run_rm(
    db: &DbInstance,
    script: &str,
    params: BTreeMap<String, DataValue>,
    label: &str,
) -> Result<(), DocsError> {
    crate::cozo_retry::run_script_guarded(
        db,
        script,
        params,
        ScriptMutability::Mutable,
        &format!("delete {label} rows"),
    )
    .map_err(|e| DocsError::Storage {
        message: format!("delete {label} rows failed: {e}"),
    })?;
    Ok(())
}

fn run_rm_optional(
    db: &DbInstance,
    script: &str,
    params: BTreeMap<String, DataValue>,
    label: &str,
) -> Result<(), DocsError> {
    match crate::cozo_retry::run_script_guarded(
        db,
        script,
        params,
        ScriptMutability::Mutable,
        &format!("delete {label} rows"),
    ) {
        Ok(_) => Ok(()),
        Err(e) if e.to_string().contains(COZO_RELATION_NOT_FOUND) => Ok(()),
        Err(e) => Err(DocsError::Storage {
            message: format!("delete {label} rows failed: {e}"),
        }),
    }
}

fn storage(error: impl std::fmt::Display) -> DocsError {
    DocsError::Storage {
        message: error.to_string(),
    }
}

#[cfg(test)]
#[path = "reprocess_tests.rs"]
mod tests;
