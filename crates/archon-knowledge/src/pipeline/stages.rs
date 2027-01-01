//! The stages after ingest. Each layer stage calls the corpus-index function that
//! `corpus-index build-paragraphs` / `build-elements` / `import-block-sizes` already use, once per
//! document, so a change to how sizes, paragraphs or elements are derived lands in those functions
//! and the pipeline does not change.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use cozo::{DataValue, DbInstance, ScriptMutability};

use archon_docs::embed::LocalEmbeddingProvider;
use archon_docs::indexing::{self, IndexOptions};

use super::PipelineOptions;
use super::report::{Stage, StageReport, StageStatus};
use crate::{elements, paragraphs};

/// Runs the stages after ingest on `documents`, appending one row per stage (per document for the
/// per-document stages) and handing each row to `emit` as it is made.
pub(super) fn run_after_ingest(
    db: &DbInstance,
    db_path: Option<&Path>,
    documents: &[String],
    options: PipelineOptions,
    emit: &mut dyn FnMut(StageReport),
) {
    let provider = archon_docs::embed::get_provider();
    run_after_ingest_with(db, db_path, documents, options, provider, emit);
}

/// [`run_after_ingest`] with the embedding provider given (`None`: none is configured).
pub(super) fn run_after_ingest_with(
    db: &DbInstance,
    db_path: Option<&Path>,
    documents: &[String],
    options: PipelineOptions,
    provider: Option<Arc<dyn LocalEmbeddingProvider>>,
    emit: &mut dyn FnMut(StageReport),
) {
    if documents.is_empty() {
        for stage in Stage::ALL {
            emit(run_row(
                stage,
                StageStatus::Skipped("no document was ingested by this run".into()),
            ));
        }
        return;
    }
    if options.defer_index {
        let (mut total, mut pending) = (0usize, 0usize);
        for document_id in documents {
            if let Ok((t, u)) = chunk_index_counts(db, document_id) {
                total += t;
                pending += u;
            }
        }
        emit(run_row(
            Stage::Index,
            StageStatus::Skipped(format!(
                "deferred (--defer-index): {} document(s) stored, {pending} of {total} chunk(s) \
                 pending; run `archon docs index`",
                documents.len()
            )),
        ));
        for stage in [Stage::Audit, Stage::Compact] {
            emit(run_row(
                stage,
                StageStatus::Skipped("deferred (--defer-index)".into()),
            ));
        }
        for stage in Stage::LAYERS {
            emit(run_row(
                stage,
                StageStatus::Skipped(
                    "not built: the layers need the index (--defer-index); after `archon docs \
                     index`, run `archon corpus-index build-paragraphs` and `build-elements`"
                        .into(),
                ),
            ));
        }
        return;
    }

    index_documents(db, documents, provider.is_some(), emit);
    let audited = audit_documents(db, documents, emit);
    compact(db, provider.as_deref(), audited.len(), emit);

    if options.defer_layers {
        for stage in Stage::LAYERS {
            emit(run_row(
                stage,
                StageStatus::Skipped(
                    "deferred (--defer-layers): no paragraph, block-size or element rows built"
                        .into(),
                ),
            ));
        }
        return;
    }
    for document_id in documents {
        if audited.contains(document_id) {
            build_layers(db, db_path, document_id, emit);
        } else {
            for stage in Stage::LAYERS {
                emit(doc_row(
                    stage,
                    document_id,
                    StageStatus::Skipped(
                        "not run: the document's index is incomplete (see the audit row)".into(),
                    ),
                ));
            }
        }
    }
}

fn run_row(stage: Stage, status: StageStatus) -> StageReport {
    StageReport {
        stage,
        document_id: None,
        status,
    }
}

fn doc_row(stage: Stage, document_id: &str, status: StageStatus) -> StageReport {
    StageReport {
        stage,
        document_id: Some(document_id.to_string()),
        status,
    }
}

/// Indexes each document's pending chunks. (With a provider loaded, the ingest itself embeds
/// most chunks as it stores them; this stage picks up the rest.)
fn index_documents(
    db: &DbInstance,
    documents: &[String],
    has_provider: bool,
    emit: &mut dyn FnMut(StageReport),
) {
    if !has_provider {
        let detail = archon_docs::embed::last_init_error()
            .unwrap_or_else(|| "no embedding provider configured".into());
        for document_id in documents {
            emit(doc_row(
                Stage::Index,
                document_id,
                StageStatus::Failed(format!(
                    "{detail}; run `archon docs model-status`, or ingest with --defer-index"
                )),
            ));
        }
        return;
    }
    for document_id in documents {
        let options = IndexOptions {
            document_id: Some(document_id.clone()),
            ..Default::default()
        };
        let status = match indexing::index_chunks(db, &options) {
            Ok(r) if r.failed > 0 => StageStatus::Failed(format!(
                "{} chunk(s) failed to embed ({} indexed); `archon docs index-status` lists them",
                r.failed, r.indexed
            )),
            // `index_chunks` sees only chunks still pending: the ones the ingest embedded itself
            // are not in these counts; the audit row that follows counts every chunk.
            Ok(r) => StageStatus::Done(format!(
                "{} pending chunk(s) indexed here ({} from the embedding cache); chunks the ingest \
                 embedded are counted by the audit",
                r.indexed, r.cache_hits
            )),
            Err(e) => StageStatus::Failed(e.to_string()),
        };
        emit(doc_row(Stage::Index, document_id, status));
    }
}

/// The completion audit, per document: every chunk carries `embedding_status = indexed`. Returns
/// the documents that passed; the corpus-wide count is reported beside them.
fn audit_documents(
    db: &DbInstance,
    documents: &[String],
    emit: &mut dyn FnMut(StageReport),
) -> std::collections::BTreeSet<String> {
    let mut passed = std::collections::BTreeSet::new();
    for document_id in documents {
        let status = match chunk_index_counts(db, document_id) {
            Ok((0, _)) => StageStatus::Failed("the document has no chunks to index".into()),
            Ok((total, 0)) => {
                passed.insert(document_id.clone());
                StageStatus::Done(format!("all {total} chunk(s) indexed"))
            }
            Ok((total, unindexed)) => StageStatus::Failed(format!(
                "{unindexed} of {total} chunk(s) unindexed after the index stage"
            )),
            Err(e) => StageStatus::Failed(e),
        };
        emit(doc_row(Stage::Audit, document_id, status));
    }
    let corpus = match archon_docs::store::count_unindexed_ingested_chunks(db) {
        Ok(0) => StageStatus::Done("corpus: all Ingested-document chunks indexed".into()),
        Ok(n) => StageStatus::Done(format!(
            "corpus: {n} chunk(s) of other Ingested documents still unindexed \
             (run `archon docs index` to drain)"
        )),
        Err(e) => StageStatus::Failed(format!("corpus audit: {e}")),
    };
    emit(run_row(Stage::Audit, corpus));
    passed
}

/// `(chunks, chunks not indexed)` of one document.
fn chunk_index_counts(db: &DbInstance, document_id: &str) -> Result<(usize, usize), String> {
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let rows = db
        .run_script(
            "?[chunk_id, embedding_status] := *doc_chunks{chunk_id, document_id, embedding_status}, \
             document_id = $did",
            params,
            ScriptMutability::Immutable,
        )
        .map_err(|e| format!("audit query: {e}"))?;
    let unindexed = rows
        .rows
        .iter()
        .filter(|r| r[1].get_str() != Some("indexed"))
        .count();
    Ok((rows.rows.len(), unindexed))
}

/// Rebuilds the vector snapshot once for the run when any of its documents is fully indexed.
fn compact(
    db: &DbInstance,
    provider: Option<&dyn LocalEmbeddingProvider>,
    audited: usize,
    emit: &mut dyn FnMut(StageReport),
) {
    if audited == 0 {
        emit(run_row(
            Stage::Compact,
            StageStatus::Skipped(
                "no document of this run passed the audit; the snapshot is unchanged".into(),
            ),
        ));
        return;
    }
    let Some(provider) = provider else {
        emit(run_row(
            Stage::Compact,
            StageStatus::Failed("the embedding provider went away after indexing".into()),
        ));
        return;
    };
    let status = archon_docs::vector_store::DocVectorStore::acquire_for_db(db)
        .and_then(|store| store.build_hnsw(provider.backend_name(), provider.dimension(), None))
        .map(|m| {
            StageStatus::Done(format!(
                "snapshot of {} vector(s) ({}, dimension {})",
                m.vector_count, m.provider, m.dimension
            ))
        })
        .unwrap_or_else(|e| StageStatus::Failed(format!("{e:#}")));
    emit(run_row(Stage::Compact, status));
}

/// Paragraphs, block sizes, paragraphs under the heading rule, elements: one document. A failed
/// stage stops the document's later stages, each reported as not run; the rows already written
/// (chunks, vectors, earlier layers) stay.
fn build_layers(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
    emit: &mut dyn FnMut(StageReport),
) {
    let stop = |emit: &mut dyn FnMut(StageReport), after: Stage| {
        let rest = Stage::LAYERS.iter().skip_while(|s| **s != after).skip(1);
        for stage in rest {
            emit(doc_row(
                *stage,
                document_id,
                StageStatus::Skipped(format!("not run: the {after} stage failed")),
            ));
        }
    };

    match paragraphs::build_document(db, db_path, document_id) {
        Ok(s) => emit(doc_row(
            Stage::Paragraphs,
            document_id,
            StageStatus::Done(format!(
                "{} paragraph row(s) from {} block(s), {} skipped (tables/empty)",
                s.rows_written, s.blocks_seen, s.blocks_skipped
            )),
        )),
        Err(e) => {
            emit(doc_row(
                Stage::Paragraphs,
                document_id,
                StageStatus::Failed(e.to_string()),
            ));
            return stop(emit, Stage::Paragraphs);
        }
    }

    let measured = match archon_docs::store::list_block_sizes_for_doc(db, document_id) {
        Ok(sizes) => {
            let measured = sizes.values().filter(|(_, lines)| *lines > 0).count();
            emit(doc_row(
                Stage::BlockSizes,
                document_id,
                StageStatus::Done(format!(
                    "{} block size row(s), {measured} with a measured size",
                    sizes.len()
                )),
            ));
            measured
        }
        Err(e) => {
            emit(doc_row(
                Stage::BlockSizes,
                document_id,
                StageStatus::Failed(e.to_string()),
            ));
            return stop(emit, Stage::BlockSizes);
        }
    };

    if measured == 0 {
        emit(doc_row(
            Stage::Headings,
            document_id,
            StageStatus::Skipped(
                "no measured block size for this document (the hybrid engine records sizes at \
                 ingest, the default engine, tsv, does not; `archon corpus-index \
                 import-block-sizes` supplies them otherwise): \
                 headings come from the first pass only"
                    .into(),
            ),
        ));
    } else {
        match paragraphs::build_document(db, db_path, document_id) {
            Ok(s) => emit(doc_row(
                Stage::Headings,
                document_id,
                StageStatus::Done(format!(
                    "{} paragraph row(s); id set {}",
                    s.rows_written,
                    if s.changed { "changed" } else { "unchanged" }
                )),
            )),
            Err(e) => {
                emit(doc_row(
                    Stage::Headings,
                    document_id,
                    StageStatus::Failed(e.to_string()),
                ));
                return stop(emit, Stage::Headings);
            }
        }
    }

    // Figures come from the placements the ingest recorded from the native sidecar; a document
    // without them (a tsv or flat-text ingest) gets tables only, and says so.
    let placed = match elements::figure_inputs_from_store(db, document_id) {
        Ok(placed) => placed,
        Err(e) => {
            let status = StageStatus::Failed(format!("reading figure placements: {e}"));
            return emit(doc_row(Stage::Elements, document_id, status));
        }
    };
    let figures_from = if placed.is_some() {
        "from the ingest's placements"
    } else {
        "no figure placements recorded by the ingest: the hybrid engine records them"
    };
    let inputs = placed.unwrap_or_default();
    let status = match elements::build_document(db, db_path, document_id, &inputs) {
        Ok(s) => StageStatus::Done(format!(
            "{} table(s) ({} skipped, {} without caption), {} figure(s) ({figures_from}), \
             {} table note(s)",
            s.tables, s.tables_skipped, s.tables_without_caption, s.figures, s.table_notes
        )),
        Err(e) => StageStatus::Failed(e.to_string()),
    };
    emit(doc_row(Stage::Elements, document_id, status));
}
