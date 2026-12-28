//! A model change behind one backend must not reuse the old model's vectors.

use super::*;
use crate::retrieval::{RetrievalWeights, SearchMode, reindex_all, search_with_mode};

/// One backend serving different models, as the OpenAI-compatible provider
/// does: the backend name stays the same, the embedding space changes.
struct SpaceProvider {
    model: &'static str,
    dim: usize,
    workers: usize,
}

impl SpaceProvider {
    fn vector(&self) -> Vec<f32> {
        let mut vector = vec![0.0; self.dim];
        vector[0] = 1.0;
        vector
    }
}

impl LocalEmbeddingProvider for SpaceProvider {
    fn embed_chunks(&self, chunks: &[String]) -> Result<Vec<Vec<f32>>, DocsError> {
        Ok(chunks.iter().map(|_| self.vector()).collect())
    }

    fn embed_query(&self, _query: &str) -> Result<Vec<f32>, DocsError> {
        Ok(self.vector())
    }

    fn dimension(&self) -> usize {
        self.dim
    }

    fn backend_name(&self) -> &'static str {
        "openai-compatible"
    }

    fn embedding_space_id(&self) -> String {
        format!(
            "openai-compatible:http://127.0.0.1:9/v1/embeddings:{}",
            self.model
        )
    }

    fn max_embedding_workers(&self) -> usize {
        self.workers
    }
}

fn use_model(model: &'static str, dim: usize, workers: usize) {
    crate::embed::set_provider(Box::new(SpaceProvider {
        model,
        dim,
        workers,
    }));
}

fn space_db() -> DbInstance {
    let db = test_db();
    crate::schema::ensure_doc_schema(&db).unwrap();
    crate::schema::ensure_vec_schema(&db, 4, None).unwrap();
    insert_test_chunk(&db, "space-chunk", "the same text under two models");
    db
}

fn assert_model_change_embeds_again(workers: usize) {
    let db = space_db();
    use_model("model-a", 4, workers);
    let first = reindex_all(&db).unwrap();
    assert_eq!((first.indexed, first.cache_hits), (1, 0));

    use_model("model-b", 4, workers);
    let second = reindex_all(&db).unwrap();
    assert_eq!(
        second.cache_hits, 0,
        "model-b must not be handed model-a's vectors"
    );
    assert_eq!(second.indexed, 1);

    let third = reindex_all(&db).unwrap();
    assert_eq!(third.cache_hits, 1, "model-b reuses its own vectors");
}

#[test]
#[serial_test::serial(docs_global_state)]
fn serial_reindex_after_model_change_embeds_again() {
    assert_model_change_embeds_again(1);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn parallel_reindex_after_model_change_embeds_again() {
    assert_model_change_embeds_again(2);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn reindex_after_model_change_to_other_dimension_repairs_search() {
    let db = space_db();
    use_model("model-a", 4, 1);
    reindex_all(&db).unwrap();

    use_model("model-b", 6, 1);
    let result = reindex_all(&db).unwrap();
    assert_eq!((result.indexed, result.cache_hits), (1, 0));

    let found = search_with_mode(
        &db,
        "two models",
        5,
        SearchMode::Semantic,
        RetrievalWeights::default(),
    )
    .unwrap();
    let ids: Vec<_> = found
        .results
        .iter()
        .map(|hit| hit.chunk_id.as_str())
        .collect();
    assert_eq!(ids, ["space-chunk"]);
}
