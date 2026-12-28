//! `corpus-index search` (full-text search over clause quotes and claim texts) and the
//! traversal reads `clauses-for-chunk`, `evidence` and `edges-for`. Split out of
//! `corpus_index.rs`.

use anyhow::{Result, anyhow, bail};
use cozo::DbInstance;

use super::corpus_index::{datavalue_to_json, open_db};

/// `corpus-index search <query>`: FTS over clause quotes and claim texts.
pub(crate) fn search(query: String, kind: Option<String>, limit: usize) -> Result<()> {
    let (db, _path) = open_db()?;
    let q = fts_safe(&query);
    if q.is_empty() {
        bail!("query reduces to nothing after FTS sanitization: '{query}'");
    }
    let which = kind.as_deref().unwrap_or("all");
    if !matches!(which, "all" | "clauses" | "claims") {
        bail!("--kind must be clauses or claims (default: both)");
    }
    let stdout = std::io::stdout();
    let mut w = std::io::BufWriter::new(stdout.lock());
    let mut total = 0usize;
    if which != "claims" {
        total += fts_emit(
            &db,
            &mut w,
            "clause",
            "?[score, clause_id, source_id, normalized_quote, chunk_id, page_pdf] := \
             ~corpus_clauses:quote_fts {clause_id, source_id, normalized_quote, \
             chunk_id, page_pdf | query: $q, k: $k, score_kind: 'tf_idf', \
             bind_score: score} :order -score",
            &[
                "score",
                "clause_id",
                "source_id",
                "normalized_quote",
                "chunk_id",
                "page_pdf",
            ],
            &q,
            limit,
        )?;
    }
    if which != "clauses" {
        total += fts_emit(
            &db,
            &mut w,
            "claim",
            "?[score, claim_id, entry_id, claim_text, clause_refs_json] := \
             ~corpus_claims:text_fts {claim_id, entry_id, claim_text, \
             clause_refs_json | query: $q, k: $k, score_kind: 'tf_idf', \
             bind_score: score} :order -score",
            &[
                "score",
                "claim_id",
                "entry_id",
                "claim_text",
                "clause_refs_json",
            ],
            &q,
            limit,
        )?;
    }
    if total == 0 {
        eprintln!("no hits for '{q}'");
    }
    Ok(())
}

/// `corpus-index clauses-for-chunk <chunk_id>`: which index clauses anchor to a doc chunk.
pub(crate) fn clauses_for_chunk(chunk_id: String) -> Result<()> {
    let (db, _path) = open_db()?;
    let mut params = std::collections::BTreeMap::new();
    params.insert("id".to_string(), cozo::DataValue::from(chunk_id.as_str()));
    let out = db
        .run_script(
            "?[clause_id, source_id, normalized_quote, page_pdf] := \
             *corpus_clauses{clause_id, source_id, normalized_quote, chunk_id, \
             page_pdf}, chunk_id = $id",
            params,
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("clauses-for-chunk: {e}"))?;
    if out.rows.is_empty() {
        eprintln!("no index clauses anchor to chunk {chunk_id}");
    }
    for row in &out.rows {
        let mut obj = serde_json::Map::new();
        for (i, col) in ["clause_id", "source_id", "normalized_quote", "page_pdf"]
            .iter()
            .enumerate()
        {
            obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
        }
        println!("{}", serde_json::Value::Object(obj));
    }
    Ok(())
}

/// `corpus-index evidence <claim_id>`: one claim with the clauses that back it.
pub(crate) fn evidence(claim_id: String) -> Result<()> {
    let (db, _path) = open_db()?;
    let mut params = std::collections::BTreeMap::new();
    params.insert("id".to_string(), cozo::DataValue::from(claim_id.as_str()));
    let claim = db
        .run_script(
            "?[claim_id, entry_id, claim_text, claim_kind, clause_refs_json] := \
             *corpus_claims{claim_id, entry_id, claim_text, claim_kind, \
             clause_refs_json}, claim_id = $id",
            params,
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("evidence: {e}"))?;
    let Some(row) = claim.rows.first() else {
        bail!("claim '{claim_id}' not found");
    };
    let mut obj = serde_json::Map::new();
    obj.insert("kind".into(), serde_json::Value::String("claim".into()));
    for (i, col) in ["claim_id", "entry_id", "claim_text", "claim_kind"]
        .iter()
        .enumerate()
    {
        obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
    }
    println!("{}", serde_json::Value::Object(obj));
    let refs: Vec<String> = row[4]
        .get_str()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default();
    if refs.is_empty() {
        eprintln!("claim carries no clause refs (no verbatim evidence layer)");
        return Ok(());
    }
    let mut params = std::collections::BTreeMap::new();
    params.insert(
        "ids".to_string(),
        cozo::DataValue::List(
            refs.iter()
                .map(|i| cozo::DataValue::from(i.as_str()))
                .collect(),
        ),
    );
    let clauses = db
        .run_script(
            "?[clause_id, source_id, normalized_quote, quote, page_pdf, chunk_id] := \
             *corpus_clauses{clause_id, source_id, normalized_quote, quote, \
             page_pdf, chunk_id}, is_in(clause_id, $ids)",
            params,
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("evidence clauses: {e}"))?;
    for row in &clauses.rows {
        let mut obj = serde_json::Map::new();
        obj.insert("kind".into(), serde_json::Value::String("clause".into()));
        for (i, col) in [
            "clause_id",
            "source_id",
            "normalized_quote",
            "quote",
            "page_pdf",
            "chunk_id",
        ]
        .iter()
        .enumerate()
        {
            obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
        }
        println!("{}", serde_json::Value::Object(obj));
    }
    let found: std::collections::HashSet<String> = clauses
        .rows
        .iter()
        .filter_map(|r| r[0].get_str().map(String::from))
        .collect();
    for missing in refs.iter().filter(|r| !found.contains(*r)) {
        eprintln!("DANGLING clause ref: {missing}");
    }
    Ok(())
}

/// `corpus-index edges-for <id> [--limit]`: every edge touching an id.
pub(crate) fn edges_for(id: String, limit: usize) -> Result<()> {
    let (db, _path) = open_db()?;
    let mut params = std::collections::BTreeMap::new();
    params.insert("id".to_string(), cozo::DataValue::from(id.as_str()));
    // Two rules, one head: edges where the id is subject OR object.
    let out = db
        .run_script(
            "edges[edge_id, entry_id, subject_id, relation, object_id, note] := \
               *corpus_edges{edge_id, entry_id, subject_id, relation, object_id, note}, \
               subject_id = $id\n\
             edges[edge_id, entry_id, subject_id, relation, object_id, note] := \
               *corpus_edges{edge_id, entry_id, subject_id, relation, object_id, note}, \
               object_id = $id\n\
             ?[edge_id, entry_id, subject_id, relation, object_id, note] := \
               edges[edge_id, entry_id, subject_id, relation, object_id, note]",
            params,
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("edges-for: {e}"))?;
    if out.rows.is_empty() {
        eprintln!("no edges touch {id}");
        return Ok(());
    }
    // Resolve claim-endpoint texts in one batch for readability.
    let mut other_ids: Vec<String> = Vec::new();
    for row in &out.rows {
        for i in [2usize, 4] {
            if let Some(s) = row[i].get_str()
                && s != id
                && s.starts_with("claim-")
            {
                other_ids.push(s.to_string());
            }
        }
    }
    let mut texts: std::collections::HashMap<String, String> = Default::default();
    if !other_ids.is_empty() {
        let mut params = std::collections::BTreeMap::new();
        params.insert(
            "ids".to_string(),
            cozo::DataValue::List(
                other_ids
                    .iter()
                    .map(|i| cozo::DataValue::from(i.as_str()))
                    .collect(),
            ),
        );
        if let Ok(rows) = db.run_script(
            "?[claim_id, claim_text] := *corpus_claims{claim_id, claim_text}, \
             is_in(claim_id, $ids)",
            params,
            cozo::ScriptMutability::Immutable,
        ) {
            for r in rows.rows {
                if let (Some(cid), Some(t)) = (r[0].get_str(), r[1].get_str()) {
                    texts.insert(cid.to_string(), t.to_string());
                }
            }
        }
    }
    for row in out.rows.iter().take(limit) {
        let mut obj = serde_json::Map::new();
        for (i, col) in [
            "edge_id",
            "entry_id",
            "subject_id",
            "relation",
            "object_id",
            "note",
        ]
        .iter()
        .enumerate()
        {
            obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
        }
        let other = [row[2].get_str(), row[4].get_str()]
            .into_iter()
            .flatten()
            .find(|s| *s != id)
            .unwrap_or_default();
        if let Some(t) = texts.get(other) {
            obj.insert("other_text".into(), serde_json::Value::String(t.clone()));
        }
        println!("{}", serde_json::Value::Object(obj));
    }
    if out.rows.len() > limit {
        eprintln!("({} more; raise --limit)", out.rows.len() - limit);
    }
    Ok(())
}

/// Cozo's FTS parser treats punctuation (including hyphens) as syntax; strip to
/// lowercase alphanumeric terms. Local copy — archon-docs' helper is private and
/// still passes hyphens through (the known verify-quote parse gap).
fn fts_safe(query: &str) -> String {
    query
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .filter(|t| t.len() >= 2)
        .collect::<Vec<_>>()
        .join(" ")
}

fn fts_emit(
    db: &DbInstance,
    w: &mut impl std::io::Write,
    kind_label: &str,
    script: &str,
    cols: &[&str],
    q: &str,
    limit: usize,
) -> Result<usize> {
    let mut params = std::collections::BTreeMap::new();
    params.insert("q".to_string(), cozo::DataValue::from(q));
    params.insert("k".to_string(), cozo::DataValue::from(limit as i64));
    let out = db
        .run_script(script, params, cozo::ScriptMutability::Immutable)
        .map_err(|e| anyhow!("corpus-index search ({kind_label}): {e}"))?;
    for row in &out.rows {
        let mut obj = serde_json::Map::new();
        obj.insert(
            "kind".into(),
            serde_json::Value::String(kind_label.to_string()),
        );
        for (i, col) in cols.iter().enumerate() {
            obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
        }
        writeln!(w, "{}", serde_json::Value::Object(obj))?;
    }
    Ok(out.rows.len())
}
