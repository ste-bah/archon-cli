//! `kb ingest` on the default pipeline, both of its paths: a URL is fetched and stored by
//! `kb_url`, then its document goes through the stages after ingest; a file or a directory goes
//! through the whole pipeline. Split out of `kb.rs`, which keeps the knowledge-base helpers.

use std::path::{Path, PathBuf};

use anyhow::Result;
use cozo::DbInstance;

use super::pipeline_output;
use crate::command::kb::{attach_path_documents_to_kb, attach_to_kb, normalize_kb_id};
use crate::command::kb_ingest_output::{print_directory_result, print_file_result};

/// `kb ingest`, both paths: a URL is fetched and stored by `kb_url`, a file or directory is
/// ingested by the pipeline; either way the stages after ingest run in
/// `archon_knowledge::pipeline::ingest_path`, and the documents are attached to the knowledge
/// base before a stage failure becomes the exit status.
pub(crate) async fn ingest_source(
    db: &DbInstance,
    db_path: &Path,
    source: &str,
    kb: Option<&str>,
    policy: &archon_policy::EffectivePolicy,
    vlm_report: &archon_docs::vlm::factory::VlmProviderInitReport,
    options: archon_knowledge::pipeline::PipelineOptions,
) -> Result<()> {
    use archon_knowledge::pipeline::{IngestOutcome, IngestSource};
    if source.starts_with("http://") || source.starts_with("https://") {
        let document_id =
            crate::command::kb_url::ingest_url(db, source, policy, vlm_report).await?;
        attach_to_kb(db, kb, &document_id)?;
        let ids = [document_id];
        let stored = IngestSource::Stored(&ids);
        let report =
            pipeline_output::run(db, db_path, stored, policy, options, &mut |_| {}).await?;
        report
            .ingest_failures
            .iter()
            .for_each(|f| println!("Failed: {f}"));
        return pipeline_output::finish(&report);
    }
    let path = PathBuf::from(source);
    if !path.exists() {
        anyhow::bail!("Path does not exist: {source}");
    }
    let mut print_error = None;
    let report = pipeline_output::run(
        db,
        db_path,
        IngestSource::Path(&path),
        policy,
        options,
        &mut |o| match o {
            IngestOutcome::Directory(result) => print_directory_result(result, vlm_report),
            IngestOutcome::File(result) => {
                if let Err(e) = print_file_result(db, source, result, vlm_report) {
                    print_error.get_or_insert(e);
                }
            }
            _ => {}
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!("Ingest failed: {e}"))?;
    if let Some(e) = print_error {
        return Err(e);
    }
    match &report.ingest {
        IngestOutcome::Directory(_) => {
            if let Some(kb_id) = normalize_kb_id(kb) {
                let assigned = attach_path_documents_to_kb(db, &kb_id, &path)?;
                println!("KB: {kb_id} ({assigned} document(s) attached)");
            }
        }
        IngestOutcome::File(result) => attach_to_kb(db, kb, &result.document_id)?,
        _ => {}
    }
    pipeline_output::finish(&report)
}
