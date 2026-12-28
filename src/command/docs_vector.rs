use anyhow::Result;
use cozo::DbInstance;
use std::sync::Arc;

use archon_docs::vector_store::{DocVectorStore, left_behind_vectors, missing_vectors};

/// Says on standard error where archon 1.9.3 left the vectors of this database, if it did, and how
/// to bring them back. The command goes on either way, also when the check itself fails.
pub(crate) fn print_left_behind_vectors(db: &DbInstance) {
    let found = std::env::current_dir()
        .map_err(anyhow::Error::from)
        .and_then(|working_dir| left_behind_vectors(db, &working_dir));
    match found {
        Ok(None) => {}
        Ok(Some(found)) => eprintln!("{}", found.note()),
        Err(error) => tracing::warn!("cannot check for vectors of archon 1.9.3: {error:#}"),
    }
}

/// Says on standard error how many indexed chunks have no vector while others have one, and how to
/// make them. The command goes on either way, also when the check itself fails.
pub(crate) fn print_missing_vectors(db: &DbInstance) {
    match missing_vectors(db) {
        Ok(None) => {}
        Ok(Some(found)) => eprintln!(
            "Note: {} of {} indexed chunk(s) have no vector, so search by meaning does not find \
             them. Run `archon docs index --all` to make the vectors of all chunks again.",
            found.missing, found.indexed_chunks
        ),
        Err(error) => tracing::warn!("cannot check for missing vectors: {error:#}"),
    }
}

/// Remove raw vectors whose chunk id is absent from `doc_chunks`. Re-chunking
/// before the reprocess fix left the previous chunk ids' vectors behind; they cost top-k
/// slots on every search (hits are dropped when the chunk no longer exists) and bloat every
/// HNSW snapshot. Report-only unless `yes`; the caller runs `vector-compact` afterwards.
pub(crate) fn handle_vector_prune(db: Arc<DbInstance>, yes: bool) -> Result<()> {
    let store = DocVectorStore::acquire_for_db(&db)?;
    let live = db
        .run_script(
            "?[chunk_id] := *doc_chunks{chunk_id}",
            Default::default(),
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow::anyhow!("list doc_chunks: {e}"))?;
    let live_ids: std::collections::HashSet<String> = live
        .rows
        .iter()
        .filter_map(|r| r[0].get_str().map(str::to_string))
        .collect();
    let held = store.list_vector_chunk_ids()?;
    let orphans: Vec<String> = held
        .iter()
        .filter(|(_, chunk_id)| !live_ids.contains(chunk_id))
        .map(|(_, chunk_id)| chunk_id.clone())
        .collect();
    println!(
        "raw vectors: {}  live chunks: {}  orphan vectors: {}",
        held.len(),
        live_ids.len(),
        orphans.len()
    );
    if orphans.is_empty() {
        println!("nothing to prune");
        return Ok(());
    }
    for id in orphans.iter().take(10) {
        println!("  orphan: {id}");
    }
    if orphans.len() > 10 {
        println!("  … and {} more", orphans.len() - 10);
    }
    if !yes {
        println!("report only — rerun with --yes to remove them, then run `docs vector-compact`");
        return Ok(());
    }
    let removed = store.remove_chunk_vectors(&orphans)?;
    println!(
        "removed {removed} orphan raw vector(s); run `docs vector-compact` to rebuild the snapshot"
    );
    Ok(())
}

pub(crate) fn handle_vector_status(db: Arc<DbInstance>) -> Result<()> {
    print_left_behind_vectors(&db);
    print_missing_vectors(&db);
    let store = DocVectorStore::acquire_for_db(&db)?;
    let legacy = archon_docs::vector_migration::legacy_vector_count(&db)?;
    let stats = store.stats(None)?;
    println!("Legacy Cozo vectors: {}", legacy);
    println!(
        "RocksDB vector store: {}",
        archon_docs::vector_store::store_dir_for_db(&db).display()
    );
    println!("Raw vectors:          {}", stats.raw_vectors);
    println!("Cache entries:        {}", stats.cache_entries);
    if let Some(provider) = current_provider_name() {
        let provider_stats = store.stats(Some(&provider))?;
        println!("Provider:             {}", provider);
        println!("Provider raw vectors: {}", provider_stats.raw_vectors);
        match store.latest_hnsw_manifest(&provider)? {
            Some(manifest) => println!(
                "Rust HNSW snapshot:   {} vectors, dim {}, basename {}",
                manifest.vector_count, manifest.dimension, manifest.dump_basename
            ),
            None => println!("Rust HNSW snapshot:   not built"),
        }
    }
    Ok(())
}

pub(crate) fn handle_vector_migrate(
    db: Arc<DbInstance>,
    limit: Option<usize>,
    batch_size: usize,
    after: Option<String>,
) -> Result<()> {
    let store = DocVectorStore::acquire_for_db(&db)?;
    let report = archon_docs::vector_migration::migrate_legacy_vectors(
        &db,
        &store,
        limit,
        batch_size,
        after.as_deref(),
    )?;
    println!("Scanned legacy vectors: {}", report.scanned);
    println!("Migrated to RocksDB:    {}", report.migrated);
    println!("Skipped existing:       {}", report.skipped_existing);
    if let Some(last) = report.last_chunk_id {
        println!("Last chunk id:          {}", last);
        println!("Resume with:            archon docs vector-migrate --after {last}");
    }
    Ok(())
}

pub(crate) fn handle_vector_compact(
    db: Arc<DbInstance>,
    provider: Option<String>,
    dimension: Option<usize>,
    limit: Option<usize>,
) -> Result<()> {
    crate::command::docs_embedding::init_embedding(&db)?;
    let provider_name = provider
        .or_else(current_provider_name)
        .ok_or_else(|| anyhow::anyhow!("no embedding provider available for vector compaction"))?;
    let dimension = dimension
        .or_else(current_provider_dimension)
        .ok_or_else(|| anyhow::anyhow!("no embedding dimension available for vector compaction"))?;
    let store = DocVectorStore::acquire_for_db(&db)?;
    let manifest = store.build_hnsw(&provider_name, dimension, limit)?;
    println!("Rust HNSW snapshot built.");
    println!("Provider:   {}", manifest.provider);
    println!("Dimension:  {}", manifest.dimension);
    println!("Vectors:    {}", manifest.vector_count);
    println!("Basename:   {}", manifest.dump_basename);
    Ok(())
}

fn current_provider_name() -> Option<String> {
    archon_docs::embed::get_provider().map(|provider| provider.backend_name().to_string())
}

fn current_provider_dimension() -> Option<usize> {
    archon_docs::embed::get_provider().map(|provider| provider.dimension())
}
