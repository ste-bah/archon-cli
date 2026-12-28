use std::collections::BTreeMap;

use cozo::{DataValue, DbInstance, ScriptMutability, Vector};

use crate::embed::{get_provider, init_default_provider};
use crate::errors::DocsError;
use crate::retrieval::SearchResult;
use crate::store;
use crate::vector_store::{DocVectorStore, left_behind_vectors};

#[derive(Debug)]
pub(crate) struct SemanticSearch {
    pub(crate) results: Vec<SearchResult>,
    pub(crate) query_embedding_norm: f64,
}

pub(crate) fn semantic_search_with_norm(
    db: &DbInstance,
    query: &str,
    top_k: usize,
) -> Result<SemanticSearch, DocsError> {
    let provider = get_or_init_provider().ok_or_else(|| DocsError::ModelNotConfigured {
        message: "no embedding provider configured. Run 'archon docs model-status' for details."
            .into(),
    })?;
    let provider_name = provider.backend_name();
    let query_vec = provider.embed_query(query)?;
    let query_embedding_norm = l2_norm(&query_vec);
    let results = hnsw_search(db, provider_name, &query_vec, top_k)?;
    Ok(SemanticSearch {
        results,
        query_embedding_norm,
    })
}

fn get_or_init_provider() -> Option<std::sync::Arc<dyn crate::embed::LocalEmbeddingProvider>> {
    if get_provider().is_none()
        && let Err(error) = init_default_provider()
    {
        tracing::warn!(%error, "docs embedding provider not available");
    }
    get_provider()
}

fn l2_norm(values: &[f32]) -> f64 {
    values
        .iter()
        .map(|value| {
            let value = f64::from(*value);
            value * value
        })
        .sum::<f64>()
        .sqrt()
}

fn hnsw_search(
    db: &DbInstance,
    provider_name: &str,
    query_vec: &[f32],
    top_k: usize,
) -> Result<Vec<SearchResult>, DocsError> {
    if let Some(results) = rocksdb_hnsw_search(db, provider_name, query_vec, top_k)? {
        return Ok(results);
    }
    // An index run of this version makes the old table and leaves it empty, so
    // an answer with nothing in it says as little as a table that is not there.
    // Only then is it worth a look why: the store may hold vectors of other
    // providers, or none at all.
    let answer = legacy_cozo_hnsw_search(db, query_vec, top_k);
    let unexplained = match &answer {
        Ok(results) => results.is_empty(),
        Err(error) => is_relation_not_found(error) || is_of_another_length(error),
    };
    if unexplained && let Some(why) = why_no_vector_answered(db, provider_name) {
        return Err(why);
    }
    answer
}

/// True when Cozo says a relation is not there. Only that message means the
/// old table does not exist; every other failure of the old table stays an
/// error and reaches the user unchanged.
pub(crate) fn is_relation_not_found(error: &DocsError) -> bool {
    matches!(
        error,
        DocsError::Retrieval { message }
            if message.contains(crate::errors::COZO_RELATION_NOT_FOUND)
    )
}

/// True when Cozo says that the old table has vectors of another length than
/// the query. It says so of an empty table too.
fn is_of_another_length(error: &DocsError) -> bool {
    matches!(
        error,
        DocsError::Retrieval { message }
            if message.contains(crate::errors::COZO_VECTOR_LENGTH_MISMATCH)
    )
}

/// Why a search by meaning found nothing in the vector store and nothing in the
/// old table: the providers the store's vectors belong to, the folder where
/// they were left behind, or that there are none. `None` when the vector store
/// cannot be read, or has vectors of the current provider by now: then the
/// answer of the search is the better one.
pub(crate) fn why_no_vector_answered(db: &DbInstance, provider_name: &str) -> Option<DocsError> {
    let providers = DocVectorStore::acquire_for_db(db)
        .and_then(|store| store.providers_with_vectors())
        .ok()?;
    let made_by = |providers: String| DocsError::VectorsFromAnotherProvider {
        providers,
        provider: provider_name.to_string(),
    };
    let others: Vec<&str> = providers
        .iter()
        .map(String::as_str)
        .filter(|name| *name != provider_name)
        .collect();
    if !others.is_empty() {
        return Some(made_by(others.join(", ")));
    }
    if !providers.is_empty() {
        return None;
    }
    match provider_in_the_old_table(db) {
        Some(provider) if provider == provider_name => {
            return Some(DocsError::VectorsFromAnotherModel { provider });
        }
        Some(provider) => return Some(made_by(provider)),
        None => {}
    }
    let left_behind = std::env::current_dir()
        .ok()
        .and_then(|working_dir| left_behind_vectors(db, &working_dir).ok().flatten());
    Some(match left_behind {
        Some(old) => DocsError::VectorsLeftBehind {
            folder: old.old_dir.display().to_string(),
        },
        None => DocsError::NoVectors,
    })
}

/// Who made a vector of the old table; `None` when it is empty or not there.
fn provider_in_the_old_table(db: &DbInstance) -> Option<String> {
    let rows = crate::cozo_retry::run_script_guarded(
        db,
        "?[provider] := *vec_text_chunks{provider} :limit 1",
        Default::default(),
        ScriptMutability::Immutable,
        "who made the old vectors",
    )
    .ok()?;
    Some(rows.rows.first()?[0].get_str()?.to_string())
}

fn rocksdb_hnsw_search(
    db: &DbInstance,
    provider_name: &str,
    query_vec: &[f32],
    top_k: usize,
) -> Result<Option<Vec<SearchResult>>, DocsError> {
    let vector_store = match DocVectorStore::acquire_for_db(db) {
        Ok(store) => store,
        Err(error) => {
            tracing::warn!(%error, "RocksDB vector store unavailable; trying legacy Cozo HNSW");
            return Ok(None);
        }
    };
    let raw_count = vector_store
        .count_vectors(Some(provider_name))
        .map_err(|e| DocsError::Retrieval {
            message: format!("RocksDB vector count failed: {e}"),
        })?;
    if raw_count == 0 {
        return Ok(None);
    }
    let hits = vector_store
        .search_persisted_first(provider_name, query_vec, top_k, 50, None)
        .map_err(|e| DocsError::Retrieval {
            message: format!("Rust-HNSW search failed: {e}"),
        })?;
    let mut search_results = resolve_vector_hits(
        db,
        hits.into_iter()
            .map(|hit| (hit.chunk_id, f64::from(hit.distance))),
    )?;
    sort_by_distance(&mut search_results);
    Ok(Some(search_results))
}

fn legacy_cozo_hnsw_search(
    db: &DbInstance,
    query_vec: &[f32],
    top_k: usize,
) -> Result<Vec<SearchResult>, DocsError> {
    let arr = ndarray::Array1::from_vec(query_vec.to_vec());
    let mut params = BTreeMap::new();
    params.insert("query".to_string(), DataValue::Vec(Vector::F32(arr)));
    params.insert("k".to_string(), DataValue::from(top_k as i64));

    let script = "?[chunk_id, distance] := ~vec_text_chunks:chunk_embedding_idx{
            chunk_id,
            |
            query: $query,
            k: $k,
            ef: 50,
            bind_distance: distance
        }";

    let result = crate::cozo_retry::run_script_guarded(
        db,
        script,
        params,
        ScriptMutability::Immutable,
        "legacy cozo hnsw search",
    )
    .map_err(|e| DocsError::Retrieval {
        message: format!("HNSW search failed: {e}"),
    })?;

    let mut search_results = resolve_vector_hits(
        db,
        result.rows.iter().map(|row| {
            (
                row[0].get_str().unwrap_or("").to_string(),
                row[1].get_float().unwrap_or(1.0),
            )
        }),
    )?;
    sort_by_distance(&mut search_results);
    Ok(search_results)
}

fn resolve_vector_hits(
    db: &DbInstance,
    hits: impl IntoIterator<Item = (String, f64)>,
) -> Result<Vec<SearchResult>, DocsError> {
    let mut search_results = Vec::new();
    for (chunk_id, distance) in hits {
        let chunk = match store::get_chunk_by_id(db, &chunk_id).map_err(|e| DocsError::Retrieval {
            message: e.to_string(),
        }) {
            Ok(Some(c)) => c,
            Ok(None) => {
                tracing::warn!(chunk_id = %chunk_id, "HNSW returned chunk_id not found in doc_chunks");
                continue;
            }
            Err(e) => {
                tracing::warn!(chunk_id = %chunk_id, error = %e, "failed to resolve chunk");
                continue;
            }
        };

        let semantic_score = 1.0 - distance / 2.0;
        search_results.push(SearchResult {
            score: semantic_score,
            distance,
            chunk_id,
            document_id: chunk.document_id,
            content: chunk.content,
            page_start: chunk.page_start,
            page_end: chunk.page_end,
            exact_score: 0.0,
            semantic_score,
        });
    }
    Ok(search_results)
}

fn sort_by_distance(search_results: &mut [SearchResult]) {
    search_results.sort_by(|a, b| {
        a.distance
            .partial_cmp(&b.distance)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}
