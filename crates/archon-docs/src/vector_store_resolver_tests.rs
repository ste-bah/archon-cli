//! The writers, readers and removers of the raw vector store resolve it the same way.
//!
//! When the removers (`docs delete`, reprocess) and the writers (eager indexing during ingest)
//! resolve to different directories, a delete with the database anywhere but `<cwd>/.archon`
//! reports success and leaves every vector of the document behind, and a store that cannot be
//! opened is a log line, not an error.
//!
//! Each test opens a real SQLite database on disk (the in-memory databases of the other tests
//! have no configuration root, so they cannot show the split) and indexes through ingest's own
//! eager-indexing path with a two-dimensional provider: no model, no network.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cozo::DbInstance;

use crate::embed::LocalEmbeddingProvider;
use crate::errors::DocsError;
use crate::ingest::ingest_file_with_policy;
use crate::store;
use crate::vector_store::{DocVectorStore, config_root_for_db_path, store_dir_for_config_root};

const PROVIDER: &str = "resolver-test";
const STORE_ENV: &str = "ARCHON_DOC_VECTOR_STORE_DIR";

struct FixedProvider;

impl LocalEmbeddingProvider for FixedProvider {
    fn embed_chunks(&self, chunks: &[String]) -> Result<Vec<Vec<f32>>, DocsError> {
        Ok(chunks.iter().map(|_| vec![0.6, 0.8]).collect())
    }

    fn embed_query(&self, _query: &str) -> Result<Vec<f32>, DocsError> {
        Ok(vec![0.6, 0.8])
    }

    fn dimension(&self) -> usize {
        2
    }

    fn backend_name(&self) -> &'static str {
        PROVIDER
    }
}

/// A database at `<root>/elsewhere/archon-data.db`: outside any `.archon` directory, the shape
/// `ARCHON_DOCS_DB_PATH` gives it.
fn database_elsewhere(root: &Path) -> (PathBuf, Arc<DbInstance>) {
    let db_path = root.join("elsewhere").join("archon-data.db");
    fs::create_dir_all(db_path.parent().unwrap()).unwrap();
    let db = crate::acquire_docs_db(&db_path).unwrap();
    crate::schema::ensure_doc_schema(&db).unwrap();
    (db_path, db)
}

async fn ingest_note(db: &DbInstance, root: &Path) -> (String, Vec<String>) {
    let source = root.join("source");
    fs::create_dir_all(&source).unwrap();
    let path = source.join("note.md");
    fs::write(&path, "A note whose vector must leave with it.\n").unwrap();
    let policy = archon_policy::EffectivePolicy::default();
    let doc = ingest_file_with_policy(db, &path, &policy).await.unwrap();
    let chunk_ids = store::list_chunks_for_doc(db, &doc.document_id)
        .unwrap()
        .into_iter()
        .map(|chunk| chunk.chunk_id)
        .collect::<Vec<_>>();
    assert!(!chunk_ids.is_empty(), "the note must produce a chunk");
    (doc.document_id, chunk_ids)
}

fn vectors_held(store_dir: &Path, chunk_ids: &[String]) -> usize {
    let store = DocVectorStore::acquire(store_dir).unwrap();
    chunk_ids
        .iter()
        .filter(|chunk_id| store.has_vector(PROVIDER, chunk_id).unwrap())
        .count()
}

/// The database is outside the project and no store directory is named, so the store is the one
/// beside it. Ingest writes the vector there, a delete removes it from there and says so.
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn delete_removes_the_vector_ingest_wrote_when_the_database_lives_elsewhere() {
    assert!(
        std::env::var_os(STORE_ENV).is_none(),
        "{STORE_ENV} must be unset here"
    );
    let _provider = crate::embed::install_provider_for_test(Box::new(FixedProvider));
    let _hnsw = crate::vector_store::hnsw_state_guard();
    let root = tempfile::tempdir().unwrap();
    let (db_path, db) = database_elsewhere(root.path());
    let store_dir = store_dir_for_config_root(&config_root_for_db_path(&db_path));
    let (document_id, chunk_ids) = ingest_note(&db, root.path()).await;

    assert_eq!(
        vectors_held(&store_dir, &chunk_ids),
        chunk_ids.len(),
        "ingest must write the vectors to the store beside the database ({})",
        store_dir.display()
    );

    let deleted = crate::delete::delete_document(&db, &document_id).unwrap();

    assert_eq!(
        deleted.vectors,
        chunk_ids.len(),
        "the delete reports the vectors it removed"
    );
    assert_eq!(
        vectors_held(&store_dir, &chunk_ids),
        0,
        "the delete must remove the document's vectors from the store ingest wrote them to"
    );
    let left = DocVectorStore::acquire(&store_dir)
        .unwrap()
        .list_vector_chunk_ids()
        .unwrap();
    assert!(
        left.is_empty(),
        "vector-prune would report orphans: {left:?}"
    );
}

/// A store that exists and cannot be opened fails the delete and the reprocess with an error
/// that names it, and neither removes anything: the document and its chunks are still there.
// unix-only: the store is made unopenable with unix permission bits (`PermissionsExt`),
// which Windows does not have.
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn an_unopenable_store_fails_delete_and_reprocess_and_names_the_store() {
    use std::os::unix::fs::PermissionsExt;

    assert!(
        std::env::var_os(STORE_ENV).is_none(),
        "{STORE_ENV} must be unset here"
    );
    // No embedding provider: one left registered by an earlier test in this process makes ingest
    // index inline, which opens (and caches) the store before it is made unopenable below.
    crate::embed::clear_provider();
    let root = tempfile::tempdir().unwrap();
    let (db_path, db) = database_elsewhere(root.path());
    let (document_id, chunk_ids) = ingest_note(&db, root.path()).await;
    let store_dir = store_dir_for_config_root(&config_root_for_db_path(&db_path));
    assert!(
        !store_dir.exists(),
        "ingest must not have opened the store yet, or the delete reuses that handle: {}",
        store_dir.display()
    );
    fs::create_dir_all(&store_dir).unwrap();
    fs::set_permissions(&store_dir, fs::Permissions::from_mode(0o000)).unwrap();

    let delete = crate::delete::delete_document(&db, &document_id);
    let policy = archon_policy::EffectivePolicy::default();
    let reprocess =
        crate::reprocess::reprocess_document_with_policy(&db, &document_id, &policy).await;
    fs::set_permissions(&store_dir, fs::Permissions::from_mode(0o755)).unwrap();

    let named = store_dir.display().to_string();
    let delete_error =
        delete.expect_err("a delete must fail when its vector store cannot be opened");
    assert!(
        delete_error.to_string().contains(&named),
        "the delete error must name the store {named}: {delete_error}"
    );
    let reprocess_error = match reprocess {
        Ok(_) => panic!("a reprocess must fail when its vector store cannot be opened"),
        Err(error) => error,
    };
    assert!(
        reprocess_error.to_string().contains(&named),
        "the reprocess error must name the store {named}: {reprocess_error}"
    );
    assert!(
        store::get_doc_source(&db, &document_id).unwrap().is_some(),
        "a failed delete must leave the document registered"
    );
    let chunks_after = store::list_chunks_for_doc(&db, &document_id).unwrap();
    assert_eq!(
        chunks_after
            .iter()
            .map(|chunk| chunk.chunk_id.clone())
            .collect::<Vec<_>>(),
        chunk_ids,
        "a failed delete or reprocess must leave the document's chunks in place"
    );
}

/// `ARCHON_DOC_VECTOR_STORE_DIR` names the store for every writer, reader and remover: ingest
/// writes there, semantic search reads there, a delete removes from there, and no store appears
/// beside the database.
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_named_store_is_the_only_store_writers_readers_and_removers_use() {
    let _provider = crate::embed::install_provider_for_test(Box::new(FixedProvider));
    let _hnsw = crate::vector_store::hnsw_state_guard();
    let root = tempfile::tempdir().unwrap();
    let named = root.path().join("named-vectors");
    let _env = EnvGuard::set(STORE_ENV, &named);
    let (db_path, db) = database_elsewhere(root.path());
    let beside_db = config_root_for_db_path(&db_path).join("doc-vector-store");
    let (document_id, chunk_ids) = ingest_note(&db, root.path()).await;

    assert_eq!(
        vectors_held(&named, &chunk_ids),
        chunk_ids.len(),
        "ingest writes to the named store"
    );
    let hits = crate::retrieval::search_with_mode(
        &db,
        "vector",
        5,
        crate::retrieval::SearchMode::Semantic,
        crate::retrieval::RetrievalWeights::default(),
    )
    .unwrap();
    assert!(
        hits.results
            .iter()
            .any(|hit| chunk_ids.contains(&hit.chunk_id)),
        "semantic search must read the named store: {:?}",
        hits.results
            .iter()
            .map(|hit| &hit.chunk_id)
            .collect::<Vec<_>>()
    );

    let deleted = crate::delete::delete_document(&db, &document_id).unwrap();

    assert_eq!(deleted.vectors, chunk_ids.len());
    assert_eq!(
        vectors_held(&named, &chunk_ids),
        0,
        "the delete removes from the named store"
    );
    assert!(
        !beside_db.exists(),
        "nothing may create a store beside the database when one is named: {}",
        beside_db.display()
    );
}

struct EnvGuard {
    key: &'static str,
    previous: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &Path) -> Self {
        let previous = std::env::var_os(key);
        // SAFETY: the docs_global_state serial lock keeps this process-wide mutation isolated.
        unsafe { std::env::set_var(key, value) };
        Self { key, previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        // SAFETY: the paired restoration, still under the serial lock.
        unsafe {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }
}
