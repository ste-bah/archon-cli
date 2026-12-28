//! The OpenAI-compatible provider takes its dimension from the server.

use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::embed::LocalEmbeddingProvider;
use crate::embed_openai::OpenAiCompatEmbeddingProvider;
use crate::models::ChunkArtifact;

const DIMENSION: usize = 384;

/// A local server that answers every embedding request with one
/// 384-number vector, for a model whose name says nothing of its size.
fn embedding_server() -> (tokio::runtime::Runtime, MockServer) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        let mut embedding = vec![0.0_f32; DIMENSION];
        embedding[0] = 1.0;
        Mock::given(method("POST"))
            .and(path("/v1/embeddings"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{"index": 0, "embedding": embedding}]
            })))
            .mount(&server)
            .await;
        server
    });
    (runtime, server)
}

fn provider(server: &MockServer) -> OpenAiCompatEmbeddingProvider {
    OpenAiCompatEmbeddingProvider::new(
        "test-key".into(),
        Some(format!("{}/v1", server.uri())),
        Some("local-small".into()),
        Duration::from_secs(5),
    )
    .unwrap()
}

#[test]
fn dimension_is_the_length_of_the_server_vectors() {
    let (_runtime, server) = embedding_server();

    assert_eq!(provider(&server).dimension(), DIMENSION);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn index_all_on_an_empty_store_takes_the_server_dimension() {
    let (_runtime, server) = embedding_server();
    let db = cozo::DbInstance::new("mem", "", Default::default()).unwrap();
    crate::schema::ensure_doc_schema(&db).unwrap();
    crate::embed::set_provider(Box::new(provider(&server)));
    crate::store::insert_chunk(
        &db,
        &ChunkArtifact {
            chunk_id: "server-dimension-chunk".into(),
            document_id: "doc-server-dimension".into(),
            artifact_id: "art-server-dimension".into(),
            chunk_index: 0,
            page_start: 1,
            page_end: 1,
            content: "a chunk for a 384-number model".into(),
            content_hash: "hash-server-dimension".into(),
            embedding_status: "pending".into(),
        },
    )
    .unwrap();

    let result = crate::retrieval::reindex_all(&db);
    crate::embed::clear_provider();

    let result = result.unwrap();
    assert_eq!((result.indexed, result.failed), (1, 0));
}
