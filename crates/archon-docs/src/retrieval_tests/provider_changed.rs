//! What search by meaning says when the store's vectors were made by another
//! embedding provider, and when the store has no vectors at all.
//!
//! Most tests run over each state that the old Cozo table `vec_text_chunks` can
//! be in ([`OLD_TABLES`]): an index run of this version makes it and leaves it
//! empty, a store of archon 1.9.3 has none. The vector store is a fresh temporary folder per test, set
//! through `ARCHON_DOC_VECTOR_STORE_DIR`, so no vectors carry over between
//! tests or into a developer's store.

use std::ffi::OsString;

use super::*;
use crate::retrieval::{RetrievalWeights, SearchMode, SearchResults, search_with_mode};
use crate::vector_store::{DocVectorStore, VectorWrite};

const QUERY_VECTOR: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// The old table: absent, or empty with vectors of this length. An index run
/// makes it once, with the length of the provider of that day, so after a
/// change of the provider the length is mostly not that of the query.
const OLD_TABLES: [Option<usize>; 3] = [None, Some(4), Some(8)];

/// The provider the search runs with. The fixtures hold no vector of it, so a
/// semantic search must explain the provider change instead of failing.
struct CurrentProvider;

impl LocalEmbeddingProvider for CurrentProvider {
    fn embed_chunks(&self, chunks: &[String]) -> Result<Vec<Vec<f32>>, DocsError> {
        Ok(chunks.iter().map(|_| QUERY_VECTOR.to_vec()).collect())
    }

    fn embed_query(&self, _query: &str) -> Result<Vec<f32>, DocsError> {
        Ok(QUERY_VECTOR.to_vec())
    }

    fn dimension(&self) -> usize {
        4
    }

    fn backend_name(&self) -> &'static str {
        "current-model"
    }
}

/// A memory database with the doc schema, a vector store of its own under a
/// fresh temporary folder, and the provider the search runs with.
struct Fixture {
    _temp: tempfile::TempDir,
    _vector_env: EnvGuard,
    _provider: crate::embed::ProviderStateGuard,
    db: DbInstance,
}

impl Fixture {
    fn new(old_table: Option<usize>) -> Self {
        let temp = tempfile::tempdir().expect("create provider-change fixture");
        let vector_env = EnvGuard::set("ARCHON_DOC_VECTOR_STORE_DIR", temp.path().join("vectors"));
        let provider = crate::embed::install_provider_for_test(Box::new(CurrentProvider));
        let db = test_db();
        crate::schema::ensure_doc_schema(&db).expect("create doc schema");
        if let Some(length) = old_table {
            crate::schema::ensure_vec_schema(&db, length, None).expect("create the old table");
        }
        Self {
            _temp: temp,
            _vector_env: vector_env,
            _provider: provider,
            db,
        }
    }

    fn insert_chunk(&self, chunk_id: &str, content: &str, embedding_status: &str) {
        insert_chunk(&self.db, chunk_id, content, embedding_status);
    }

    /// A vector in the old table, where archon kept them before the vector store.
    fn write_old_vector(&self, provider: &str, chunk_id: &str, embedding: &[f32]) {
        store::insert_chunk_embedding(&self.db, chunk_id, embedding, provider)
            .expect("write the old-table embedding");
    }

    fn search(&self, query: &str, mode: SearchMode) -> Result<SearchResults, DocsError> {
        search_with_mode(&self.db, query, 5, mode, RetrievalWeights::default())
    }

    /// What a search by meaning says in place of an answer, after it was seen
    /// that a hybrid search for the same word gives `word_result` and warns
    /// with the same sentence.
    fn explained(&self, query: &str, word_result: &str) -> DocsError {
        let error = self
            .search(query, SearchMode::Semantic)
            .expect_err("the store has no vector that answers");
        let hybrid = self
            .search(query, SearchMode::Hybrid)
            .expect("hybrid search falls back to word results");
        let found: Vec<_> = hybrid.results.iter().map(|r| &r.chunk_id).collect();
        assert_eq!(found, [word_result]);
        let warning = format!("semantic retrieval skipped: {error}");
        assert_eq!(hybrid.warnings, [warning]);
        error
    }

    /// Vectors of `provider` for the given chunks, written to the vector store
    /// the way indexing writes them, without the old Cozo table.
    fn write_vectors(&self, provider: &str, chunk_ids: &[&str]) {
        let hashes: Vec<String> = chunk_ids
            .iter()
            .map(|chunk_id| format!("hash-{chunk_id}"))
            .collect();
        let rows: Vec<VectorWrite<'_>> = chunk_ids
            .iter()
            .zip(&hashes)
            .map(|(chunk_id, hash)| VectorWrite {
                chunk_id,
                content_hash: hash,
                provider,
                embedding: &QUERY_VECTOR,
            })
            .collect();
        DocVectorStore::acquire_for_db(&self.db)
            .expect("open vector store")
            .put_vectors(&rows)
            .expect("write vectors");
    }
}

fn insert_chunk(db: &DbInstance, chunk_id: &str, content: &str, embedding_status: &str) {
    let chunk = ChunkArtifact {
        chunk_id: chunk_id.into(),
        document_id: format!("doc-{chunk_id}"),
        artifact_id: format!("art-{chunk_id}"),
        chunk_index: 0,
        page_start: 1,
        page_end: 1,
        content: content.into(),
        content_hash: format!("hash-{chunk_id}"),
        embedding_status: embedding_status.into(),
    };
    store::insert_chunk(db, &chunk).expect("insert chunk");
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_search_names_every_other_provider() {
    for old_table in OLD_TABLES {
        let fixture = Fixture::new(old_table);
        fixture.insert_chunk("chunk-alpha-1", "first content", "indexed");
        fixture.insert_chunk("chunk-alpha-2", "second content", "indexed");
        fixture.insert_chunk("chunk-beta-1", "the lantern by the door", "indexed");
        // beta is written first and alpha twice, so the fixed order and the
        // one-name-once rule come from the store, not from the write order. The
        // names carry a dash, which the store keeps as it is.
        fixture.write_vectors("beta-model", &["chunk-beta-1"]);
        fixture.write_vectors("alpha-model", &["chunk-alpha-1", "chunk-alpha-2"]);

        let error = fixture.explained("lantern", "chunk-beta-1");
        assert!(
            matches!(error, DocsError::VectorsFromAnotherProvider { .. }),
            "the error is its own variant, got: {error}"
        );
        assert_eq!(
            error.to_string(),
            "the vectors of this store were made by alpha-model, beta-model, and the current embedding provider is current-model. Run 'archon docs index --all' to make them again.",
            "{old_table:?}"
        );
    }
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_search_says_the_store_has_no_vectors() {
    for old_table in OLD_TABLES {
        let fixture = Fixture::new(old_table);
        fixture.insert_chunk("chunk-nowhere", "no vector was ever written", "indexed");

        let error = fixture.explained("vector", "chunk-nowhere");
        assert!(
            matches!(error, DocsError::NoVectors),
            "the error is its own variant, got: {error}"
        );
        assert_eq!(
            error.to_string(),
            "this store has no vectors. Run 'archon docs index --all' to make them.",
            "{old_table:?}"
        );
    }
}

/// The old table still has vectors, and they are of another length than the query.
#[test]
#[serial_test::serial(docs_global_state)]
fn old_vectors_of_another_length_do_not_end_a_search() {
    for (provider, said) in [
        (
            "old-model",
            "the vectors of this store were made by old-model, and the current embedding provider is current-model. Run 'archon docs index --all' to make them again.",
        ),
        (
            "current-model",
            "the vectors of this store were made by another model of current-model: they are longer or shorter than those of the current one. Run 'archon docs index --all' to make them again.",
        ),
    ] {
        let fixture = Fixture::new(Some(8));
        fixture.insert_chunk("chunk-legacy", "the lantern hung by the door", "indexed");
        fixture.write_old_vector(provider, "chunk-legacy", &[0.5; 8]);
        let error = fixture.explained("lantern", "chunk-legacy");
        assert_eq!(error.to_string(), said);

        // The command that the sentence names helps.
        let all = crate::indexing::IndexOptions {
            all: true,
            ..Default::default()
        };
        crate::indexing::index_chunks(&fixture.db, &all).expect("index all again");
        let found = fixture
            .search("lantern", SearchMode::Semantic)
            .expect("the new vector answers");
        assert_eq!(found.results.len(), 1);
    }
}

/// An index run may write the current provider's first vectors between the
/// search and the question why it found nothing.
#[test]
#[serial_test::serial(docs_global_state)]
fn the_current_provider_is_never_one_of_the_others() {
    let fixture = Fixture::new(Some(4));
    fixture.insert_chunk("chunk-lantern", "the lantern hung by the door", "indexed");
    let why = || crate::retrieval_semantic::why_no_vector_answered(&fixture.db, "current-model");
    fixture.write_vectors("current-model", &["chunk-lantern"]);
    assert!(why().is_none(), "there is nothing to explain");
    fixture.write_vectors("old-model", &["chunk-lantern"]);
    let Some(DocsError::VectorsFromAnotherProvider { providers, .. }) = why() else {
        panic!("another provider has vectors: {:?}", why());
    };
    assert_eq!(providers, "old-model");
}

/// Nobody knows what a vector store holds that does not open: the answer is
/// that of the old table, not a word about the store's vectors.
#[test]
#[serial_test::serial(docs_global_state)]
fn a_vector_store_that_does_not_open_is_not_called_empty() {
    let fixture = Fixture::new(None);
    fixture.insert_chunk("chunk-lantern", "the lantern hung by the door", "indexed");
    std::fs::write(fixture._temp.path().join("vectors"), "a file").expect("take the place");
    let error = fixture
        .search("lantern", SearchMode::Semantic)
        .expect_err("neither place has an answer");
    assert!(
        crate::retrieval_semantic::is_relation_not_found(&error),
        "{error}"
    );
}

/// The vectors are there, in the wrong folder: to make them all again would be
/// the dear way.
#[test]
#[serial_test::serial(docs_global_state)]
fn vectors_that_were_left_behind_are_not_to_be_made_again() {
    let temp = tempfile::tempdir().expect("a folder");
    let path = temp.path().join("archon-data.db");
    let _provider = crate::embed::install_provider_for_test(Box::new(CurrentProvider));
    let db = crate::acquire_docs_db(&path).expect("open a database on disk");
    crate::schema::ensure_vec_schema(&db, 4, None).expect("create the old table");
    let inner = crate::vector_store::store_dir_for_db(&db).join("doc-vector-store");
    let row = VectorWrite {
        chunk_id: "chunk-lantern",
        content_hash: "hash-chunk-lantern",
        provider: "current-model",
        embedding: &QUERY_VECTOR,
    };
    let old = DocVectorStore::open(&inner).expect("open the inner folder");
    old.put_vectors(&[row]).expect("write the vector");
    drop(old);
    insert_chunk(
        &db,
        "chunk-lantern",
        "the lantern hung by the door",
        "indexed",
    );

    let error = search_with_mode(
        &db,
        "lantern",
        5,
        SearchMode::Semantic,
        RetrievalWeights::default(),
    )
    .expect_err("the store beside the database has no vector");
    assert_eq!(
        error.to_string(),
        format!(
            "this store has no vectors, but an older vector folder still has some: {}. 'archon docs vector-status' says how to bring them back.",
            inner.display()
        )
    );
}

#[test]
#[serial_test::serial(docs_global_state)]
fn hybrid_keeps_the_old_warning_when_no_chunk_is_indexed() {
    let fixture = Fixture::new(Some(4));
    fixture.insert_chunk("chunk-pending", "not indexed yet", "pending");

    let results = search_with_mode(
        &fixture.db,
        "indexed",
        3,
        SearchMode::Hybrid,
        RetrievalWeights::default(),
    )
    .expect("hybrid search runs on");

    assert!(
        results
            .warnings
            .iter()
            .any(|warning| warning == "semantic retrieval skipped: no indexed vectors"),
        "the warning stays as it is, got {:?}",
        results.warnings
    );
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_store_with_only_the_old_table_still_searches() {
    let fixture = Fixture::new(Some(4));
    fixture.insert_chunk("chunk-legacy", "the lantern hung by the door", "indexed");
    fixture.write_old_vector("test-provider", "chunk-legacy", &[0.1, 0.9, 0.0, 0.0]);

    let results = search_with_mode(
        &fixture.db,
        "lantern",
        5,
        SearchMode::Semantic,
        RetrievalWeights::default(),
    )
    .expect("the old table answers the search");

    assert_eq!(results.results.len(), 1);
    assert_eq!(results.results[0].chunk_id, "chunk-legacy");
    assert!(
        !results
            .warnings
            .iter()
            .any(|warning| warning.starts_with("semantic retrieval skipped")),
        "no new warning is added: {:?}",
        results.warnings
    );
}

#[test]
#[serial_test::serial(docs_global_state)]
fn one_current_vector_among_old_ones_still_searches() {
    let fixture = Fixture::new(Some(4));
    fixture.insert_chunk("chunk-old-1", "first old content", "indexed");
    fixture.insert_chunk("chunk-old-2", "second old content", "indexed");
    fixture.insert_chunk("chunk-current", "the lantern hung by the door", "indexed");
    fixture.write_vectors("old-model", &["chunk-old-1", "chunk-old-2"]);
    fixture.write_vectors("current-model", &["chunk-current"]);

    let results = search_with_mode(
        &fixture.db,
        "lantern",
        5,
        SearchMode::Semantic,
        RetrievalWeights::default(),
    )
    .expect("the current provider's one vector answers the search");

    assert_eq!(results.results.len(), 1);
    assert_eq!(results.results[0].chunk_id, "chunk-current");
}

#[test]
fn only_the_cozo_missing_relation_message_counts_as_not_there() {
    use crate::errors::COZO_RELATION_NOT_FOUND;

    let missing = DocsError::Retrieval {
        message: format!("HNSW search failed: {COZO_RELATION_NOT_FOUND} 'vec_text_chunks'"),
    };
    assert!(crate::retrieval_semantic::is_relation_not_found(&missing));

    let other = DocsError::Retrieval {
        message: "RocksDB vector count failed: the disk is gone".into(),
    };
    assert!(!crate::retrieval_semantic::is_relation_not_found(&other));

    let elsewhere = DocsError::Validation {
        message: format!("a bad value: {COZO_RELATION_NOT_FOUND}"),
    };
    assert!(!crate::retrieval_semantic::is_relation_not_found(
        &elsewhere
    ));
}

struct EnvGuard {
    previous: Option<OsString>,
}

impl EnvGuard {
    fn set(key: &str, value: std::path::PathBuf) -> Self {
        let previous = std::env::var_os(key);
        // SAFETY: the serial test lock keeps this process-wide environment mutation isolated.
        unsafe { std::env::set_var(key, value) };
        Self { previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        // SAFETY: this is the paired restoration under the serial test lock.
        unsafe {
            match self.previous.take() {
                Some(value) => std::env::set_var("ARCHON_DOC_VECTOR_STORE_DIR", value),
                None => std::env::remove_var("ARCHON_DOC_VECTOR_STORE_DIR"),
            }
        }
    }
}
