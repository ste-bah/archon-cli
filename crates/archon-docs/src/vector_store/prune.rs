//! Removing raw chunk vectors: a reprocess drops the vectors of the chunk ids it
//! replaced, and the orphan prune (`docs vector-prune`) lists every chunk id that holds one.

use std::collections::HashSet;

use anyhow::{Context, Result};
use rust_rocksdb::WriteBatch;

use super::{DocVectorStore, generation, hnsw_id, id_key, reverse_id_key, vector_prefix};

impl DocVectorStore {
    /// Remove the raw vector and id maps of every listed chunk id, for every provider.
    /// A reprocess re-chunks a document; the previous chunk ids' vectors would
    /// otherwise stay in the store and in every HNSW snapshot built from it, costing top-k
    /// slots on each search (hits are dropped when the chunk no longer exists). Returns the
    /// number of raw vectors removed. Content-hash cache entries are left alone: they are
    /// keyed by text, not by chunk, and are still valid.
    pub fn remove_chunk_vectors(&self, chunk_ids: &[String]) -> Result<usize> {
        if chunk_ids.is_empty() {
            return Ok(0);
        }
        let wanted: HashSet<&str> = chunk_ids.iter().map(String::as_str).collect();
        let _snapshot_fence = self
            .snapshot_fence
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let prefix = vector_prefix(None);
        let mut batch = WriteBatch::default();
        let mut removed = 0usize;
        let mut mutated_providers: HashSet<String> = HashSet::new();
        for item in self.db.prefix_iterator(prefix.as_bytes()) {
            let (key, _) = item.context("iterate RocksDB vector prefix")?;
            if !key.starts_with(prefix.as_bytes()) {
                break;
            }
            // key layout: "<VECTOR_PREFIX>/<provider>/<chunk_id>"
            let rest = &key[prefix.len()..];
            let Some(slash) = rest.iter().position(|b| *b == b'/') else {
                continue;
            };
            let provider = std::str::from_utf8(&rest[..slash]).unwrap_or("");
            let chunk_id = std::str::from_utf8(&rest[slash + 1..]).unwrap_or("");
            if provider.is_empty() || !wanted.contains(chunk_id) {
                continue;
            }
            batch.delete(key.as_ref());
            batch.delete(id_key(provider, chunk_id));
            batch.delete(reverse_id_key(provider, hnsw_id(chunk_id)));
            mutated_providers.insert(provider.to_string());
            removed += 1;
        }
        if removed == 0 {
            return Ok(0);
        }
        for provider in &mutated_providers {
            let generation = generation::next(&self.db, provider)?;
            batch.put(generation::key(provider), generation::encode(generation));
        }
        self.db
            .write(batch)
            .context("remove raw vectors from RocksDB vector store")?;
        Ok(removed)
    }

    /// Every (provider, chunk_id) that holds a raw vector. Read-only; used by the orphan
    /// prune to compare the store against `doc_chunks`.
    pub fn list_vector_chunk_ids(&self) -> Result<Vec<(String, String)>> {
        let prefix = vector_prefix(None);
        let mut out = Vec::new();
        for item in self.db.prefix_iterator(prefix.as_bytes()) {
            let (key, _) = item.context("iterate RocksDB vector prefix")?;
            if !key.starts_with(prefix.as_bytes()) {
                break;
            }
            let rest = &key[prefix.len()..];
            let Some(slash) = rest.iter().position(|b| *b == b'/') else {
                continue;
            };
            let provider = String::from_utf8_lossy(&rest[..slash]).into_owned();
            let chunk_id = String::from_utf8_lossy(&rest[slash + 1..]).into_owned();
            out.push((provider, chunk_id));
        }
        Ok(out)
    }
}
