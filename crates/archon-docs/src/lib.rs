pub mod errors;
pub mod hash;
pub mod models;
pub mod schema;
pub mod store;

mod docs_db_cache;

pub mod admissibility;
mod admissibility_ligatures;
#[cfg(test)]
mod admissibility_ligatures_tests;
pub mod block_chunking;
pub mod chunking;
pub mod column_crop;
mod cozo_retry;
pub mod delete;
pub mod indexing;
mod indexing_adaptive;
pub use indexing_adaptive::{BATCH_MAX_ENV, BATCH_MIN_ENV};
mod indexing_cache;
mod indexing_options;
mod indexing_parallel;
mod indexing_parallel_batches;
mod indexing_parallel_workers;
mod indexing_progress;
mod indexing_result;
mod indexing_serial;
mod indexing_store;
pub mod ingest;
mod ingest_artifacts;
pub mod ingest_bytes;
mod ingest_directory;
mod ingest_multimodal;
mod ingest_pdf;
mod ingest_resume;
mod ingest_spreadsheet;
pub mod ingest_text;
pub mod inspect;
pub mod marker_source;
pub mod ocr;
pub mod pdf;
pub mod pdf_engine;
mod pdf_figure_vlm;
mod pdf_image_enrichment;
// The `--jobs auto` VRAM→worker derivation lives beside the enrichment engine's own worker
// knob (`image_workers`) so the two 1..=16 clamps can never drift apart; the CLI needs it to
// resolve the flag before ingest, hence this single-purpose re-export from an otherwise
// private module.
pub use pdf_image_enrichment::{VLM_HEADROOM_MB, VLM_SLOT_MB, auto_image_workers};
mod pdf_image_progress;
mod pdf_image_vlm;
pub mod pdf_native_source;
pub mod pdf_scan;
pub mod provenance;
pub mod provenance_chunks;
pub mod quote_verify;
mod quote_verify_fragments;
mod quote_verify_printed;
pub mod reprocess;
pub mod sentence_index;
mod sentence_index_segment;
pub mod status;
mod tool_path;
pub use tool_path::{check_program_variables, poppler_tools};
pub mod two_up;
pub mod vector_migration;
pub mod vector_store;

pub mod answer;
pub mod answer_timecode;
pub mod embed;
mod embed_config;
mod embed_fastembed;
mod embed_openai;
pub mod index_jobs;
pub mod index_queue;
#[cfg(test)]
mod index_queue_tests;
pub mod rerank;
pub mod retrieval;
mod retrieval_exact;
pub mod retrieval_image;
mod retrieval_query;
mod retrieval_semantic;
#[cfg(test)]
mod retrieval_tests;
#[cfg(test)]
mod runtime_evidence_tests;
#[cfg(test)]
mod runtime_fts_evidence_tests;
#[cfg(test)]
mod test_child;
#[cfg(all(test, unix))]
mod test_exec;
#[cfg(test)]
mod vector_store_resolver_tests;
pub mod vlm;

pub fn acquire_docs_db(
    path: impl AsRef<std::path::Path>,
) -> anyhow::Result<std::sync::Arc<cozo::DbInstance>> {
    docs_db_cache::acquire(path.as_ref()).map(|database| database.db_arc())
}

/// The relations that the store at `path` holds before [`acquire_docs_db`] adds the missing ones;
/// empty when the file does not exist. Compare with [`relation_names`] to see what an open created.
pub fn relations_before_open(
    path: impl AsRef<std::path::Path>,
) -> anyhow::Result<std::collections::BTreeSet<String>> {
    docs_db_cache::relations_before_open(path.as_ref())
}

/// The relations of an open store. A search index is named `relation:index`.
pub fn relation_names(db: &cozo::DbInstance) -> anyhow::Result<std::collections::BTreeSet<String>> {
    let listed = run_cozo_script_guarded(
        db,
        "::relations",
        Default::default(),
        cozo::ScriptMutability::Immutable,
        "list the relations",
    )?;
    let names = listed.rows.iter().filter_map(|row| row[0].get_str());
    Ok(names.map(str::to_string).collect())
}

#[cfg(test)]
pub(crate) fn open_docs_db_for_test(
    path: impl AsRef<std::path::Path>,
) -> anyhow::Result<archon_cozo::GuardedDbInstance> {
    let path = path.as_ref();
    // The production settings, so fixtures exercise the production waits.
    let config = docs_db_cache::guard_config(path);
    archon_cozo::open_sqlite_guarded_instance(
        &path.to_string_lossy(),
        "open persisted document store test fixture",
        config,
    )
}

pub fn run_cozo_script_guarded(
    db: &cozo::DbInstance,
    script: &str,
    params: std::collections::BTreeMap<String, cozo::DataValue>,
    mutability: cozo::ScriptMutability,
    context: &str,
) -> anyhow::Result<cozo::NamedRows> {
    cozo_retry::run_script_guarded(db, script, params, mutability, context)
}

#[cfg(test)]
mod ingest_contention_tests;

#[cfg(test)]
mod ingest_resume_tests;
