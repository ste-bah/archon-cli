//! Indexed chunks that have no vector, in a store where others have one.
//!
//! An index run takes the chunks that wait for it, so a chunk that counts as indexed gets no new
//! vector, and search by meaning passes over it without a word. This is how a store looks after an
//! upgrade from archon 1.9.3 when a new document was ingested before the old vectors were moved
//! ([`super::left_behind_vectors`]).

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result};
use cozo::ScriptMutability;
use rust_rocksdb::{DB, Options};

use super::{DocVectorStore, ID_PREFIX, config};

/// How many of a store's indexed chunks have no vector.
#[derive(Debug, PartialEq, Eq)]
pub struct MissingVectors {
    pub missing: usize,
    pub indexed_chunks: usize,
}

/// The indexed chunks of `db` without a vector of any embedding model.
///
/// `None` when none is missing, when the store holds no vector at all, and when
/// `ARCHON_DOC_VECTOR_STORE_DIR` names the store. Chunks are compared by id: a vector whose chunk is
/// gone does not stand in for a missing one.
pub fn missing_vectors(db: &cozo::DbInstance) -> Result<Option<MissingVectors>> {
    if config::store_is_named() {
        return Ok(None);
    }
    let Some(store) = DocVectorStore::existing_for_db(db)? else {
        return Ok(None);
    };
    if !store.holds_vectors()? {
        return Ok(None);
    }
    // The chunks first: an index run writes the vector of a chunk before it marks the chunk.
    let indexed = indexed_chunk_ids(db)?;
    let held = chunk_ids_with_a_vector(&store.db)?;
    let without = indexed.iter().filter(|id| !held.contains(id.as_bytes()));
    let missing = without.count();
    Ok((missing > 0).then_some(MissingVectors {
        missing,
        indexed_chunks: indexed.len(),
    }))
}

/// The ids of the chunks of `db` that count as indexed.
pub(super) fn indexed_chunk_ids(db: &cozo::DbInstance) -> Result<Vec<String>> {
    let indexed = crate::cozo_retry::run_script_guarded(
        db,
        "?[chunk_id] := *doc_chunks{chunk_id, embedding_status}, embedding_status = \"indexed\"",
        Default::default(),
        ScriptMutability::Immutable,
        "list indexed chunks",
    )
    .map_err(|e| e.context("list indexed chunks failed"))?;
    let ids = indexed.rows.iter().filter_map(|row| row[0].get_str());
    Ok(ids.map(str::to_string).collect())
}

/// The ids of the chunks that have a vector in the store folder `dir`, which is not changed.
pub(super) fn chunk_ids_with_a_vector_in(dir: &Path) -> Result<HashSet<Box<[u8]>>> {
    let db = DB::open_for_read_only(&Options::default(), dir, false)
        .with_context(|| format!("open {} for reading", dir.display()))?;
    chunk_ids_with_a_vector(&db)
}

/// The ids of the chunks that have a vector of any provider. Read from the id rows, which are
/// written and removed together with the vectors and hold 8 bytes where a vector holds thousands.
fn chunk_ids_with_a_vector(db: &DB) -> Result<HashSet<Box<[u8]>>> {
    let prefix = format!("{ID_PREFIX}/");
    let mut ids = HashSet::new();
    for row in db.prefix_iterator(prefix.as_bytes()) {
        let (key, _) = row.context("iterate RocksDB id rows")?;
        let Some(rest) = key.strip_prefix(prefix.as_bytes()) else {
            break;
        };
        // `<provider>/<chunk id>`; a provider's name has no slash.
        if let Some(slash) = rest.iter().position(|byte| *byte == b'/') {
            ids.insert(rest[slash + 1..].into());
        }
    }
    Ok(ids)
}
