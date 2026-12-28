use std::path::Path;

use anyhow::Result;
use archon_knowledge::pipeline::PipelineOptions;
use cozo::DbInstance;

/// `kb reprocess`: every document of the knowledge base, re-extracted through the default
/// pipeline (`archon_knowledge::pipeline::ingest_path`, via `docs_reprocess::reprocess_documents`),
/// in the store `db` at `db_path`: the one `kb ingest` writes.
pub(crate) async fn handle_reprocess(
    db: &DbInstance,
    db_path: &Path,
    policy: &archon_policy::EffectivePolicy,
    kb: &str,
    options: PipelineOptions,
) -> Result<()> {
    let result = handle_reprocess_inner(db, db_path, policy, kb, options).await;
    archon_docs::vlm::clear_provider_blocking_safe().await;
    result
}

async fn handle_reprocess_inner(
    db: &DbInstance,
    db_path: &Path,
    policy: &archon_policy::EffectivePolicy,
    kb: &str,
    options: PipelineOptions,
) -> Result<()> {
    let document_ids = archon_docs::store::list_kb_document_ids(db, kb)?;
    if document_ids.is_empty() {
        anyhow::bail!("knowledge base `{kb}` has no attached documents");
    }

    let mut docs = Vec::new();
    for document_id in document_ids {
        if let Some(doc) = archon_docs::store::get_doc_source(db, &document_id)? {
            docs.push(doc);
        }
    }
    crate::command::docs::pipeline_output::prepare_index(db, options);
    let vlm_report =
        archon_docs::vlm::factory::configure_registered_provider_blocking_safe(policy).await;
    println!("KB: {kb}");
    crate::command::docs_reprocess::reprocess_documents(
        db,
        db_path,
        policy,
        &vlm_report,
        &docs,
        "knowledge-base",
        options,
    )
    .await
}
