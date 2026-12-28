//! Corpus-index relations: the claim/clause-level research index (index-overhaul C1).
//!
//! Seven `corpus_*` relations hold the CLAIM / CLAUSE / EDGE / TENSION / TERM / SOURCE /
//! GROUP record model of the final overhaul plan (spec of record: the draft plan's §3–§6
//! as amended by `phase1-final-plan/01-FINAL-OVERHAUL-PLAN.md` and the three 2026-07-29
//! rulings), plus `corpus_imports` as the import audit trail.
//!
//! Design constraints honored here:
//! - **Cozo has no `ALTER`** — the column set is a redo cost, designed once. Complex
//!   sub-objects are carried as `*_json` String columns (validated JSON) so a vocabulary
//!   evolution is a value change, not a schema change.
//! - **Decision 1 (2026-07-29):** the exact span is ALWAYS stored on CLAUSE rows;
//!   `rights_tier` + `redact_on_render` govern display, never storage.
//! - **C2 byte-vs-char rule:** offset columns are named `span_start`/`span_end` with an
//!   explicit `offset_semantics` column (`"utf8-byte"` or `"codepoint"`) — never a
//!   `char_*` name holding bytes (`doc_chunk_blocks` is the cautionary case). The
//!   [`offsets`] module is the single conversion point.
//! - **Writes** go through the archon-cozo guard (single-writer lock + SQLITE_BUSY
//!   retry) in batched multi-row puts — never one transaction per row.

use std::collections::BTreeMap;
use std::path::Path;

use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::errors::KnowledgeError;

type Result<T> = std::result::Result<T, KnowledgeError>;

pub const CORPUS_SCHEMA_VERSION: &str = "corpus-v1";

// ─── Relation DDL ───────────────────────────────────────────────────────────────────────

pub const CORPUS_SOURCES_SCHEMA: &str = r#":create corpus_sources {
    source_id: String =>
    doc_id: String,
    archon_document_id: String,
    sha256: String,
    edition_key: String,
    bibliography_json: String,
    verified_bibliography: Bool,
    rights_tier: String,
    text_layer_json: String,
    page_offset_map_json: String,
    text_quality: String,
    entry_profile: String,
    created_at: String,
    schema_version: String
}"#;

pub const CORPUS_CLAUSES_SCHEMA: &str = r#":create corpus_clauses {
    clause_id: String =>
    source_id: String,
    text_layer_id: String,
    span_start: Int,
    span_end: Int,
    offset_semantics: String,
    sentence_index: Int,
    line_start: Int,
    line_end: Int,
    page_pdf: Int,
    page_printed: Int,
    citation_address_json: String,
    quote: String,
    quote_sha256: String,
    quote_word_count: Int,
    normalized_quote: String,
    rights_tier: String,
    redact_on_render: Bool,
    bbox_json: String,
    extraction_probe_json: String,
    chunk_id: String,
    created_at: String,
    schema_version: String
}"#;

pub const CORPUS_CLAIMS_SCHEMA: &str = r#":create corpus_claims {
    claim_id: String =>
    entry_id: String,
    unit_id: String,
    claim_text: String,
    claim_kind: String,
    scope: String,
    stance: String,
    support_tier: String,
    evidence_type: String,
    strength_rationale: String,
    provenance: String,
    locus_json: String,
    clause_refs_json: String,
    verbatim_ref_json: String,
    premises_json: String,
    supports_json: String,
    supported_by_json: String,
    contests_json: String,
    contested_by_json: String,
    tension_ids_json: String,
    cites_primary_json: String,
    cites_secondary_json: String,
    implicit_citations_json: String,
    interlocutors_json: String,
    coined_terms_json: String,
    flag_present: Bool,
    flag_text: String,
    disposition: String,
    analytic_anchor_json: String,
    volatility_json: String,
    remediation_json: String,
    use_scope: String,
    derivation: String,
    confidence: String,
    needs_human_review: Bool,
    build_provenance_json: String,
    created_at: String,
    schema_version: String
}"#;

pub const CORPUS_EDGES_SCHEMA: &str = r#":create corpus_edges {
    edge_id: String =>
    entry_id: String,
    subject_id: String,
    relation: String,
    object_id: String,
    locator_json: String,
    provenance: String,
    support_tier: String,
    deriving_unit: String,
    note: String,
    created_at: String,
    schema_version: String
}"#;

pub const CORPUS_TENSIONS_SCHEMA: &str = r#":create corpus_tensions {
    tension_id: String =>
    entry_id: String,
    node_a_id: String,
    node_a_label: String,
    node_b_id: String,
    node_b_label: String,
    relation: String,
    directed: Bool,
    evidence_locus_a: String,
    evidence_locus_b: String,
    description: String,
    unit_ids_json: String,
    claim_ids_json: String,
    created_at: String,
    schema_version: String
}"#;

pub const CORPUS_TERMS_SCHEMA: &str = r#":create corpus_terms {
    term_id: String =>
    canonical: String,
    variants_json: String,
    language: String,
    transliteration: String,
    first_locus: String,
    definition_claim_id: String,
    created_at: String,
    schema_version: String
}"#;

pub const CORPUS_GROUPS_SCHEMA: &str = r#":create corpus_groups {
    group_id: String =>
    kind: String,
    entry_ids_json: String,
    payload_json: String,
    created_at: String,
    schema_version: String
}"#;

pub const CORPUS_IMPORTS_SCHEMA: &str = r#":create corpus_imports {
    import_id: String =>
    source_kind: String,
    source_path: String,
    rows_in: Int,
    rows_written: Int,
    rows_quarantined: Int,
    quarantine_path: String,
    started_at: String,
    finished_at: String,
    tool: String
}"#;

/// FTS over the verbatim evidence layer. Until 2026-08-06 the corpus index had NO
/// search surface at all (dump + exact-key show only) — an orphaned clause was
/// undiscoverable by any text query, which is how phf-fcm-0573 stayed invisible.
pub const CORPUS_CLAUSES_FTS: &str = r#"::fts create corpus_clauses:quote_fts {
    extractor: normalized_quote,
    extract_filter: normalized_quote != "",
    tokenizer: Simple,
    filters: [Lowercase, Stemmer('english'), Stopwords('en')],
}"#;

pub const CORPUS_CLAIMS_FTS: &str = r#"::fts create corpus_claims:text_fts {
    extractor: claim_text,
    extract_filter: claim_text != "",
    tokenizer: Simple,
    filters: [Lowercase, Stemmer('english'), Stopwords('en')],
}"#;

/// Create every corpus relation (idempotent: "already exists" is swallowed, everything
/// else errors — the same discipline as `ensure_knowledge_schema`).
pub fn ensure_corpus_schema(db: &DbInstance) -> Result<()> {
    for script in [
        CORPUS_SOURCES_SCHEMA,
        CORPUS_CLAUSES_SCHEMA,
        CORPUS_CLAIMS_SCHEMA,
        CORPUS_EDGES_SCHEMA,
        CORPUS_TENSIONS_SCHEMA,
        CORPUS_TERMS_SCHEMA,
        CORPUS_GROUPS_SCHEMA,
        CORPUS_IMPORTS_SCHEMA,
        CORPUS_CLAUSES_FTS,
        CORPUS_CLAIMS_FTS,
    ] {
        run_create(db, script)?;
    }
    Ok(())
}

fn run_create(db: &DbInstance, script: &str) -> Result<()> {
    match db.run_script(script, Default::default(), ScriptMutability::Mutable) {
        Ok(_) => Ok(()),
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("already exists") || msg.contains("conflicts with an existing") {
                Ok(())
            } else {
                Err(KnowledgeError::Schema(msg))
            }
        }
    }
}

// ─── Column specs (single source of truth for import + validation) ─────────────────────

mod spec;
pub use spec::{
    ALL_KINDS, ColTy, RelationSpec, SPEC_CLAIMS, SPEC_CLAUSES, SPEC_EDGES, SPEC_GROUPS,
    SPEC_SOURCES, SPEC_TENSIONS, SPEC_TERMS, spec_for_kind,
};

// ─── Row conversion + batched writer ────────────────────────────────────────────────────

/// Convert one JSON object into a DataValue row in the spec's column order.
/// Missing optional columns default (Str→"", Int→-1, Bool→false, Json→"null");
/// a missing KEY or `required` column, or a type mismatch, is an error (→ quarantine).
pub fn row_from_json(
    spec: &RelationSpec,
    obj: &serde_json::Value,
) -> std::result::Result<DataValue, String> {
    let map = obj
        .as_object()
        .ok_or_else(|| "record is not a JSON object".to_string())?;
    // Unknown fields are an error, not a silent drop (the audit's `extra`-slot lesson —
    // P17 — inverted: the intermediate must MATCH the contract, not lose data into it).
    for k in map.keys() {
        if !spec.columns.iter().any(|(c, _)| c == k) {
            return Err(format!("unknown field '{k}' for {}", spec.relation));
        }
    }
    let mut out: Vec<DataValue> = Vec::with_capacity(spec.columns.len());
    for (col, ty) in spec.columns {
        let v = map.get(*col);
        let is_key = *col == spec.key;
        let is_required = is_key || spec.required.contains(col);
        match v {
            None | Some(serde_json::Value::Null) => {
                if is_required {
                    return Err(format!("missing required field '{col}'"));
                }
                out.push(match ty {
                    ColTy::Str => DataValue::from(""),
                    ColTy::Int => DataValue::from(-1i64),
                    ColTy::Bool => DataValue::from(false),
                    ColTy::Json => DataValue::from("null"),
                });
            }
            Some(val) => match ty {
                ColTy::Str => {
                    let s = val
                        .as_str()
                        .ok_or_else(|| format!("field '{col}' must be a string"))?;
                    if is_required && s.trim().is_empty() {
                        return Err(format!("required field '{col}' is empty"));
                    }
                    out.push(DataValue::from(s));
                }
                ColTy::Int => {
                    let n = val
                        .as_i64()
                        .ok_or_else(|| format!("field '{col}' must be an integer"))?;
                    out.push(DataValue::from(n));
                }
                ColTy::Bool => {
                    let b = val
                        .as_bool()
                        .ok_or_else(|| format!("field '{col}' must be a boolean"))?;
                    out.push(DataValue::from(b));
                }
                ColTy::Json => {
                    // Accept either a JSON value (stored serialized) or a pre-serialized
                    // string that must itself parse as JSON.
                    let s = match val {
                        serde_json::Value::String(s) => {
                            serde_json::from_str::<serde_json::Value>(s)
                                .map_err(|e| format!("field '{col}' is not valid JSON: {e}"))?;
                            s.clone()
                        }
                        other => other.to_string(),
                    };
                    out.push(DataValue::from(s.as_str()));
                }
            },
        }
    }
    Ok(DataValue::List(out))
}

/// Batched multi-row :put through the archon-cozo guard. `db_path` (when known) scopes
/// the cross-process write lock; in-memory test DBs pass `None`.
pub fn put_rows(
    db: &DbInstance,
    db_path: Option<&Path>,
    spec: &RelationSpec,
    rows: Vec<DataValue>,
) -> Result<usize> {
    if rows.is_empty() {
        return Ok(0);
    }
    let names: Vec<&str> = spec.columns.iter().map(|(c, _)| *c).collect();
    let head = names.join(", ");
    let non_key: Vec<&str> = names.iter().skip(1).copied().collect();
    let script = format!(
        "?[{head}] <- $rows :put {} {{ {} => {} }}",
        spec.relation,
        spec.key,
        non_key.join(", ")
    );
    let mut config = archon_cozo::CozoGuardConfig::default();
    if let Some(p) = db_path {
        config.write_lock_path = Some(archon_cozo::write_lock_path_for_db(p));
    }
    let n = rows.len();
    let mut params = BTreeMap::new();
    params.insert("rows".to_string(), DataValue::List(rows));
    archon_cozo::run_script_guarded(
        db,
        &script,
        params,
        ScriptMutability::Mutable,
        &format!("put {}", spec.relation),
        &config,
    )
    .map_err(|e| KnowledgeError::Schema(format!("put {} failed: {e}", spec.relation)))?;
    Ok(n)
}

/// Guarded batched :rm by key. Cozo's :rm on a missing key is a silent
/// no-op, so callers that need existence semantics must check first (the CLI
/// handler verifies the records before removing). Returns the number of keys
/// submitted.
pub fn remove_rows(
    db: &DbInstance,
    db_path: Option<&Path>,
    spec: &RelationSpec,
    key_values: &[String],
) -> Result<usize> {
    if key_values.is_empty() {
        return Ok(0);
    }
    let script = format!(
        "?[{k}] <- $rows :rm {} {{ {k} }}",
        spec.relation,
        k = spec.key
    );
    let mut config = archon_cozo::CozoGuardConfig::default();
    if let Some(p) = db_path {
        config.write_lock_path = Some(archon_cozo::write_lock_path_for_db(p));
    }
    let rows: Vec<DataValue> = key_values
        .iter()
        .map(|k| DataValue::List(vec![DataValue::from(k.as_str())]))
        .collect();
    let mut params = BTreeMap::new();
    params.insert("rows".to_string(), DataValue::List(rows));
    archon_cozo::run_script_guarded(
        db,
        &script,
        params,
        ScriptMutability::Mutable,
        &format!("rm {}", spec.relation),
        &config,
    )
    .map_err(|e| KnowledgeError::Schema(format!("rm {} failed: {e}", spec.relation)))?;
    Ok(key_values.len())
}

/// Single-row convenience wrapper over [`remove_rows`].
pub fn remove_row(
    db: &DbInstance,
    db_path: Option<&Path>,
    spec: &RelationSpec,
    key_value: &str,
) -> Result<()> {
    remove_rows(db, db_path, spec, &[key_value.to_string()]).map(|_| ())
}

/// Row count of one corpus relation.
pub fn count_rows(db: &DbInstance, relation: &str) -> Result<i64> {
    let script = format!(
        "?[count(k)] := *{relation}{{ {k}: k }}",
        k = match relation {
            "corpus_sources" => "source_id",
            "corpus_clauses" => "clause_id",
            "corpus_claims" => "claim_id",
            "corpus_edges" => "edge_id",
            "corpus_tensions" => "tension_id",
            "corpus_terms" => "term_id",
            "corpus_groups" => "group_id",
            "corpus_imports" => "import_id",
            other => return Err(KnowledgeError::Schema(format!("unknown relation {other}"))),
        }
    );
    let out = db
        .run_script(&script, Default::default(), ScriptMutability::Immutable)
        .map_err(|e| KnowledgeError::Schema(format!("count {relation}: {e}")))?;
    Ok(out
        .rows
        .first()
        .and_then(|r| r.first())
        .and_then(|v| v.get_int())
        .unwrap_or(0))
}

/// Record an import in the audit trail.
#[allow(clippy::too_many_arguments)]
pub fn record_import(
    db: &DbInstance,
    db_path: Option<&Path>,
    import_id: &str,
    source_kind: &str,
    source_path: &str,
    rows_in: i64,
    rows_written: i64,
    rows_quarantined: i64,
    quarantine_path: &str,
    started_at: &str,
    finished_at: &str,
) -> Result<()> {
    let row = DataValue::List(vec![
        DataValue::from(import_id),
        DataValue::from(source_kind),
        DataValue::from(source_path),
        DataValue::from(rows_in),
        DataValue::from(rows_written),
        DataValue::from(rows_quarantined),
        DataValue::from(quarantine_path),
        DataValue::from(started_at),
        DataValue::from(finished_at),
        DataValue::from(format!("archon corpus-index ({CORPUS_SCHEMA_VERSION})").as_str()),
    ]);
    let mut config = archon_cozo::CozoGuardConfig::default();
    if let Some(p) = db_path {
        config.write_lock_path = Some(archon_cozo::write_lock_path_for_db(p));
    }
    let mut params = BTreeMap::new();
    params.insert("rows".to_string(), DataValue::List(vec![row]));
    archon_cozo::run_script_guarded(
        db,
        "?[import_id, source_kind, source_path, rows_in, rows_written, rows_quarantined, \
          quarantine_path, started_at, finished_at, tool] <- $rows \
          :put corpus_imports { import_id => source_kind, source_path, rows_in, rows_written, \
          rows_quarantined, quarantine_path, started_at, finished_at, tool }",
        params,
        ScriptMutability::Mutable,
        "put corpus_imports",
        &config,
    )
    .map_err(|e| KnowledgeError::Schema(format!("record_import failed: {e}")))?;
    Ok(())
}

// ─── C2: the single byte↔char conversion point ─────────────────────────────────────────

/// Offset-semantics conversion (index-overhaul C2). This module is the ONE place where
/// byte offsets and codepoint offsets convert; every record stores which semantics it
/// uses in `offset_semantics` ("utf8-byte" | "codepoint").
pub mod offsets;

// ─── Tests ──────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests;
