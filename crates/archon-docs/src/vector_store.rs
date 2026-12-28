use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use hnsw_rs::prelude::{AnnT, DistCosine, Hnsw};
use rust_rocksdb::{DB, Options, WriteBatch};
use serde::{Deserialize, Serialize};

mod cache;
mod config;
mod generation;
mod helpers;
mod hnsw_ids;
mod left_behind;
mod missing;
mod persisted_hnsw;
mod prune;
mod search;
// Re-exported so sibling modules keep resolving these as `super::*`.
use helpers::*;
#[cfg(test)]
mod test_hooks;

pub use config::{
    config_root_for_db_path, default_store_dir, store_dir_for_config_root, store_dir_for_db,
};
pub use left_behind::{LeftBehindVectors, OldPlace, left_behind_vectors};
pub use missing::{MissingVectors, missing_vectors};

use hnsw_ids::chunk_id_for_hnsw_id;
#[cfg(test)]
use hnsw_ids::chunk_ids_by_hnsw_id;
#[cfg(test)]
use hnsw_ids::{
    hit_resolution_probes, reset_hit_resolution_probes, reset_reverse_scan_probes,
    reverse_scan_probes,
};

const VECTOR_PREFIX: &str = "vec";
const CACHE_PREFIX: &str = "cache";
const ID_PREFIX: &str = "id";
const REVERSE_ID_PREFIX: &str = "rid";

#[cfg(test)]
pub(crate) use test_hooks::{
    clear_persisted_hnsw_cache, hnsw_state_guard, persisted_hnsw_load_count,
};
#[derive(Clone, Debug)]
pub struct VectorWrite<'a> {
    pub chunk_id: &'a str,
    pub content_hash: &'a str,
    pub provider: &'a str,
    pub embedding: &'a [f32],
}

#[derive(Clone, Debug, Default)]
pub struct VectorStoreStats {
    pub raw_vectors: usize,
    pub cache_entries: usize,
}

#[derive(Clone, Debug)]
pub struct RawVectorRecord {
    pub chunk_id: String,
    pub provider: String,
    pub vector: Vec<f32>,
    pub hnsw_id: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HnswManifest {
    pub provider: String,
    pub dimension: usize,
    pub vector_count: usize,
    pub dump_basename: String,
    pub created_at: String,
    #[serde(default)]
    pub provider_generation: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct HnswSearchHit {
    pub chunk_id: String,
    pub distance: f32,
}

pub struct DocVectorStore {
    db: DB,
    root: PathBuf,
    snapshot_fence: Mutex<()>,
}

impl DocVectorStore {
    pub fn acquire(path: impl AsRef<Path>) -> Result<std::sync::Arc<Self>> {
        cache::acquire(path.as_ref())
    }

    /// The store of database `db`, resolved by [`store_dir_for_db`] and created if absent: what
    /// every writer and reader opens. The error names the store.
    pub fn acquire_for_db(db: &cozo::DbInstance) -> Result<std::sync::Arc<Self>> {
        let dir = store_dir_for_db(db);
        Self::acquire(&dir).with_context(|| format!("open vector store {}", dir.display()))
    }

    /// The store of database `db` for a command that only *removes* vectors: `Ok(None)` when it
    /// does not exist (vectors are created by indexing, so there is nothing to remove, and a
    /// remover must not create a store), the store when it does, and an error naming the store
    /// when it exists — or is named by `ARCHON_DOC_VECTOR_STORE_DIR` — but cannot be opened. A
    /// remover propagates that error rather than reporting a removal it did not make.
    pub fn existing_for_db(db: &cozo::DbInstance) -> Result<Option<std::sync::Arc<Self>>> {
        let dir = store_dir_for_db(db);
        if !config::store_is_named() && !dir.exists() {
            return Ok(None);
        }
        Self::acquire(&dir)
            .map(Some)
            .with_context(|| format!("open vector store {}", dir.display()))
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let root = path.as_ref().to_path_buf();
        std::fs::create_dir_all(&root)
            .with_context(|| format!("create vector store dir {}", root.display()))?;
        let mut options = Options::default();
        options.create_if_missing(true);
        options.set_max_open_files(256);
        options.increase_parallelism(config::num_parallelism());
        // Turn off RocksDB's periodic stats dump. Nothing reads what it writes
        // -- it only appends `rocksdb.stats` to the store's LOG file -- and it
        // is the single background task that has taken this process down on two
        // platforms.
        //
        // The name "periodic" is misleading, and that is what makes it
        // dangerous. `DBImpl::StartPeriodicTaskScheduler` registers it with
        // `run_immediately=true`, and `PeriodicTaskScheduler::Register` gives
        // the process's first registration an initial delay of
        // `initial_delay.fetch_add(1) % period`, which for the first one is
        // zero. So the dump does not wait out `stats_dump_period_sec`; it
        // starts on the shared timer thread the moment the first store in the
        // process is opened, and then races whatever the process does next.
        //
        // On Linux it lost that race against the exit sequence, ran after
        // RocksDB's own statics had been destroyed, read a null
        // `DBPropertyInfo*` out of the destroyed property-name map and died of
        // SIGSEGV at address 0x8; see the commentary in `cache.rs`.
        //
        // On Windows it deadlocks the exit drain instead. Captured live from a
        // hung process, both halves of the cycle:
        //
        //   main thread   exit -> execute_onexit_table, holding the CRT onexit
        //                 lock -> close_cached_stores_at_exit -> ~DBImpl ->
        //                 CloseHelper -> CancelPeriodicTaskScheduler ->
        //                 Timer::Cancel -> WaitForTaskCompleteIfNecessary,
        //                 waiting for the timer's in-flight task
        //   timer thread  Timer::Run -> DBImpl::DumpStats -> GetStringProperty
        //                 -> DumpCFMapStatsWriteStall -> first touch of a
        //                 function-local `static` -> atexit ->
        //                 register_onexit_function -> EnterCriticalSection,
        //                 waiting for the CRT onexit lock
        //
        // The task the drain waits on cannot finish, because finishing means
        // registering a destructor through the very lock the drain holds. The
        // process passes its tests, prints `ok`, and never exits -- which is
        // what `cargo nextest` reported as a 240s timeout on a test that had
        // already passed in half a second.
        //
        // Removing the task removes both. The timer thread is left with only
        // `kFlushInfoLog`, whose task is a `shutdown_initiated_` check and a
        // `LogFlush`: no lazily-initialised statics, so it never reaches
        // `atexit`, and nothing for the drain to wait on for long.
        // `stats_persist_period_sec` is disabled for the same reason -- its
        // task walks the same `GetStringProperty` path.
        options.set_stats_dump_period_sec(0);
        options.set_stats_persist_period_sec(0);
        let db = DB::open(&options, &root)
            .with_context(|| format!("open RocksDB vector store {}", root.display()))?;
        Ok(Self {
            db,
            root,
            snapshot_fence: Mutex::new(()),
        })
    }

    pub fn put_vectors(&self, rows: &[VectorWrite<'_>]) -> Result<usize> {
        for row in rows {
            validate_provider(row.provider)?;
        }
        if rows.is_empty() {
            return Ok(0);
        }
        let _snapshot_fence = self
            .snapshot_fence
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for provider in rows.iter().map(|row| row.provider).collect::<HashSet<_>>() {
            if self
                .db
                .get_pinned(reverse_id_marker_key(provider))?
                .is_none()
            {
                self.migrate_reverse_hnsw_ids(provider)?;
            }
        }
        let mut batch = WriteBatch::default();
        let mut written_keys = HashSet::new();
        let mut mutated_providers = HashSet::new();
        for row in rows {
            if row.embedding.is_empty() {
                continue;
            }
            let bytes = encode_vector(row.embedding);
            let vector_key = vector_key(row.provider, row.chunk_id);
            batch.put(&vector_key, &bytes);
            let hnsw_id = hnsw_id(row.chunk_id);
            batch.put(id_key(row.provider, row.chunk_id), hnsw_id.to_be_bytes());
            batch.put(
                reverse_id_key(row.provider, hnsw_id),
                row.chunk_id.as_bytes(),
            );
            batch.put(reverse_id_marker_key(row.provider), []);
            if !row.content_hash.is_empty() {
                batch.put(cache_key(row.provider, row.content_hash), &bytes);
            }
            written_keys.insert(vector_key);
            mutated_providers.insert(row.provider);
        }
        if written_keys.is_empty() {
            return Ok(0);
        }
        for provider in mutated_providers {
            let generation = generation::next(&self.db, provider)?;
            batch.put(generation::key(provider), generation::encode(generation));
        }
        self.db
            .write(batch)
            .context("write raw vectors to RocksDB vector store")?;
        Ok(written_keys.len())
    }

    /// Remove raw vectors and their HNSW id mappings for `chunk_ids`, across every provider.
    ///
    /// The content-addressed `cache/` entries are deliberately left in place: they are keyed by
    /// chunk content hash rather than chunk id, so they stay valid for any other document holding
    /// the same text, and a re-ingest of this document reuses them instead of re-embedding.
    pub fn delete_chunks(&self, chunk_ids: &[String]) -> Result<usize> {
        if chunk_ids.is_empty() {
            return Ok(0);
        }
        let targets = chunk_ids.iter().map(String::as_str).collect::<HashSet<_>>();
        let _snapshot_fence = self
            .snapshot_fence
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let prefix = vector_prefix(None);
        let mut batch = WriteBatch::default();
        let mut mutated_providers = HashSet::new();
        let mut removed = 0_usize;
        for item in self.db.prefix_iterator(prefix.as_bytes()) {
            let (key, _) = item.context("iterate RocksDB vector records")?;
            if !key.starts_with(prefix.as_bytes()) {
                break;
            }
            let Some((provider, chunk_id)) = parse_vector_key(&key) else {
                continue;
            };
            if !targets.contains(chunk_id.as_str()) {
                continue;
            }
            batch.delete(&key);
            batch.delete(id_key(&provider, &chunk_id));
            batch.delete(reverse_id_key(&provider, hnsw_id(&chunk_id)));
            mutated_providers.insert(provider);
            removed += 1;
        }
        if removed == 0 {
            return Ok(0);
        }
        // A persisted HNSW dump still contains the deleted ids. Bumping the generation makes the
        // manifest check in `search` reject that dump, so the deleted chunks stop consuming top-k
        // slots that would otherwise resolve to nothing.
        for provider in &mutated_providers {
            let generation = generation::next(&self.db, provider)?;
            batch.put(generation::key(provider), generation::encode(generation));
        }
        self.db
            .write(batch)
            .context("delete raw vectors from RocksDB vector store")?;
        Ok(removed)
    }

    pub fn has_vector(&self, provider: &str, chunk_id: &str) -> Result<bool> {
        validate_provider(provider)?;
        self.db
            .get_pinned(vector_key(provider, chunk_id))
            .context("read vector presence from RocksDB")
            .map(|value| value.is_some())
    }

    pub fn cached_embedding(&self, provider: &str, content_hash: &str) -> Result<Option<Vec<f32>>> {
        validate_provider(provider)?;
        if content_hash.is_empty() {
            return Ok(None);
        }
        self.db
            .get(cache_key(provider, content_hash))
            .context("read cached vector from RocksDB")?
            .map(|bytes| decode_vector(&bytes))
            .transpose()
    }

    pub fn count_vectors(&self, provider: Option<&str>) -> Result<usize> {
        validate_optional_provider(provider)?;
        self.count_prefix(&vector_prefix(provider))
    }

    /// Every provider that has vectors in this store, sorted and each once.
    ///
    /// Read from the id rows that sit beside the vectors, so no vector
    /// payload is decoded and the call stays cheap on a large store.
    pub fn providers_with_vectors(&self) -> Result<Vec<String>> {
        let prefix = format!("{ID_PREFIX}/");
        let mut providers = BTreeSet::new();
        for row in self.db.prefix_iterator(prefix.as_bytes()) {
            let (key, _) = row.context("iterate RocksDB id rows")?;
            let Some(rest) = key.strip_prefix(prefix.as_bytes()) else {
                break;
            };
            // `<provider>/<chunk id>`; a provider's name has no slash.
            let Some(slash) = rest.iter().position(|byte| *byte == b'/') else {
                continue;
            };
            let name = std::str::from_utf8(&rest[..slash])
                .context("decode a provider name from RocksDB id rows")?;
            providers.insert(name.to_string());
        }
        Ok(providers.into_iter().collect())
    }

    pub fn stats(&self, provider: Option<&str>) -> Result<VectorStoreStats> {
        validate_optional_provider(provider)?;
        Ok(VectorStoreStats {
            raw_vectors: self.count_prefix(&vector_prefix(provider))?,
            cache_entries: self.count_prefix(&cache_prefix(provider))?,
        })
    }

    pub fn build_hnsw(
        &self,
        provider: &str,
        dimension: usize,
        limit: Option<usize>,
    ) -> Result<HnswManifest> {
        validate_provider(provider)?;
        let _snapshot_fence = self
            .snapshot_fence
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let records = self.iter_records(Some(provider), limit)?;
        let provider_generation = generation::current(&self.db, provider)?;
        anyhow::ensure!(
            !records.is_empty(),
            "no raw vectors found for provider {provider}"
        );
        let mut hnsw = build_hnsw_index(&records, dimension)?;
        hnsw.set_searching_mode(true);
        let hnsw_dir = self.hnsw_dir(provider);
        std::fs::create_dir_all(&hnsw_dir)
            .with_context(|| format!("create HNSW dir {}", hnsw_dir.display()))?;
        let basename = hnsw_dump_basename(chrono::Utc::now());
        let dump_basename = hnsw
            .file_dump(&hnsw_dir, &basename)
            .context("dump Rust HNSW index")?;
        let manifest = HnswManifest {
            provider: provider.into(),
            dimension,
            vector_count: records.len(),
            dump_basename,
            created_at: chrono::Utc::now().to_rfc3339(),
            provider_generation: Some(provider_generation),
        };
        #[cfg(test)]
        anyhow::ensure!(
            !test_hooks::should_fail_hnsw_publication(),
            "forced HNSW publication failure"
        );
        self.write_hnsw_manifest(provider, &manifest)?;
        persisted_hnsw::clear_dir(&hnsw_dir);
        self.remove_superseded_hnsw_dumps(provider, &manifest.dump_basename)?;
        Ok(manifest)
    }

    pub fn latest_hnsw_manifest(&self, provider: &str) -> Result<Option<HnswManifest>> {
        validate_provider(provider)?;
        let path = self.hnsw_manifest_path(provider);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)
            .with_context(|| format!("read HNSW manifest {}", path.display()))?;
        let manifest: HnswManifest =
            serde_json::from_slice(&bytes).context("parse HNSW manifest")?;
        anyhow::ensure!(
            manifest.provider == provider,
            "HNSW manifest provider mismatch: expected {provider}, got {}",
            manifest.provider
        );
        Ok(Some(manifest))
    }

    fn iter_records(
        &self,
        provider: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<RawVectorRecord>> {
        let prefix = vector_prefix(provider);
        let mut records = Vec::new();
        for item in self.db.prefix_iterator(prefix.as_bytes()) {
            let (key, value) = item.context("iterate RocksDB vector records")?;
            if !key.starts_with(prefix.as_bytes()) {
                break;
            }
            let Some((provider, chunk_id)) = parse_vector_key(&key) else {
                continue;
            };
            records.push(RawVectorRecord {
                hnsw_id: hnsw_id(&chunk_id),
                chunk_id,
                provider,
                vector: decode_vector(&value)?,
            });
            if limit.is_some_and(|limit| records.len() >= limit) {
                break;
            }
        }
        Ok(records)
    }

    fn count_prefix(&self, prefix: &str) -> Result<usize> {
        let mut count = 0;
        for item in self.db.prefix_iterator(prefix.as_bytes()) {
            let (key, _) = item.context("iterate RocksDB prefix")?;
            if !key.starts_with(prefix.as_bytes()) {
                break;
            }
            count += 1;
        }
        Ok(count)
    }

    fn hnsw_dir(&self, provider: &str) -> PathBuf {
        self.root.join("hnsw").join(safe_provider(provider))
    }

    fn hnsw_manifest_path(&self, provider: &str) -> PathBuf {
        self.hnsw_dir(provider).join("manifest.json")
    }

    fn remove_superseded_hnsw_dumps(&self, provider: &str, current_basename: &str) -> Result<()> {
        let hnsw_dir = self.hnsw_dir(provider);
        for entry in std::fs::read_dir(&hnsw_dir)
            .with_context(|| format!("read HNSW dir {}", hnsw_dir.display()))?
        {
            let path = entry
                .with_context(|| format!("read HNSW dir entry {}", hnsw_dir.display()))?
                .path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let is_dump = name.ends_with(".hnsw.graph") || name.ends_with(".hnsw.data");
            if is_dump && !name.starts_with(&format!("{current_basename}.")) {
                std::fs::remove_file(&path)
                    .with_context(|| format!("remove superseded HNSW dump {}", path.display()))?;
            }
        }
        Ok(())
    }

    fn write_hnsw_manifest(&self, provider: &str, manifest: &HnswManifest) -> Result<()> {
        let path = self.hnsw_manifest_path(provider);
        let bytes = serde_json::to_vec_pretty(manifest)?;
        std::fs::write(&path, bytes)
            .with_context(|| format!("write HNSW manifest {}", path.display()))
    }
}

#[cfg(test)]
mod persisted_hnsw_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod top_k_tests;

#[cfg(test)]
mod rocksdb_compatibility_tests;
