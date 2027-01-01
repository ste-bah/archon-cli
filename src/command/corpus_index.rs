//! `archon corpus-index` — the claim/clause-level corpus index store (index-overhaul C1).
//!
//! Subcommands: `ensure-schema` (create the corpus_* relations, idempotent), `status`
//! (row counts + import audit trail), `validate` (dry-run a JSONL intermediate against
//! the relation contract — exits non-zero on any invalid record), and `import` (validate
//! + batched write, with per-record quarantine to a sidecar file; NOTHING is silently
//! dropped — every rejected record lands in the quarantine with its reason).
//!
//! This file holds the dispatcher, the store opener and the helpers the other
//! subcommands share; each layer's subcommands live in a `corpus_index_*` sibling
//! module.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use archon_knowledge::corpus;
use cozo::DbInstance;

use super::corpus_index_import::{import_file, validate_file};
use super::corpus_index_validate::{kind_goes_through_the_quote_gate, validate_said};
use super::{
    corpus_index_annotations, corpus_index_blocks, corpus_index_cards, corpus_index_elements,
    corpus_index_layers, corpus_index_paragraphs, corpus_index_probes, corpus_index_records,
    corpus_index_search, corpus_index_snapshot,
};
use crate::cli_args::CorpusIndexAction;

fn db_path() -> PathBuf {
    crate::command::store_paths::evidence_db_path(&["ARCHON_DOCS_DB_PATH"])
}

pub(crate) fn open_db() -> Result<(Arc<DbInstance>, PathBuf)> {
    let path = db_path();
    let db = archon_docs::acquire_docs_db(path.clone())?;
    corpus::ensure_corpus_schema(&db).map_err(|e| anyhow!("ensure corpus schema: {e}"))?;
    Ok((db, path))
}

pub async fn handle_corpus_index_command(action: CorpusIndexAction) -> Result<()> {
    match action {
        CorpusIndexAction::EnsureSchema => {
            // Read first: the open itself creates the missing document relations.
            let before = archon_docs::relations_before_open(db_path())?;
            let (db, path) = open_db()?;
            println!(
                "corpus schema ensured ({}) at {}",
                corpus::CORPUS_SCHEMA_VERSION,
                path.display()
            );
            for rel in [
                "corpus_sources",
                "corpus_clauses",
                "corpus_claims",
                "corpus_edges",
                "corpus_tensions",
                "corpus_terms",
                "corpus_groups",
                "corpus_imports",
            ] {
                let n = corpus::count_rows(&db, rel).map_err(|e| anyhow!("{e}"))?;
                println!("  {rel:<18} {n} rows");
            }
            let after = archon_docs::relation_names(&db)?;
            let (indexes, relations): (Vec<_>, Vec<_>) = after
                .difference(&before)
                .partition(|name| name.contains(':'));
            println!("search indexes created: {}", indexes.len());
            println!("relations created: {}", relations.len());
            Ok(())
        }
        CorpusIndexAction::Status => {
            let (db, path) = open_db()?;
            println!("corpus index @ {}", path.display());
            let mut total = 0i64;
            for rel in [
                "corpus_sources",
                "corpus_clauses",
                "corpus_claims",
                "corpus_edges",
                "corpus_tensions",
                "corpus_terms",
                "corpus_groups",
            ] {
                let n = corpus::count_rows(&db, rel).map_err(|e| anyhow!("{e}"))?;
                total += n;
                println!("  {rel:<18} {n} rows");
            }
            println!("  {:<18} {} rows", "TOTAL", total);
            println!(
                "  {:<18} {} imports recorded",
                "corpus_imports",
                corpus::count_rows(&db, "corpus_imports").map_err(|e| anyhow!("{e}"))?
            );
            Ok(())
        }
        CorpusIndexAction::Validate { kind, file } => {
            let (records, errs) = validate_file(&kind, &file)?;
            if errs.is_empty() {
                println!("{}", validate_said(&kind, &file, records));
                Ok(())
            } else {
                for (line, e) in errs.iter().take(20) {
                    eprintln!("  line {line}: {e}");
                }
                bail!(
                    "validate: {} invalid record(s) in {}",
                    errs.len(),
                    file.display()
                );
            }
        }
        CorpusIndexAction::Import {
            kind,
            file,
            quarantine,
            dry_run,
            verify_quotes,
            no_verify_quotes,
            replace_sources,
        } => {
            // Tier-2 gate is DEFAULT for clauses (2026-08-05): explicit --verify-quotes on a
            // non-clauses kind is rejected below; --no-verify-quotes opts out for clauses.
            let gate =
                (kind_goes_through_the_quote_gate(&kind) && !no_verify_quotes) || verify_quotes;
            import_file(
                &kind,
                &file,
                quarantine.as_deref(),
                dry_run,
                gate,
                replace_sources,
            )
            .await
        }
        CorpusIndexAction::Probes => corpus_index_probes::probes(),
        CorpusIndexAction::Dump {
            kind,
            entry,
            source,
        } => corpus_index_records::dump(kind, entry, source),
        CorpusIndexAction::Show { kind, id } => corpus_index_records::show(kind, id),
        CorpusIndexAction::Remove {
            kind,
            id,
            ids_file,
            yes,
        } => corpus_index_records::remove(kind, id, ids_file, yes),
        CorpusIndexAction::Search { query, kind, limit } => {
            corpus_index_search::search(query, kind, limit)
        }
        CorpusIndexAction::DumpBlocks { doc } => corpus_index_blocks::dump_blocks(doc),
        CorpusIndexAction::BuildParagraphs { doc, all } => {
            corpus_index_paragraphs::build_paragraphs(doc, all)
        }
        CorpusIndexAction::DumpParagraphs { doc } => corpus_index_paragraphs::dump_paragraphs(doc),
        CorpusIndexAction::BuildElements { doc, all, figures } => {
            corpus_index_elements::build_elements(doc, all, figures)
        }
        CorpusIndexAction::DumpElements { doc } => corpus_index_elements::dump_elements(doc),
        CorpusIndexAction::ImportAnnotations { path, run_id } => {
            corpus_index_annotations::import_annotations(path, run_id)
        }
        CorpusIndexAction::AnnotationCoverage { doc } => {
            corpus_index_annotations::annotation_coverage(doc)
        }
        CorpusIndexAction::DumpAnnotations { doc } => {
            corpus_index_annotations::dump_annotations(doc)
        }
        CorpusIndexAction::ClearAnnotations { doc } => {
            corpus_index_annotations::clear_annotations(doc)
        }
        CorpusIndexAction::ImportCards { path } => corpus_index_cards::import_cards(path),
        CorpusIndexAction::ImportRelevance {
            path,
            app_context_sha256,
        } => corpus_index_cards::import_relevance(path, app_context_sha256),
        CorpusIndexAction::CardCoverage { doc } => corpus_index_cards::card_coverage(doc),
        CorpusIndexAction::DumpCards { doc } => corpus_index_cards::dump_cards(doc),
        CorpusIndexAction::ClearCards { doc } => corpus_index_cards::clear_cards(doc),
        CorpusIndexAction::ClearLayers { doc } => corpus_index_layers::clear_layers(doc),
        CorpusIndexAction::ImportBlockSizes { path } => {
            corpus_index_blocks::import_block_sizes(path)
        }
        CorpusIndexAction::ExportSnapshot { out } => corpus_index_snapshot::export_snapshot(out),
        CorpusIndexAction::ClausesForChunk { chunk_id } => {
            corpus_index_search::clauses_for_chunk(chunk_id)
        }
        CorpusIndexAction::Evidence { claim_id } => corpus_index_search::evidence(claim_id),
        CorpusIndexAction::EdgesFor { id, limit } => corpus_index_search::edges_for(id, limit),
    }
}

pub(crate) fn datavalue_to_json(v: &cozo::DataValue) -> serde_json::Value {
    if let Some(s) = v.get_str() {
        serde_json::Value::String(s.to_string())
    } else if let Some(n) = v.get_int() {
        serde_json::Value::from(n)
    } else if let Some(f) = v.get_float() {
        serde_json::Value::from(f)
    } else if let Some(b) = v.get_bool() {
        serde_json::Value::from(b)
    } else {
        serde_json::Value::String(format!("{v:?}"))
    }
}

pub(crate) fn sha256_hex(s: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}
