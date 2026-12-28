//! Annotation layer: what the Phase D model pass said about each body paragraph.
//!
//! Two relations. `para_annotations` holds one row per annotated paragraph — the record the
//! validator accepted (the annotation validator script), stored verbatim as JSON
//! columns, plus the provenance that makes it reproducible: model, prompt sha, vocabulary
//! sha, run id. `para_concept` is the paragraph→concept edge table derived from the
//! record's `tags` and `roles` (one row per (paragraph, concept)), which the trend tables
//! and the concept map read.
//!
//! The importer refuses a record whose `para_id` is not an annotatable paragraph of the store
//! (`ANNOTATABLE_ROLES`: body, and since template v2 the abstract, caption, table-note, list and
//! footnote rows, since table-text, the annotator's word floors admit — in `annotate.py`), or
//! whose `text_sha256` prefix does not match the paragraph's hash: an annotation of text
//! the store does not hold is not an annotation. Imports are idempotent per document
//! (delete + put). Coverage = body paragraphs with exactly one annotation row. A row's
//! provenance is its record's own when the record carries one (a `--missing-only` or `--retag`
//! pass), else the file's top level.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::errors::KnowledgeError;
use crate::paragraphs;

pub const ANNOTATIONS_SCHEMA: &str = r#":create para_annotations {
    para_id: String =>
    document_id: String,
    text_sha256: String,
    summary: String,
    tags_json: String,
    roles_json: String,
    entities_json: String,
    stats_json: String,
    claims_json: String,
    proposed_json: String,
    model: String,
    prompt_sha256: String,
    vocab_sha256: String,
    vocab_status: String,
    run_id: String,
    derivation_version: String
}"#;

pub const PARA_CONCEPT_SCHEMA: &str = r#":create para_concept {
    para_id: String,
    concept_id: String =>
    document_id: String,
    role: String,
    source: String
}"#;

pub const DERIVATION_VERSION: &str = "annotations-v1";

/// Roles whose paragraphs may carry an annotation (template v2; `table-text` too). Eligibility
/// within a role (word floors, author notes) is the annotator's; the store checks the role and the hash.
pub const ANNOTATABLE_ROLES: [&str; 7] = [
    "body",
    "abstract",
    "caption",
    "table-note",
    "list",
    "footnote",
    "table-text",
];

type Result<T> = std::result::Result<T, KnowledgeError>;

fn ensure(db: &DbInstance, ddl: &str) -> Result<()> {
    match db.run_script(ddl, Default::default(), ScriptMutability::Mutable) {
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

pub fn ensure_annotation_schema(db: &DbInstance) -> Result<()> {
    ensure(db, ANNOTATIONS_SCHEMA)?;
    ensure(db, PARA_CONCEPT_SCHEMA)
}

/// One accepted record as `annotate.py` wrote it.
#[derive(Clone, Debug, Default)]
pub struct AnnotationInput {
    pub para_id: String,
    pub text_sha256: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub roles: BTreeMap<String, String>,
    pub entities_json: String,
    pub stats_json: String,
    pub claims_json: String,
    pub proposed_json: String,
    /// The record's own provenance: a record added by a `--missing-only` pass or
    /// replaced by a `--retag` pass carries the model, shas and pass that wrote it, which differ
    /// from the file's top level. `None`: the import's provenance (the file's top level) applies.
    pub provenance: Option<Provenance>,
}

#[derive(Clone, Debug, Default)]
pub struct ImportStats {
    pub rows_written: usize,
    pub rows_removed: usize,
    pub concept_edges: usize,
    pub refused: Vec<String>,
    /// Rows written with their record's own provenance.
    pub own_provenance: usize,
}

/// Provenance carried by the rows of one import (a record's own `provenance` takes its place on
/// that record's row).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    pub model: String,
    pub prompt_sha256: String,
    pub vocab_sha256: String,
    pub vocab_status: String,
    pub run_id: String,
}

fn guard_config(db_path: Option<&Path>) -> archon_cozo::CozoGuardConfig {
    let mut config = archon_cozo::CozoGuardConfig::default();
    if let Some(p) = db_path {
        config.write_lock_path = Some(archon_cozo::write_lock_path_for_db(p));
    }
    config
}

fn run_guarded(
    db: &DbInstance,
    db_path: Option<&Path>,
    script: &str,
    params: BTreeMap<String, DataValue>,
    label: &str,
) -> Result<cozo::NamedRows> {
    archon_cozo::run_script_guarded(
        db,
        script,
        params,
        ScriptMutability::Mutable,
        label,
        &guard_config(db_path),
    )
    .map_err(|e| KnowledgeError::Store(format!("{label}: {e}")))
}

/// Check the records against the store's annotatable paragraphs: unknown ids, ids of other roles
/// and hash mismatches are refused (returned as reasons), the rest are kept. Pure over the given rows.
pub fn check_records(
    inputs: &[AnnotationInput],
    body: &BTreeMap<String, String>, // para_id → text_sha256 of annotatable paragraphs
) -> (Vec<AnnotationInput>, Vec<String>) {
    let mut ok = Vec::new();
    let mut refused = Vec::new();
    let mut seen = BTreeSet::new();
    for r in inputs {
        match body.get(&r.para_id) {
            None => refused.push(format!(
                "{}: not an annotatable paragraph of this document",
                r.para_id
            )),
            Some(h) if !h.starts_with(&r.text_sha256) || r.text_sha256.len() < 8 => {
                refused.push(format!(
                    "{}: text_sha256 {} does not match the paragraph",
                    r.para_id, r.text_sha256
                ))
            }
            Some(_) if !seen.insert(r.para_id.clone()) => {
                refused.push(format!("{}: duplicate record", r.para_id))
            }
            Some(_) if r.summary.trim().is_empty() => {
                refused.push(format!("{}: empty summary", r.para_id))
            }
            Some(_) => ok.push(r.clone()),
        }
    }
    (ok, refused)
}

/// Import one document's accepted records (idempotent: the document's rows are replaced). Each row
/// carries its record's own provenance when it has one, else `prov` (the file's top level).
pub fn import_document(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
    inputs: &[AnnotationInput],
    prov: &Provenance,
) -> Result<ImportStats> {
    ensure_annotation_schema(db)?;
    let paras = paragraphs::list_document(db, document_id)?;
    let body: BTreeMap<String, String> = paras
        .iter()
        .filter(|p| ANNOTATABLE_ROLES.contains(&p.role.as_str()))
        .map(|p| (p.para_id.clone(), p.text_sha256.clone()))
        .collect();
    if body.is_empty() {
        return Err(KnowledgeError::Store(format!(
            "document {document_id} has no annotatable paragraphs — build the paragraph layer first"
        )));
    }
    let (ok, refused) = check_records(inputs, &body);
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let before = run_guarded(
        db,
        db_path,
        "?[para_id] := *para_annotations{para_id, document_id}, document_id = $did",
        params.clone(),
        "count para_annotations (doc)",
    )?
    .rows
    .len();
    run_guarded(
        db,
        db_path,
        "?[para_id] := *para_annotations{para_id, document_id}, document_id = $did \
         :rm para_annotations { para_id }",
        params.clone(),
        "rm para_annotations (doc)",
    )?;
    run_guarded(
        db,
        db_path,
        "?[para_id, concept_id] := *para_concept{para_id, concept_id, document_id}, document_id = $did \
         :rm para_concept { para_id, concept_id }",
        params,
        "rm para_concept (doc)",
    )?;
    let rows: Vec<DataValue> = ok
        .iter()
        .map(|r| {
            let prov = r.provenance.as_ref().unwrap_or(prov);
            DataValue::List(vec![
                DataValue::from(r.para_id.as_str()),
                DataValue::from(document_id),
                DataValue::from(r.text_sha256.as_str()),
                DataValue::from(r.summary.as_str()),
                DataValue::from(serde_json::to_string(&r.tags).unwrap_or_default().as_str()),
                DataValue::from(serde_json::to_string(&r.roles).unwrap_or_default().as_str()),
                DataValue::from(r.entities_json.as_str()),
                DataValue::from(r.stats_json.as_str()),
                DataValue::from(r.claims_json.as_str()),
                DataValue::from(r.proposed_json.as_str()),
                DataValue::from(prov.model.as_str()),
                DataValue::from(prov.prompt_sha256.as_str()),
                DataValue::from(prov.vocab_sha256.as_str()),
                DataValue::from(prov.vocab_status.as_str()),
                DataValue::from(prov.run_id.as_str()),
                DataValue::from(DERIVATION_VERSION),
            ])
        })
        .collect();
    for batch in rows.chunks(1000) {
        let mut params = BTreeMap::new();
        params.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        run_guarded(
            db,
            db_path,
            "?[para_id, document_id, text_sha256, summary, tags_json, roles_json, entities_json, stats_json, \
             claims_json, proposed_json, model, prompt_sha256, vocab_sha256, vocab_status, run_id, derivation_version] <- $rows \
             :put para_annotations { para_id => document_id, text_sha256, summary, tags_json, roles_json, entities_json, \
             stats_json, claims_json, proposed_json, model, prompt_sha256, vocab_sha256, vocab_status, run_id, derivation_version }",
            params,
            "put para_annotations",
        )?;
    }
    let mut edges: Vec<DataValue> = Vec::new();
    for r in &ok {
        let mut seen = BTreeSet::new();
        for t in &r.tags {
            if !seen.insert(t.clone()) {
                continue;
            }
            let role = r.roles.get(t).cloned().unwrap_or_default();
            edges.push(DataValue::List(vec![
                DataValue::from(r.para_id.as_str()),
                DataValue::from(t.as_str()),
                DataValue::from(document_id),
                DataValue::from(role.as_str()),
                DataValue::from("annotation"),
            ]));
        }
    }
    for batch in edges.chunks(2000) {
        let mut params = BTreeMap::new();
        params.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        run_guarded(
            db,
            db_path,
            "?[para_id, concept_id, document_id, role, source] <- $rows \
             :put para_concept { para_id, concept_id => document_id, role, source }",
            params,
            "put para_concept",
        )?;
    }
    Ok(ImportStats {
        rows_written: ok.len(),
        rows_removed: before,
        concept_edges: edges.len(),
        refused,
        own_provenance: ok.iter().filter(|r| r.provenance.is_some()).count(),
    })
}

/// Remove a document's annotation rows and concept edges; returns how many rows it had.
pub fn clear_document(db: &DbInstance, db_path: Option<&Path>, document_id: &str) -> Result<usize> {
    ensure_annotation_schema(db)?;
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let before = run_guarded(
        db,
        db_path,
        "?[para_id] := *para_annotations{para_id, document_id}, document_id = $did",
        params.clone(),
        "count para_annotations (doc)",
    )?
    .rows
    .len();
    run_guarded(
        db,
        db_path,
        "?[para_id] := *para_annotations{para_id, document_id}, document_id = $did \
         :rm para_annotations { para_id }",
        params.clone(),
        "rm para_annotations (doc)",
    )?;
    run_guarded(
        db,
        db_path,
        "?[para_id, concept_id] := *para_concept{para_id, concept_id, document_id}, document_id = $did \
         :rm para_concept { para_id, concept_id }",
        params,
        "rm para_concept (doc)",
    )?;
    Ok(before)
}

#[derive(Clone, Debug, Default)]
pub struct Coverage {
    pub documents: usize,
    pub body_paragraphs: usize,
    pub annotated: usize,
    pub missing: usize,
    pub documents_incomplete: usize,
}

/// Body paragraphs vs annotation rows, corpus-wide or for one document.
pub fn coverage(db: &DbInstance, document_id: Option<&str>) -> Result<Coverage> {
    ensure_annotation_schema(db)?;
    let ids = match document_id {
        Some(d) => vec![d.to_string()],
        None => paragraphs::ingested_document_ids(db)?,
    };
    let mut c = Coverage::default();
    for d in &ids {
        let body: BTreeSet<String> = paragraphs::list_document(db, d)?
            .into_iter()
            .filter(|p| p.role == "body")
            .map(|p| p.para_id)
            .collect();
        let mut params = BTreeMap::new();
        params.insert("did".to_string(), DataValue::from(d.as_str()));
        let out = db
            .run_script(
                "?[para_id] := *para_annotations{para_id, document_id}, document_id = $did",
                params,
                ScriptMutability::Immutable,
            )
            .map_err(|e| KnowledgeError::Store(format!("coverage: {e}")))?;
        let ann: BTreeSet<String> = out
            .rows
            .iter()
            .filter_map(|r| r[0].get_str().map(str::to_string))
            .collect();
        let have = body.intersection(&ann).count();
        c.documents += 1;
        c.body_paragraphs += body.len();
        c.annotated += have;
        c.missing += body.len() - have;
        if have < body.len() {
            c.documents_incomplete += 1;
        }
    }
    Ok(c)
}

/// One annotation row as (para_id, summary, tags_json, stats_json,
/// claims_json, model), in the query's column order.
pub type AnnotationRow = (String, String, String, String, String, String);

/// One document's annotation rows, see [`AnnotationRow`].
pub fn list_document(db: &DbInstance, document_id: &str) -> Result<Vec<AnnotationRow>> {
    ensure_annotation_schema(db)?;
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let out = db
        .run_script(
            "?[para_id, summary, tags_json, stats_json, claims_json, model] := \
             *para_annotations{para_id, document_id, summary, tags_json, stats_json, claims_json, model}, document_id = $did",
            params,
            ScriptMutability::Immutable,
        )
        .map_err(|e| KnowledgeError::Store(format!("list annotations: {e}")))?;
    let s = |v: &DataValue| v.get_str().unwrap_or("").to_string();
    Ok(out
        .rows
        .iter()
        .map(|r| (s(&r[0]), s(&r[1]), s(&r[2]), s(&r[3]), s(&r[4]), s(&r[5])))
        .collect())
}

#[cfg(test)]
#[path = "annotations_tests.rs"]
mod tests;
