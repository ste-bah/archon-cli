//! Study cards: the checks. Every anchor of a bundle is checked again against the document's
//! stored texts, and the bundle against itself; any reason refuses the whole card.

use std::collections::BTreeSet;

use crate::cards::{BUNDLE_FORMAT, Bundle, MIN_QUOTE_WORDS, SCHEMA_VERSION, sha256_hex};
use crate::cards_texts::{DocTexts, parse_table_grid};
use crate::elements;

// --- verification ----------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct VerifiedAnchor {
    pub anchor_id: String,
    pub field_path: String,
    pub kind: String,
    pub para_id: String,
    pub element_id: String,
    pub owner_para_id: String,
    pub text_sha256: String,
    pub quote: String,
    pub quote_sha256: String,
    pub chunk_id: String,
    pub block_idx: i64,
    pub byte_start: i64,
    pub byte_end: i64,
    pub cell_json: String,
    pub page: u32,
    pub bbox: Option<[f32; 4]>,
    pub bbox_json: String,
    pub bbox_kind: String,
    pub fold: String,
    pub numeric: bool,
    pub value_text: String,
    pub box_text: String,
}

pub fn anchor_id(doc_sha256: &str, path: &str, target: &str, what: &str) -> String {
    let material = format!("{doc_sha256}\u{1f}{path}\u{1f}{target}\u{1f}{what}");
    format!("anc-{}", &sha256_hex(material.as_bytes())[..32])
}

/// Check every anchor of a bundle against the document's stored texts. Returns the verified anchors and
/// the reasons of the ones that failed (any reason refuses the card).
pub fn verify(bundle: &Bundle, texts: &DocTexts) -> (Vec<VerifiedAnchor>, Vec<String>) {
    let mut ok = Vec::new();
    let mut bad = Vec::new();
    let mut seen = BTreeSet::new();
    for a in &bundle.anchors {
        if !seen.insert(a.path.clone()) {
            bad.push(format!("{}: anchor path listed twice", a.path));
            continue;
        }
        let fold = a.fold.clone().unwrap_or_default();
        match a.kind.as_str() {
            "para" => {
                let Some(p) = texts.paragraphs.get(&a.para_id) else {
                    bad.push(format!(
                        "{}: paragraph {} is not a paragraph of {}",
                        a.path, a.para_id, texts.document_id
                    ));
                    continue;
                };
                if sha256_hex(p.text.as_bytes()) != p.row.text_sha256 {
                    bad.push(format!(
                        "{}: paragraph {} no longer hashes to its text_sha256 (store defect)",
                        a.path, a.para_id
                    ));
                    continue;
                }
                if a.quote.split_whitespace().count() < MIN_QUOTE_WORDS {
                    bad.push(format!("{}: quote under {MIN_QUOTE_WORDS} words", a.path));
                    continue;
                }
                let Some(off) = p.text.find(&a.quote) else {
                    bad.push(format!(
                        "{}: quote is not a byte-exact substring of {}",
                        a.path, a.para_id
                    ));
                    continue;
                };
                let start = p.row.byte_start + off;
                let qsha = sha256_hex(a.quote.as_bytes());
                let (page, bbox, bbox_json, bbox_kind) = match &a.word_box {
                    Some(b) => (
                        b.page,
                        Some(b.bbox),
                        elements::bbox_json(b.bbox),
                        "word".to_string(),
                    ),
                    None => (
                        p.row.page,
                        None,
                        p.row.bbox_json.clone(),
                        "paragraph".to_string(),
                    ),
                };
                ok.push(VerifiedAnchor {
                    anchor_id: anchor_id(&texts.doc_sha256, &a.path, &a.para_id, &qsha),
                    field_path: a.path.clone(),
                    kind: "para".into(),
                    para_id: a.para_id.clone(),
                    element_id: String::new(),
                    owner_para_id: a.para_id.clone(),
                    text_sha256: p.row.text_sha256.clone(),
                    quote: a.quote.clone(),
                    quote_sha256: qsha,
                    chunk_id: p.row.chunk_id.clone(),
                    block_idx: p.row.block_idx as i64,
                    byte_start: start as i64,
                    byte_end: (start + a.quote.len()) as i64,
                    cell_json: String::new(),
                    page,
                    bbox,
                    bbox_json,
                    bbox_kind,
                    fold,
                    numeric: a.numeric,
                    value_text: a.value_text.clone(),
                    box_text: a.box_text.clone(),
                });
            }
            "cell" => {
                let Some(t) = texts.tables.get(&a.element_id) else {
                    bad.push(format!(
                        "{}: table {} is not a table of {}",
                        a.path, a.element_id, texts.document_id
                    ));
                    continue;
                };
                if sha256_hex(t.text.as_bytes()) != t.element.text_sha256 {
                    bad.push(format!(
                        "{}: table {} block no longer hashes to the element's text_sha256",
                        a.path, a.element_id
                    ));
                    continue;
                }
                let (Some(r), Some(c)) = (a.row, a.col) else {
                    bad.push(format!("{}: a cell anchor needs its row and col", a.path));
                    continue;
                };
                let grid = match parse_table_grid(&t.text) {
                    Ok(g) => g,
                    Err(e) => {
                        bad.push(format!("{}: table {}: {e}", a.path, a.element_id));
                        continue;
                    }
                };
                let Some(cell) = grid.get(r).and_then(|row| row.get(c)) else {
                    bad.push(format!("{}: cell ({r},{c}) is outside the grid", a.path));
                    continue;
                };
                if cell.text != a.cell {
                    bad.push(format!(
                        "{}: cell ({r},{c}) holds {:?}, not {:?}",
                        a.path, cell.text, a.cell
                    ));
                    continue;
                }
                let start = t.block_start + cell.start;
                let qsha = sha256_hex(cell.text.as_bytes());
                let (page, bbox, bbox_json, bbox_kind) = match &a.word_box {
                    Some(b) => (
                        b.page,
                        Some(b.bbox),
                        elements::bbox_json(b.bbox),
                        "word".to_string(),
                    ),
                    None => (
                        t.element.page,
                        None,
                        t.element.bbox_json.clone(),
                        "table".to_string(),
                    ),
                };
                ok.push(VerifiedAnchor {
                    anchor_id: anchor_id(
                        &texts.doc_sha256,
                        &a.path,
                        &a.element_id,
                        &format!("{r},{c}"),
                    ),
                    field_path: a.path.clone(),
                    kind: "cell".into(),
                    para_id: String::new(),
                    element_id: a.element_id.clone(),
                    owner_para_id: t.element.owner_para_id.clone(),
                    text_sha256: t.element.text_sha256.clone(),
                    quote: cell.text.clone(),
                    quote_sha256: qsha,
                    chunk_id: t.element.chunk_id.clone(),
                    block_idx: t.element.block_idx,
                    byte_start: start as i64,
                    byte_end: (t.block_start + cell.end) as i64,
                    cell_json: serde_json::json!({"row": r, "col": c, "cell": cell.text})
                        .to_string(),
                    page,
                    bbox,
                    bbox_json,
                    bbox_kind,
                    fold,
                    numeric: a.numeric,
                    value_text: a.value_text.clone(),
                    box_text: a.box_text.clone(),
                });
            }
            other => bad.push(format!("{}: unknown anchor kind {other:?}", a.path)),
        }
    }
    (ok, bad)
}

/// Bundle-level checks that do not need the store.
pub fn check_bundle(b: &Bundle) -> Vec<String> {
    let mut bad = Vec::new();
    if b.format != BUNDLE_FORMAT {
        bad.push(format!("format {:?} is not {BUNDLE_FORMAT}", b.format));
    }
    if b.schema_version != SCHEMA_VERSION {
        bad.push(format!(
            "schema_version {:?} is not {SCHEMA_VERSION}",
            b.schema_version
        ));
    }
    if b.card.get("document_id").and_then(|v| v.as_str()) != Some(b.document_id.as_str()) {
        bad.push("the card's document_id differs from the bundle's".into());
    }
    if b.anchors.is_empty() {
        bad.push("no anchors: a card without anchors is not a card".into());
    }
    let paths: BTreeSet<&str> = b.anchors.iter().map(|a| a.path.as_str()).collect();
    let mut ids = BTreeSet::new();
    for r in &b.results {
        if !ids.insert(r.result_id.as_str()) {
            bad.push(format!("result {} listed twice", r.result_id));
        }
        if !paths.contains(r.anchor_path.as_str()) {
            bad.push(format!(
                "result {}: its anchor {} is not among the anchors",
                r.result_id, r.anchor_path
            ));
        }
    }
    bad
}
