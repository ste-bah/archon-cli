//! The paragraph layer's relation in the store (moved out of `paragraphs`): the
//! `doc_paragraphs` schema, `build_document` (a document's rows removed, then the set
//! `paragraphs::compute_rows` gives written) and the reads back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use archon_docs::models::DocumentStatus;
use archon_docs::store;
use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::errors::KnowledgeError;
use crate::paragraphs::{ParagraphRow, compute_rows};

pub const PARAGRAPHS_SCHEMA: &str = r#":create doc_paragraphs {
    para_id: String =>
    document_id: String,
    chunk_id: String,
    block_idx: Int,
    page: Int,
    page_printed: String,
    ordinal: Int,
    byte_start: Int,
    byte_end: Int,
    text_sha256: String,
    bbox_json: String,
    role: String,
    section_path: String,
    word_count: Int,
    derivation_version: String
}"#;

const COLUMNS: &str = "para_id, document_id, chunk_id, block_idx, page, page_printed, ordinal, \
    byte_start, byte_end, text_sha256, bbox_json, role, section_path, word_count, derivation_version";

type Result<T> = std::result::Result<T, KnowledgeError>;

#[derive(Clone, Debug, Default)]
pub struct ParagraphBuildStats {
    pub rows_written: usize,
    pub rows_removed: usize,
    pub blocks_seen: usize,
    pub blocks_skipped: usize,
    /// True when the set of paragraph ids differs from what the store held before.
    pub changed: bool,
}

pub fn ensure_paragraph_schema(db: &DbInstance) -> Result<()> {
    match db.run_script(
        PARAGRAPHS_SCHEMA,
        Default::default(),
        ScriptMutability::Mutable,
    ) {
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

/// Paragraph ids the store currently holds for a document.
pub fn existing_ids(db: &DbInstance, document_id: &str) -> Result<BTreeSet<String>> {
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let out = db
        .run_script(
            "?[para_id] := *doc_paragraphs{para_id, document_id}, document_id = $did",
            params,
            ScriptMutability::Immutable,
        )
        .map_err(|e| KnowledgeError::Store(format!("list paragraph ids: {e}")))?;
    Ok(out
        .rows
        .iter()
        .filter_map(|r| r[0].get_str().map(str::to_string))
        .collect())
}

/// Build (or rebuild) the paragraph rows of one document. Idempotent.
pub fn build_document(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
) -> Result<ParagraphBuildStats> {
    ensure_paragraph_schema(db)?;
    let (rows, seen, skipped) = compute_rows(db, document_id)?;
    let before = existing_ids(db, document_id)?;
    let after: BTreeSet<String> = rows.iter().map(|r| r.para_id.clone()).collect();
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    run_guarded(
        db,
        db_path,
        "?[para_id] := *doc_paragraphs{para_id, document_id}, document_id = $did \
         :rm doc_paragraphs { para_id }",
        params,
        "rm doc_paragraphs (doc)",
    )?;
    let values: Vec<DataValue> = rows
        .iter()
        .map(|r| {
            DataValue::List(vec![
                DataValue::from(r.para_id.as_str()),
                DataValue::from(r.document_id.as_str()),
                DataValue::from(r.chunk_id.as_str()),
                DataValue::from(r.block_idx as i64),
                DataValue::from(r.page as i64),
                DataValue::from(r.page_printed.as_str()),
                DataValue::from(r.ordinal as i64),
                DataValue::from(r.byte_start as i64),
                DataValue::from(r.byte_end as i64),
                DataValue::from(r.text_sha256.as_str()),
                DataValue::from(r.bbox_json.as_str()),
                DataValue::from(r.role.as_str()),
                DataValue::from(r.section_path.as_str()),
                DataValue::from(r.word_count as i64),
                DataValue::from(r.derivation_version.as_str()),
            ])
        })
        .collect();
    for batch in values.chunks(2000) {
        let mut params = BTreeMap::new();
        params.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        run_guarded(
            db,
            db_path,
            &format!(
                "?[{COLUMNS}] <- $rows :put doc_paragraphs {{ para_id => document_id, chunk_id, \
                 block_idx, page, page_printed, ordinal, byte_start, byte_end, text_sha256, \
                 bbox_json, role, section_path, word_count, derivation_version }}"
            ),
            params,
            "put doc_paragraphs",
        )?;
    }
    Ok(ParagraphBuildStats {
        rows_written: rows.len(),
        rows_removed: before.len(),
        blocks_seen: seen,
        blocks_skipped: skipped,
        changed: before != after,
    })
}

/// Every Ingested document id in the store, sorted.
pub fn ingested_document_ids(db: &DbInstance) -> Result<Vec<String>> {
    let mut ids: Vec<String> = store::list_doc_sources(db)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?
        .into_iter()
        .filter(|d| d.status == DocumentStatus::Ingested)
        .map(|d| d.document_id)
        .collect();
    ids.sort();
    Ok(ids)
}

/// Read a document's paragraph rows back (the dump / audit surface).
pub fn list_document(db: &DbInstance, document_id: &str) -> Result<Vec<ParagraphRow>> {
    ensure_paragraph_schema(db)?;
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let out = db
        .run_script(
            &format!("?[{COLUMNS}] := *doc_paragraphs{{{COLUMNS}}}, document_id = $did"),
            params,
            ScriptMutability::Immutable,
        )
        .map_err(|e| KnowledgeError::Store(format!("list paragraphs: {e}")))?;
    let s = |v: &DataValue| v.get_str().unwrap_or("").to_string();
    let i = |v: &DataValue| v.get_int().unwrap_or(0);
    let mut rows: Vec<ParagraphRow> = out
        .rows
        .iter()
        .map(|r| ParagraphRow {
            para_id: s(&r[0]),
            document_id: s(&r[1]),
            chunk_id: s(&r[2]),
            block_idx: i(&r[3]) as u32,
            page: i(&r[4]) as u32,
            page_printed: s(&r[5]),
            ordinal: i(&r[6]) as u32,
            byte_start: i(&r[7]) as usize,
            byte_end: i(&r[8]) as usize,
            text_sha256: s(&r[9]),
            bbox_json: s(&r[10]),
            role: s(&r[11]),
            section_path: s(&r[12]),
            word_count: i(&r[13]) as u32,
            derivation_version: s(&r[14]),
        })
        .collect();
    rows.sort_by_key(|r| (r.page, r.ordinal));
    Ok(rows)
}

pub fn count_rows(db: &DbInstance) -> Result<i64> {
    ensure_paragraph_schema(db)?;
    let out = db
        .run_script(
            "?[count(para_id)] := *doc_paragraphs{para_id}",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .map_err(|e| KnowledgeError::Store(format!("count paragraphs: {e}")))?;
    Ok(out.rows.first().and_then(|r| r[0].get_int()).unwrap_or(0))
}
