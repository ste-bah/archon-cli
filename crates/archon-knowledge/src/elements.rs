//! Element layer: tables, figures and (later) statistics as `doc_elements` rows
//! with page, box and the paragraph that owns them.
//!
//! - **table**: one row per `Table` block of the native extraction (`doc_chunk_blocks`);
//!   the chunk text of a table block starts with `[TABLE] Page N, R rows × C columns`. A
//!   block whose header says fewer than two rows is not a table and is skipped with a
//!   logged reason.
//! - **figure**: one row per image placement that the figure pass kept (area ≥ 2 %
//!   of the page); placements it skipped carry their reason in its JSONL and never become
//!   rows. A figure without a caption is kept with `caption_text = ""`.
//! - **statistic**: reserved for Phase D (annotation spans located with `locate.py`).
//!
//! Captions come from the paragraph layer (`role = caption`): the nearest caption block on
//! the same page, preferring one that sits below the element (figures) — or above it
//! (tables print their caption above) — within `CAPTION_REACH` points. The owner paragraph
//! is the caption when there is one, else the nearest body paragraph on the page.
//!
//! ```text
//! element_id = "el-" + sha256(doc_sha256 ‖ kind ‖ page ‖ bbox(2 dp) ‖ text_sha256)[..32]
//! ```
//! Rebuilding a document deletes its rows and writes the same set again; `changed` reports
//! whether the id set moved.
//!
//! The parts: `elements_captions` (the caption, notes and owner paragraph an element takes) and
//! `elements_build` (computing one document's rows and writing them). This file holds the relations, the
//! row types, the element id, the table header and the reads; every item keeps its `elements::` path.

use std::collections::BTreeMap;

use cozo::{DataValue, DbInstance, ScriptMutability};
use sha2::{Digest, Sha256};

use crate::errors::KnowledgeError;

pub use crate::elements_build::{build_document, compute_rows, existing_ids};
pub use crate::elements_captions::{
    CAPTION_REACH, CaptionCandidate, NOTE_REACH, caption_group, nearest_caption, table_notes,
};

pub const ELEMENTS_SCHEMA: &str = r#":create doc_elements {
    element_id: String =>
    document_id: String,
    kind: String,
    page: Int,
    bbox_json: String,
    chunk_id: String,
    block_idx: Int,
    text_sha256: String,
    caption_para_id: String,
    owner_para_id: String,
    caption_text: String,
    source: String,
    derivation_version: String
}"#;

/// The pieces of an element that live in the paragraph layer: every caption part
/// and every note, in reading order. Each piece stays one paragraph row with its own anchor;
/// this relation only links it to its element.
pub const ELEMENT_PARTS_SCHEMA: &str = r#":create doc_element_parts {
    element_id: String,
    part: String,
    ord: Int =>
    para_id: String,
    document_id: String
}"#;

/// v2: `caption_text` is the whole caption group; parts in doc_element_parts.
pub const DERIVATION_VERSION: &str = "elements-v2";

/// One `doc_element_parts` row.
#[derive(Clone, Debug, PartialEq)]
pub struct PartRow {
    pub element_id: String,
    /// "caption" or "note".
    pub part: String,
    pub ord: i64,
    pub para_id: String,
    pub document_id: String,
}

pub(crate) const COLUMNS: &str = "element_id, document_id, kind, page, bbox_json, chunk_id, block_idx, \
    text_sha256, caption_para_id, owner_para_id, caption_text, source, derivation_version";

type Result<T> = std::result::Result<T, KnowledgeError>;

#[derive(Clone, Debug, PartialEq)]
pub struct ElementRow {
    pub element_id: String,
    pub document_id: String,
    pub kind: String,
    pub page: u32,
    pub bbox_json: String,
    pub chunk_id: String,
    /// Block index for tables; -1 for figures.
    pub block_idx: i64,
    pub text_sha256: String,
    pub caption_para_id: String,
    pub owner_para_id: String,
    pub caption_text: String,
    pub source: String,
    pub derivation_version: String,
}

/// One kept image placement: from the native sidecar's JSON as the ingest recorded it
/// ([`figure_inputs_from_store`]), or for a store without them the `.archon/figures` folder.
#[derive(Clone, Debug, PartialEq)]
pub struct FigureInput {
    pub page: u32,
    pub bbox: [f32; 4],
    pub area_share: f32,
    pub xref: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ElementBuildStats {
    pub tables: usize,
    pub tables_skipped: usize,
    pub figures: usize,
    pub figures_without_caption: usize,
    pub tables_without_caption: usize,
    pub rows_removed: usize,
    pub changed: bool,
    /// Notes linked under tables.
    pub table_notes: usize,
    /// The doc_element_parts rows of the document.
    pub parts: Vec<PartRow>,
    /// Human-readable skip reasons ("table block chunk#3: 1 row — not a table").
    pub skips: Vec<String>,
}

pub fn ensure_elements_schema(db: &DbInstance) -> Result<()> {
    for schema in [ELEMENTS_SCHEMA, ELEMENT_PARTS_SCHEMA] {
        if let Err(e) = db.run_script(schema, Default::default(), ScriptMutability::Mutable) {
            let msg = e.to_string();
            if !(msg.contains("already exists") || msg.contains("conflicts with an existing")) {
                return Err(KnowledgeError::Schema(msg));
            }
        }
    }
    Ok(())
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn bbox_json(b: [f32; 4]) -> String {
    format!("[{:.2},{:.2},{:.2},{:.2}]", b[0], b[1], b[2], b[3])
}

/// The content address of one element (see module doc).
pub fn element_id(
    doc_sha256: &str,
    kind: &str,
    page: u32,
    bbox: [f32; 4],
    text_sha256: &str,
) -> String {
    let material = format!(
        "{doc_sha256}\u{1f}{kind}\u{1f}{page}\u{1f}{}\u{1f}{text_sha256}",
        bbox_json(bbox)
    );
    format!("el-{}", &sha256_hex(material.as_bytes())[..32])
}

/// `(rows, columns)` from a table chunk's header line `[TABLE] Page N, R rows × C columns`.
pub fn table_dims(text: &str) -> Option<(u32, u32)> {
    let first = text.lines().next()?.trim();
    let rest = first.strip_prefix("[TABLE]")?;
    let after_comma = rest.split_once(',')?.1.trim();
    let mut it = after_comma.split_whitespace();
    let rows: u32 = it.next()?.parse().ok()?;
    if it.next()? != "rows" {
        return None;
    }
    let _x = it.next()?; // "×"
    let cols: u32 = it.next()?.parse().ok()?;
    Some((rows, cols))
}

/// Why a `Table` block is not an element: a header with fewer than two rows, or no
/// `[TABLE]` header at all. `None` means it is a table.
pub fn table_skip_reason(text: &str) -> Option<String> {
    match table_dims(text) {
        Some((r, _)) if r >= 2 => None,
        Some((r, c)) => Some(format!("{r} row × {c} columns — not a table")),
        None => Some("no [TABLE] header — not a table".to_string()),
    }
}

/// The kept figure placements the ingest recorded for a document (`doc_figure_placements`, written
/// from the native sidecar's JSON with its chunks); `None` when it recorded none (a `tsv` engine, a
/// flat-text ingest, a store made before it), and `build-elements` reads the figure-placement folder.
pub fn figure_inputs_from_store(
    db: &DbInstance,
    document_id: &str,
) -> Result<Option<Vec<FigureInput>>> {
    let placed = archon_docs::pdf_native_source::figure_placements_for_doc(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?;
    Ok(placed.map(|all| {
        all.into_iter()
            .filter(|p| p.skip.is_none())
            .map(|p| FigureInput {
                page: p.page,
                bbox: p.bbox,
                area_share: p.area_share,
                xref: p.xref,
            })
            .collect()
    }))
}

pub fn list_document(db: &DbInstance, document_id: &str) -> Result<Vec<ElementRow>> {
    ensure_elements_schema(db)?;
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let out = db
        .run_script(
            &format!("?[{COLUMNS}] := *doc_elements{{{COLUMNS}}}, document_id = $did"),
            params,
            ScriptMutability::Immutable,
        )
        .map_err(|e| KnowledgeError::Store(format!("list elements: {e}")))?;
    let s = |v: &DataValue| v.get_str().unwrap_or("").to_string();
    let i = |v: &DataValue| v.get_int().unwrap_or(0);
    let mut rows: Vec<ElementRow> = out
        .rows
        .iter()
        .map(|r| ElementRow {
            element_id: s(&r[0]),
            document_id: s(&r[1]),
            kind: s(&r[2]),
            page: i(&r[3]) as u32,
            bbox_json: s(&r[4]),
            chunk_id: s(&r[5]),
            block_idx: i(&r[6]),
            text_sha256: s(&r[7]),
            caption_para_id: s(&r[8]),
            owner_para_id: s(&r[9]),
            caption_text: s(&r[10]),
            source: s(&r[11]),
            derivation_version: s(&r[12]),
        })
        .collect();
    rows.sort_by(|a, b| {
        (a.page, a.kind.clone(), a.bbox_json.clone()).cmp(&(
            b.page,
            b.kind.clone(),
            b.bbox_json.clone(),
        ))
    });
    Ok(rows)
}

pub fn count_rows(db: &DbInstance) -> Result<i64> {
    ensure_elements_schema(db)?;
    let out = db
        .run_script(
            "?[count(element_id)] := *doc_elements{element_id}",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .map_err(|e| KnowledgeError::Store(format!("count elements: {e}")))?;
    Ok(out.rows.first().and_then(|r| r[0].get_int()).unwrap_or(0))
}

#[cfg(test)]
#[path = "elements_tests.rs"]
mod tests;

/// One ingest's sidecar sizes and placements, as the ingest writes them, read by both layers with
/// no second pass. The store is seeded at the block layer; the ingest itself is tested in
/// archon-docs (`pdf_native_parse_tests.rs`).
#[cfg(test)]
mod native_extras_tests {
    use archon_docs::models::DocumentStatus;
    use archon_docs::pdf_native_source::{
        BlockSize, FigurePlacement, NativeExtras, persist_native_extras,
    };
    use archon_docs::store;
    use cozo::DbInstance;

    use super::*;
    use crate::paragraphs::{block_size_coverage, compute_rows};

    const LABEL: &str = "Hispanic/Latinx";
    const BODY: &str = "Participants completed the questionnaire before the eye-tracking session began, and the demographic table lists every category reported.";
    const LB: [f32; 4] = [50.0, 100.0, 150.0, 112.0];
    const BB: [f32; 4] = [50.0, 120.0, 300.0, 160.0];

    /// An Ingested document `did` whose one chunk holds a heading candidate and a body paragraph.
    fn seeded(did: &str) -> DbInstance {
        let db = DbInstance::new("mem", "", Default::default()).unwrap();
        archon_docs::schema::ensure_doc_schema(&db).unwrap();
        let source = archon_docs::models::SourceDocument {
            document_id: did.into(),
            source_path: format!("{did}.pdf"),
            media_type: "application/pdf".into(),
            content_hash: "h".into(),
            discovered_at: "2026-12-06T00:00:00Z".into(),
            status: DocumentStatus::Ingested,
        };
        store::insert_doc_source(&db, &source).unwrap();
        let content = format!("{LABEL}\n\n{BODY}");
        let cid = format!("chunk-{did}-0");
        let chunk = archon_docs::models::ChunkArtifact {
            chunk_id: cid.clone(),
            document_id: did.into(),
            artifact_id: "a".into(),
            chunk_index: 0,
            page_start: 1,
            page_end: 1,
            content: content.clone(),
            content_hash: sha256_hex(content.as_bytes()),
            embedding_status: "pending".into(),
        };
        store::insert_chunk(&db, &chunk).unwrap();
        let spans = [
            ("SectionHeader", 0, LABEL.len(), LB),
            ("Text", LABEL.len() + 2, content.len(), BB),
        ];
        let rows: Vec<_> = spans
            .iter()
            .enumerate()
            .map(|(i, (bt, a, z, b))| archon_docs::models::ChunkBlock {
                chunk_id: cid.clone(),
                block_idx: i as u32,
                char_start: *a,
                char_end: *z,
                page: 1,
                x0: b[0],
                y0: b[1],
                x1: b[2],
                y1: b[3],
                block_type: bt.to_string(),
                text_hash: sha256_hex(&content.as_bytes()[*a..*z]),
            })
            .collect();
        store::insert_chunk_blocks(&db, &rows).unwrap();
        db
    }

    fn sizes(label: Option<f32>) -> Vec<BlockSize> {
        vec![
            BlockSize {
                page: 1,
                bbox: LB,
                font_size: label,
                lines: u32::from(label.is_some()),
            },
            BlockSize {
                page: 1,
                bbox: BB,
                font_size: Some(11.0),
                lines: 3,
            },
        ]
    }

    /// A 9 pt label under 11 pt body text is demoted; the same label with a null size (unknown)
    /// keeps its heading and is counted as without a size.
    #[test]
    fn block_sizes_from_the_sidecar_reach_the_heading_rule_in_one_build() {
        let db = seeded("docA");
        let body_section = |label: Option<f32>| {
            let x = NativeExtras {
                sizes: sizes(label),
                figures: vec![],
            };
            persist_native_extras(&db, "docA", &x).unwrap();
            let (rows, _, _) = compute_rows(&db, "docA").unwrap();
            let body = sha256_hex(BODY.as_bytes());
            rows.into_iter()
                .find(|r| r.text_sha256 == body)
                .unwrap()
                .section_path
        };
        assert!(
            !body_section(Some(9.0)).contains(LABEL),
            "9 pt under 11 pt: demoted"
        );
        assert_eq!(block_size_coverage(&db, "docA").unwrap(), (2, 0));
        assert!(
            body_section(None).contains(LABEL),
            "a null size never demotes"
        );
        assert_eq!(
            block_size_coverage(&db, "docA").unwrap(),
            (1, 1),
            "null is counted"
        );
        assert!(
            body_section(Some(11.0)).contains(LABEL),
            "body size: still a heading"
        );
    }

    /// Kept placements become figure elements; a skipped one never does; a document whose run had
    /// no figures has none and no error; one with nothing recorded reads `None`.
    #[test]
    fn block_sizes_run_placements_become_figure_elements_without_a_folder() {
        let db = seeded("docB");
        assert_eq!(figure_inputs_from_store(&db, "docB").unwrap(), None);
        let place = |skip: Option<&str>, bbox| FigurePlacement {
            page: 1,
            xref: 7,
            bbox,
            area_share: 0.15,
            rotation: 0,
            skip: skip.map(str::to_string),
        };
        let figures = vec![
            place(None, [60.0, 200.0, 400.0, 500.0]),
            place(Some("area 0.19% of page < 2%"), [500.0, 40.0, 530.0, 70.0]),
        ];
        let x = NativeExtras {
            sizes: sizes(Some(11.0)),
            figures,
        };
        persist_native_extras(&db, "docB", &x).unwrap();
        crate::paragraphs::build_document(&db, None, "docB").unwrap();
        let inputs = figure_inputs_from_store(&db, "docB")
            .unwrap()
            .expect("recorded");
        assert_eq!(inputs.len(), 1, "the skipped placement is not an input");
        let stats = build_document(&db, None, "docB", &inputs).unwrap();
        assert_eq!(stats.figures, 1);
        let rows = list_document(&db, "docB").unwrap();
        assert_eq!(rows.iter().filter(|r| r.kind == "figure").count(), 1);
        // a run with no figure: recorded as none, no element row, no error
        let none = NativeExtras {
            sizes: sizes(Some(11.0)),
            figures: vec![],
        };
        persist_native_extras(&db, "docB", &none).unwrap();
        let inputs = figure_inputs_from_store(&db, "docB").unwrap();
        assert_eq!(inputs, Some(vec![]));
        assert_eq!(build_document(&db, None, "docB", &[]).unwrap().figures, 0);
        assert!(
            list_document(&db, "docB")
                .unwrap()
                .iter()
                .all(|r| r.kind != "figure")
        );
    }
}
