//! Study cards (template v2).
//!
//! A study card is validated by the study-card validator and exported as an import
//! bundle (format `studycard-import-v1`): the finalized card, its
//! accepted anchors (each with the field path it supports), its results with parsed values and units,
//! and optional word-tight boxes. This module is the store side and the separate read:
//!
//! - every anchor is checked again against the store's own bytes before anything is written: a paragraph
//!   quote must be a byte-exact substring of that paragraph's slice of `doc_chunks.content` (the bundle
//!   carries the paragraph's original bytes), and a table cell must sit at its row and column
//!   in the stored `[TABLE]` grid, whose block slice must hash to the element's `text_sha256`;
//! - one failing anchor refuses the whole card (fail-closed per document); nothing is repaired;
//! - imports are idempotent per document (delete + put of the document's rows);
//! - numeric anchors that carry a word-tight box become `doc_elements` rows of kind `statistic`.
//!
//! Relations: `study_cards` (one row per document, the whole card as JSON plus provenance),
//! `card_results` (one row per result, flattened for the results ledger), `card_anchors` (one row per
//! verified anchor, with chunk byte offsets, quote sha256 and box), `card_relevance` (one row per
//! document: the relevance pass's block, and the sha256 of the card it was written on; written by
//! `cards_relevance`).
//!
//! The parts: `cards_texts` (the store's own texts and the table grids), `cards_verify` (the anchor and
//! bundle checks), `cards_import` (writing and clearing a document's card), `cards_read` (coverage and
//! dump), `cards_relevance` (the relevance blocks: their checks, import and reads). This file holds the
//! relations, the bundle format and the helpers the parts share; every item keeps its `cards::` path.

use std::collections::{BTreeMap, BTreeSet};

use cozo::{DataValue, DbInstance, ScriptMutability};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::errors::KnowledgeError;

pub use crate::cards_import::{Cleared, ImportStats, clear_document, import_bundle};
pub use crate::cards_read::{Coverage, coverage, dump_document};
pub use crate::cards_relevance::{
    OrderedRow, RELEVANCE_COLUMNS, RELEVANCE_FORMAT, RELEVANCE_ROW_COLUMNS, RelevanceFile,
    RelevanceImport, RelevanceSchema, card_json_sha256, check_relevance, import_relevance,
    relevance_card_shas, relevance_dump_line, relevance_row, relevance_schema, relevance_select,
};
pub use crate::cards_texts::{
    DocTexts, GridCell, ParaText, TableText, load_texts, parse_table_grid,
};
pub use crate::cards_verify::{VerifiedAnchor, anchor_id, check_bundle, verify};

pub const STUDY_CARDS_SCHEMA: &str = r#":create study_cards {
    document_id: String =>
    schema_version: String,
    card_json: String,
    complete: Bool,
    n_values: Int,
    n_rejected: Int,
    folds: Int,
    n_results: Int,
    n_anchors: Int,
    model: String,
    prompt_sha256: String,
    schema_sha256: String,
    vocab_sha256: String,
    run_id: String,
    derivation_version: String
}"#;

pub const CARD_RESULTS_SCHEMA: &str = r#":create card_results {
    result_id: String =>
    document_id: String,
    local_id: String,
    study_id: String,
    cond_ids_json: String,
    quantity: String,
    measure: String,
    metric_as_written: String,
    value_text: String,
    value: Float?,
    value_low: Float?,
    value_high: Float?,
    unit: String,
    unit_as_written: String,
    aggregate: String,
    spread_json: String,
    n_text: String,
    source: String,
    headline: Bool,
    approx: Bool,
    derived: Bool,
    derivation_json: String,
    anchor_id: String,
    run_id: String
}"#;

pub const CARD_ANCHORS_SCHEMA: &str = r#":create card_anchors {
    anchor_id: String =>
    document_id: String,
    field_path: String,
    kind: String,
    para_id: String,
    element_id: String,
    text_sha256: String,
    quote: String,
    quote_sha256: String,
    chunk_id: String,
    byte_start: Int,
    byte_end: Int,
    cell_json: String,
    page: Int,
    bbox_json: String,
    bbox_kind: String,
    fold: String,
    run_id: String
}"#;

pub const CARD_RELEVANCE_SCHEMA: &str = r#":create card_relevance {
    document_id: String =>
    signals_json: String,
    transfer: String,
    transfer_why: String,
    contradicts: String,
    deflationary: Bool,
    note: String,
    app_context_sha256: String,
    model: String,
    run_id: String,
    card_sha256: String
}"#;

pub const DERIVATION_VERSION: &str = "studycards-v1";
pub const BUNDLE_FORMAT: &str = "studycard-import-v1";
pub const SCHEMA_VERSION: &str = "studycard-v1";
pub const MIN_QUOTE_WORDS: usize = 4;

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

pub fn ensure_card_schema(db: &DbInstance) -> Result<()> {
    ensure(db, STUDY_CARDS_SCHEMA)?;
    ensure(db, CARD_RESULTS_SCHEMA)?;
    ensure(db, CARD_ANCHORS_SCHEMA)?;
    ensure(db, CARD_RELEVANCE_SCHEMA)
}

pub const CARD_RELATIONS: [&str; 4] = [
    "study_cards",
    "card_results",
    "card_anchors",
    "card_relevance",
];

/// The card relations this store does not have. Only `import-cards` creates them; the read commands
/// (`card-coverage`, `dump-cards`, `clear-cards`, `export-snapshot`) never write schema into a store
/// they read, so a store without cards stays byte-identical.
pub fn missing_card_relations(db: &DbInstance) -> Result<Vec<&'static str>> {
    let out = run_ro(db, "::relations", BTreeMap::new(), "relations")?;
    let have: BTreeSet<&str> = out
        .rows
        .iter()
        .filter_map(|r| r.first().and_then(|v| v.get_str()))
        .collect();
    Ok(CARD_RELATIONS
        .iter()
        .copied()
        .filter(|r| !have.contains(r))
        .collect())
}

/// The column names of a `:create` script, in order (key columns first). Tests hold the export lists
/// and `RELEVANCE_COLUMNS` to the schemas with it.
pub fn ddl_columns(ddl: &str) -> Vec<&str> {
    let body = match (ddl.find('{'), ddl.rfind('}')) {
        (Some(a), Some(b)) if a < b => &ddl[a + 1..b],
        _ => return Vec::new(),
    };
    body.split([',', '='])
        .map(|part| part.trim_start_matches('>'))
        .map(|part| part.split(':').next().unwrap_or("").trim())
        .filter(|name| !name.is_empty())
        .collect()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn run_ro(
    db: &DbInstance,
    script: &str,
    params: BTreeMap<String, DataValue>,
    label: &str,
) -> Result<cozo::NamedRows> {
    db.run_script(script, params, ScriptMutability::Immutable)
        .map_err(|e| KnowledgeError::Store(format!("{label}: {e}")))
}

// --- the bundle ------------------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
pub struct Bundle {
    pub format: String,
    pub document_id: String,
    pub schema_version: String,
    pub provenance: BundleProvenance,
    pub verdict: BundleVerdict,
    pub card: serde_json::Value,
    pub anchors: Vec<BundleAnchor>,
    #[serde(default)]
    pub results: Vec<BundleResult>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BundleProvenance {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub prompt_sha256: String,
    #[serde(default)]
    pub schema_sha256: String,
    #[serde(default)]
    pub vocab_sha256: String,
    #[serde(default)]
    pub run_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BundleVerdict {
    pub complete: bool,
    #[serde(default)]
    pub values: i64,
    #[serde(default)]
    pub rejected: i64,
    #[serde(default)]
    pub folds: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BundleBox {
    pub page: u32,
    pub bbox: [f32; 4],
    #[serde(default)]
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BundleAnchor {
    pub path: String,
    pub kind: String,
    #[serde(default)]
    pub para_id: String,
    #[serde(default)]
    pub quote: String,
    #[serde(default)]
    pub fold: Option<String>,
    #[serde(default)]
    pub element_id: String,
    #[serde(default)]
    pub row: Option<usize>,
    #[serde(default)]
    pub col: Option<usize>,
    #[serde(default)]
    pub cell: String,
    /// The anchor supports a number (a result or a measured value): it may become a statistic element.
    #[serde(default)]
    pub numeric: bool,
    /// The number as written, for a numeric anchor (the statistic element's text and box are the number's).
    #[serde(default)]
    pub value_text: String,
    /// The printed token the box covers when the number is glued to punctuation ("(0.42"); else empty.
    #[serde(default)]
    pub box_text: String,
    #[serde(default, rename = "box")]
    pub word_box: Option<BundleBox>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BundleResult {
    pub result_id: String,
    pub study_id: String,
    #[serde(default)]
    pub cond_ids: Vec<String>,
    pub quantity: String,
    #[serde(default)]
    pub measure: String,
    pub metric_as_written: String,
    pub value_text: String,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub value_low: Option<f64>,
    #[serde(default)]
    pub value_high: Option<f64>,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub unit_as_written: String,
    pub aggregate: String,
    #[serde(default)]
    pub spread: serde_json::Value,
    #[serde(default)]
    pub n_text: String,
    pub source: String,
    #[serde(default)]
    pub headline: bool,
    #[serde(default)]
    pub approx: bool,
    #[serde(default)]
    pub derived: bool,
    #[serde(default)]
    pub derivation: serde_json::Value,
    pub anchor_path: String,
}

#[cfg(test)]
#[path = "cards_tests.rs"]
pub(crate) mod tests;
