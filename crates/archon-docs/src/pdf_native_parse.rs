//! The native sidecar's block font sizes and figure placements (`native_extras`; the JSON shape is in
//! `docs/ingestion/native-extraction.md`): read from the same stdout as its blocks, written to the store
//! by the ingest that writes the chunks, so neither needs a second PyMuPDF pass after ingest.
//!
//! - Sizes go to `doc_chunk_block_sizes` (source `sidecar`), one row per stored block of the document,
//!   matched on (page, box): the chunker keeps each block's box as the sidecar wrote it. A block the
//!   sidecar could not size gets `font_size = 0, lines = 0` (unknown: the heading rule never demotes it).
//!   The document's earlier rows (`chunk-<document_id>-*`) are removed in the same script, so a second
//!   ingest leaves the same rows and no stale ones.
//! - Placements go to `doc_figure_placements`, one row per document holding every placement with its
//!   skip reason: an empty list is "no figures", a missing row is "not recorded" (a `tsv` engine, a
//!   store made before this), which `build-elements` reports.

use std::collections::{BTreeMap, HashMap};

use archon_ingest_ext::chunk::Block;
use cozo::{DataValue, DbInstance, ScriptMutability};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::errors::DocsError;

/// The `native_extras.version` this binary reads.
pub const NATIVE_EXTRAS_VERSION: u64 = 1;
/// `doc_chunk_block_sizes.source` of the rows an ingest writes from the sidecar.
pub const SIZE_SOURCE: &str = "sidecar";

/// One leaf block's font size as the sidecar measured it: `None` when no text line in its box had a
/// readable size. `page` is 1-indexed, as the block walk's.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSize {
    pub page: u32,
    pub bbox: [f32; 4],
    pub font_size: Option<f32>,
    pub lines: u32,
}

/// One image placement (page 1-indexed; bbox in the displayed frame, top-left origin, points). `skip`
/// names why the element layer leaves it out (under 2 % of the page, a degenerate box).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FigurePlacement {
    pub page: u32,
    pub xref: i64,
    pub bbox: [f32; 4],
    pub area_share: f32,
    pub rotation: i32,
    pub skip: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NativeExtras {
    pub sizes: Vec<BlockSize>,
    pub figures: Vec<FigurePlacement>,
}

/// One sidecar run's output: its blocks, and its extras when the engine wrote them.
#[derive(Clone, Debug)]
pub struct NativeRun {
    pub blocks: Vec<Block>,
    pub extras: Option<NativeExtras>,
}

/// A run reads as its blocks (`run.len()`, `run[0]`): the extras ride along.
impl std::ops::Deref for NativeRun {
    type Target = [Block];
    fn deref(&self) -> &[Block] {
        &self.blocks
    }
}

/// What `persist_native_extras` wrote for one document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtrasWritten {
    /// Block rows with a measured size.
    pub sized: usize,
    /// Block rows the sidecar could not size (`font_size` null): unknown, read as the body size.
    pub unsized_blocks: usize,
    /// Stored blocks the sidecar's JSON has no leaf for: no row (should be 0; the ingest warns).
    pub unmatched: usize,
    pub figures_kept: usize,
    pub figures_skipped: usize,
}

fn bbox_of(v: &Value) -> Option<[f32; 4]> {
    let a = v.as_array().filter(|a| a.len() == 4)?;
    let mut out = [0f32; 4];
    for (o, e) in out.iter_mut().zip(a) {
        *o = e.as_f64()? as f32;
    }
    Some(out)
}

/// The extras of the sidecar's tree: `None` when the root has no `native_extras` (the tsv engine).
/// A tree that has them must give every leaf with a box its `font_size` (a number or null) and
/// `size_lines`, and a version this binary reads; anything else is an error naming the leaf.
pub fn parse_extras(root: &Value) -> Result<Option<NativeExtras>, String> {
    let Some(extras) = root.get("native_extras") else {
        return Ok(None);
    };
    let version = extras.get("version").and_then(Value::as_u64);
    if version != Some(NATIVE_EXTRAS_VERSION) {
        return Err(format!(
            "pdf-native sidecar wrote native_extras version {version:?}; this archon reads \
             {NATIVE_EXTRAS_VERSION}: build archon from the sidecar's commit"
        ));
    }
    let figures: Vec<FigurePlacement> =
        serde_json::from_value(extras.get("figures").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("pdf-native native_extras.figures: {e}"))?;
    let mut sizes = Vec::new();
    for page in root
        .get("children")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = page.get("id").and_then(Value::as_str).unwrap_or("");
        let page0: u32 = id
            .split('/')
            .nth(2)
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("pdf-native page {id:?} has no page number in its id"))?;
        for leaf in page
            .get("children")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(bbox) = leaf.get("bbox").and_then(bbox_of) else {
                continue; // the block walk passes over a block without a box too
            };
            let name = leaf
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("without an id");
            let font_size = match leaf.get("font_size") {
                Some(Value::Null) => None,
                Some(v) => Some(v.as_f64().ok_or_else(|| {
                    format!("pdf-native block {name}: font_size {v} is not a number")
                })? as f32),
                None => return Err(format!("pdf-native block {name} has no font_size")),
            };
            let lines = leaf
                .get("size_lines")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("pdf-native block {name} has no size_lines"))?;
            sizes.push(BlockSize {
                page: page0 + 1,
                bbox,
                font_size,
                lines: u32::try_from(lines).unwrap_or(u32::MAX),
            });
        }
    }
    Ok(Some(NativeExtras { sizes, figures }))
}

fn key(page: u32, b: [f32; 4]) -> (u32, [u32; 4]) {
    (page, b.map(f32::to_bits))
}

fn storage(context: &str) -> impl Fn(anyhow::Error) -> DocsError + '_ {
    move |e| DocsError::Storage {
        message: format!("{context}: {e}"),
    }
}

/// Create `doc_figure_placements` when the store has none (a store made before it).
pub fn ensure_figure_placements(db: &DbInstance) -> Result<(), DocsError> {
    let script = ":create doc_figure_placements { document_id: String => placements: String, \
                  kept: Int, skipped: Int, source: String }";
    match crate::cozo_retry::run_script_guarded(
        db,
        script,
        BTreeMap::new(),
        ScriptMutability::Mutable,
        "create doc_figure_placements",
    ) {
        Ok(_) => Ok(()),
        Err(e)
            if crate::errors::COZO_RELATION_ALREADY_EXISTS
                .iter()
                .any(|p| e.to_string().contains(p)) =>
        {
            Ok(())
        }
        Err(e) => Err(storage("create doc_figure_placements")(e)),
    }
}

/// Write one document's sizes and placements (see the module doc), after its chunks and blocks.
pub fn persist_native_extras(
    db: &DbInstance,
    document_id: &str,
    extras: &NativeExtras,
) -> Result<ExtrasWritten, DocsError> {
    ensure_figure_placements(db)?;
    let mut by_box = HashMap::new();
    for s in &extras.sizes {
        by_box
            .entry(key(s.page, s.bbox))
            .or_insert((s.font_size, s.lines));
    }
    let blocks = crate::store::list_chunk_blocks_for_doc(db, document_id)
        .map_err(storage("read doc_chunk_blocks"))?;
    let mut out = ExtrasWritten::default();
    let mut rows = Vec::new();
    for b in blocks.values().flatten() {
        let Some(&(size, lines)) = by_box.get(&key(b.page, [b.x0, b.y0, b.x1, b.y1])) else {
            out.unmatched += 1;
            continue;
        };
        let (size, lines) = match size {
            Some(s) if lines > 0 => (s, lines),
            _ => (0.0, 0),
        };
        if lines > 0 {
            out.sized += 1;
        } else {
            out.unsized_blocks += 1;
        }
        rows.push(DataValue::List(vec![
            DataValue::from(b.chunk_id.as_str()),
            DataValue::from(i64::from(b.block_idx)),
            DataValue::from(f64::from(size)),
            DataValue::from(i64::from(lines)),
            DataValue::from(SIZE_SOURCE),
        ]));
    }
    out.figures_kept = extras.figures.iter().filter(|f| f.skip.is_none()).count();
    out.figures_skipped = extras.figures.len() - out.figures_kept;
    let placements = serde_json::to_string(&extras.figures).map_err(|e| DocsError::Storage {
        message: format!("encode figure placements: {e}"),
    })?;
    let mut params = BTreeMap::new();
    params.insert(
        "prefix".into(),
        DataValue::from(format!("chunk-{document_id}-").as_str()),
    );
    params.insert("rows".into(), DataValue::List(rows));
    params.insert("did".into(), DataValue::from(document_id));
    params.insert("pl".into(), DataValue::from(placements.as_str()));
    params.insert("kept".into(), DataValue::from(out.figures_kept as i64));
    params.insert(
        "skipped".into(),
        DataValue::from(out.figures_skipped as i64),
    );
    // one script, one transaction: the document's earlier size rows go as its new ones arrive
    crate::cozo_retry::run_script_guarded(
        db,
        "{ ?[chunk_id, block_idx] := *doc_chunk_block_sizes{chunk_id, block_idx}, \
             starts_with(chunk_id, $prefix) \
           :rm doc_chunk_block_sizes {chunk_id, block_idx} } \
         { ?[chunk_id, block_idx, font_size, lines, source] <- $rows \
           :put doc_chunk_block_sizes {chunk_id, block_idx => font_size, lines, source} } \
         { ?[document_id, placements, kept, skipped, source] <- [[$did, $pl, $kept, $skipped, 'sidecar']] \
           :put doc_figure_placements {document_id => placements, kept, skipped, source} }",
        params,
        ScriptMutability::Mutable,
        "write native sizes and placements",
    )
    .map_err(storage("write native sizes and placements"))?;
    Ok(out)
}

/// A document's figure placements as its ingest recorded them, every one with its skip reason;
/// `None` when none were recorded (a `tsv` engine, a flat-text ingest, a store made before this).
pub fn figure_placements_for_doc(
    db: &DbInstance,
    document_id: &str,
) -> Result<Option<Vec<FigurePlacement>>, DocsError> {
    ensure_figure_placements(db)?;
    let mut params = BTreeMap::new();
    params.insert("did".into(), DataValue::from(document_id));
    let rows = crate::cozo_retry::run_script_guarded(
        db,
        "?[placements] := *doc_figure_placements{document_id, placements}, document_id = $did",
        params,
        ScriptMutability::Immutable,
        "read doc_figure_placements",
    )
    .map_err(storage("read doc_figure_placements"))?;
    let Some(row) = rows.rows.first() else {
        return Ok(None);
    };
    serde_json::from_str(row[0].get_str().unwrap_or(""))
        .map(Some)
        .map_err(|e| DocsError::Storage {
            message: format!("doc_figure_placements for {document_id} does not parse: {e}"),
        })
}

#[cfg(test)]
#[path = "pdf_native_parse_tests.rs"]
mod tests;
