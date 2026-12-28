//! Token-aware (Marker-block) chunk persistence — the S-1 wire-in.
//!
//! Routes PDF ingest through `archon_ingest_ext::chunk::chunk_blocks` instead of the
//! legacy `chunk_with_page_anchors`, mapping `ChunkOut → ChunkArtifact` (keeping the
//! `chunk-{document_id}-{i}` id format that the satellite relations key on) and capturing
//! per-chunk bboxes into `doc_chunk_spatial`. Blocks come either from Marker (real bboxes,
//! `coord_space = "marker"`) or are synthesized from flat extracted text
//! (`coord_space = "none"`, no bboxes) so the token-aware chunker runs on the
//! poppler/pdftotext path too while preserving page lineage.

use cozo::DbInstance;

use archon_ingest_ext::chunk::{
    Block, BlockSpan, BlockType, ChunkOut, PageBoxes, chunk_blocks_default,
};
use archon_ingest_ext::layout;

use crate::chunking::page_for_offset;
use crate::errors::DocsError;
use crate::hash::sha256_str;
use crate::models::{
    ArtifactRecord, ChunkArtifact, ChunkBlock, ChunkSpatial, Locator, LocatorKind, PageBreak,
    PageOffset, ProvenanceEdgeType,
};
use crate::provenance::make_edge;
use crate::store;

/// Coordinate-space marker meaning "no spatial info" (flat-text fallback path).
pub const COORD_NONE: &str = "none";
/// Coordinate space for Marker-derived bboxes.
pub const COORD_MARKER: &str = "marker";
/// Coordinate space for blocks read from a born-digital PDF's native glyph positions
/// (`archon_pdf_native_sidecar.py` — pdftotext -tsv). Same point space as COORD_MARKER
/// (PDF points, top-left origin); kept distinct so the extraction method stays queryable
/// from `doc_chunk_spatial.coord_space`. Spatial persistence treats it exactly like Marker.
pub const COORD_PDF_NATIVE: &str = "pdf-native";

/// On-disk tamper-evidence hash version stamped on FRESH ingests (H-5). v2 folds the
/// per-block bbox into the spatial hash so tampering a `doc_chunk_blocks` row is detectable.
pub(crate) const HASH_VERSION_CURRENT: u32 = 2;

/// The per-block span component of the spatial hash, version-aware (H-5).
/// - v1: `[[char_start, char_end, page], …]`
/// - v2: `[[char_start, char_end, page, x0, y0, x1, y1], …]`
pub(crate) fn span_json_for(
    version: u32,
    blocks: impl Iterator<Item = (usize, usize, u32, [f32; 4])>,
) -> String {
    let arr: Vec<serde_json::Value> = blocks
        .map(|(cs, ce, page, b)| {
            if version >= 2 {
                serde_json::json!([cs, ce, page, b[0], b[1], b[2], b[3]])
            } else {
                serde_json::json!([cs, ce, page])
            }
        })
        .collect();
    serde_json::to_string(&arr).unwrap_or_else(|_| "[]".to_string())
}

/// Synthesize a `Block` stream from flat extracted text + page offsets (no Marker).
/// Splits on blank lines (paragraphs), assigns each paragraph the page that owns its
/// start offset (faithful to `chunk_with_page_anchors`'s running-cursor offset logic),
/// and uses a sentinel bbox. Lets the token-aware chunker run on the pdftotext path
/// while preserving `page_start/page_end` lineage.
pub fn blocks_from_text(text: &str, page_offsets: &[PageOffset]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut byte_pos = 0usize;
    let segments: Vec<&str> = text.split("\n\n").collect();
    let seg_count = segments.len();
    for (i, raw) in segments.iter().enumerate() {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let local = raw.find(trimmed).unwrap_or(0);
            let page = page_for_offset(byte_pos + local, page_offsets);
            blocks.push(Block {
                block_type: BlockType::Text,
                text: trimmed.to_string(),
                bbox: [0.0, 0.0, 0.0, 0.0],
                page,
            });
        }
        byte_pos += raw.len();
        if i + 1 < seg_count {
            byte_pos += 2; // the "\n\n" separator
        }
    }
    blocks
}

/// Map one `ChunkOut` (chunker output) to a persistable `ChunkArtifact`, preserving the
/// `chunk-{document_id}-{i}` id format the satellite relations join on.
fn chunkout_to_artifact(
    document_id: &str,
    artifact_id: &str,
    i: usize,
    out: &ChunkOut,
) -> ChunkArtifact {
    ChunkArtifact {
        chunk_id: format!("chunk-{}-{}", document_id, i),
        document_id: document_id.to_string(),
        artifact_id: artifact_id.to_string(),
        chunk_index: i as u32,
        page_start: out.page_start,
        page_end: out.page_end,
        content: out.text.clone(),
        content_hash: sha256_str(&out.text),
        embedding_status: "pending".to_string(),
    }
}

fn bbox_json(b: &[f32; 4]) -> serde_json::Value {
    serde_json::json!([b[0], b[1], b[2], b[3]])
}

fn bbox_json_string(b: &[f32; 4]) -> String {
    serde_json::to_string(&bbox_json(b)).unwrap_or_else(|_| "[]".to_string())
}

fn map_locator_kind(k: layout::LocatorKind) -> LocatorKind {
    match k {
        layout::LocatorKind::Bekker => LocatorKind::Bekker,
        layout::LocatorKind::PageNumber => LocatorKind::PageNumber,
        layout::LocatorKind::LineNumber => LocatorKind::LineNumber,
    }
}

fn block_type_str(t: BlockType) -> String {
    match t {
        BlockType::Text => "Text".into(),
        BlockType::SectionHeader => "SectionHeader".into(),
        BlockType::Table => "Table".into(),
        BlockType::ListItem => "ListItem".into(),
        BlockType::Caption => "Caption".into(),
        BlockType::Equation => "Equation".into(),
        BlockType::Footnote => "Footnote".into(),
        BlockType::FrontMatter => "FrontMatter".into(),
        BlockType::ReferenceCont => "ReferenceCont".into(),
        BlockType::Abstract => "Abstract".into(),
        BlockType::FigureText => "FigureText".into(),
        // the text of a table the extraction did not take; role `table-text` in the paragraph layer
        BlockType::TableText => "TableText".into(),
        // the level, and a run-in heading's length, travel in the type
        BlockType::Heading(level) => format!("Heading{level}"),
        BlockType::RunIn(level, chars) => format!("RunIn{level}:{chars}"),
    }
}

/// Chunk-local page-break map (P2): one `(offset_in_chunk, page)` row per page transition.
fn page_breaks_from_blocks(blocks: &[BlockSpan]) -> Vec<(usize, u32)> {
    let mut out: Vec<(usize, u32)> = Vec::new();
    let mut cur: Option<u32> = None;
    for b in blocks {
        if cur != Some(b.page) {
            out.push((b.char_start, b.page));
            cur = Some(b.page);
        }
    }
    out
}

/// Build the per-chunk spatial row, or `None` on the no-spatial (flat-text) path or when
/// the chunk carries no boxes. `blocks` holds the FULL per-page structure (lossless,
/// page-sorted): `[{"page_num", "super_box", "blocks":[[x0,y0,x1,y1],…]}, …]`. `page_num`
/// and `super_box` are the primary (page_start) page's, for indexing/overlay convenience.
/// `spatial_hash = sha256(coord_space ∥ blocks_json ∥ span_json_for(v2, blocks))` — P2/H-5.
pub(crate) fn chunkout_spatial(
    chunk_id: &str,
    out: &ChunkOut,
    coord_space: &str,
) -> Option<ChunkSpatial> {
    if coord_space == COORD_NONE || out.bboxes.is_empty() {
        return None;
    }
    let mut pages: Vec<&PageBoxes> = out.bboxes.iter().collect();
    pages.sort_by_key(|p| p.page_num);
    let full = serde_json::Value::Array(
        pages
            .iter()
            .map(|p| {
                serde_json::json!({
                    "page_num": p.page_num,
                    "super_box": bbox_json(&p.super_box),
                    "blocks": serde_json::Value::Array(p.blocks.iter().map(bbox_json).collect()),
                })
            })
            .collect(),
    );
    let blocks_json = serde_json::to_string(&full).unwrap_or_else(|_| "[]".to_string());
    let primary = pages
        .iter()
        .find(|p| p.page_num == out.page_start)
        .or_else(|| pages.first());
    let super_box = primary.map(|p| p.super_box).unwrap_or([0.0; 4]);
    let super_json =
        serde_json::to_string(&bbox_json(&super_box)).unwrap_or_else(|_| "[]".to_string());
    // P2/H-5: fold per-block char ranges + pages + bbox into the spatial hash so
    // doc_chunk_blocks rows are covered by the provenance chain.
    let span_json = span_json_for(
        HASH_VERSION_CURRENT,
        out.blocks
            .iter()
            .map(|b| (b.char_start, b.char_end, b.page, b.bbox)),
    );
    let spatial_hash = sha256_str(&format!(
        "{}\u{0}{}\u{0}{}",
        coord_space, blocks_json, span_json
    ));
    Some(ChunkSpatial {
        chunk_id: chunk_id.to_string(),
        page_num: out.page_start,
        super_box: super_json,
        blocks: blocks_json,
        coord_space: coord_space.to_string(),
        spatial_hash,
    })
}

/// Persist a token-aware chunking of `blocks`: inserts the OCR text artifact, the chunks
/// (token-budgeted, page-lineage preserved), and — when `coord_space != "none"` — each
/// chunk's `doc_chunk_spatial` row. Returns the chunks and the spatial rows written.
///
/// `full_text` is hashed for the artifact's `content_hash` (parity with the legacy path);
/// `blocks` is what actually gets chunked.
pub(crate) fn persist_block_chunks(
    db: &DbInstance,
    document_id: &str,
    artifact_id: &str,
    artifact_type: &str,
    blocks: &[Block],
    coord_space: &str,
    is_aristotle: bool,
) -> Result<(Vec<ChunkArtifact>, Vec<ChunkSpatial>), DocsError> {
    // S-3: strip + capture standalone Bekker / page-number blocks as citation locators
    // before chunking, so they leave the embed text but become resolvable anchors.
    let (clean_blocks, locator_hits) = layout::extract_locators(blocks, is_aristotle);
    // Guard: if EVERY block was a standalone number, don't strip the document down to
    // nothing (which would yield zero chunks) — keep the content, capture no locators.
    let (clean_blocks, locator_hits) = if clean_blocks.is_empty() && !blocks.is_empty() {
        (blocks.to_vec(), Vec::new())
    } else {
        (clean_blocks, locator_hits)
    };

    // Artifact content_hash reflects the ACTUAL ingested content (post strip / table-render),
    // not the pdftotext layer — faithful on the Marker path where the two differ.
    let artifact_content = clean_blocks
        .iter()
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let artifact = ArtifactRecord {
        artifact_id: artifact_id.to_string(),
        document_id: document_id.to_string(),
        artifact_type: artifact_type.to_string(),
        content_hash: sha256_str(&artifact_content),
        created_at: chrono::Utc::now().to_rfc3339(),
        provenance_record_id: String::new(),
    };
    store::insert_artifact(db, &artifact).map_err(|e| DocsError::Storage {
        message: e.to_string(),
    })?;

    for (i, h) in locator_hits.iter().enumerate() {
        store::insert_locator(
            db,
            &Locator {
                locator_id: format!("loc-{}-{}", document_id, i),
                document_id: document_id.to_string(),
                page_num: h.page,
                kind: map_locator_kind(h.kind),
                value: h.value.clone(),
                bbox: bbox_json_string(&h.bbox),
            },
        )
        .map_err(|e| DocsError::Storage {
            message: e.to_string(),
        })?;
    }

    let chunkouts = chunk_blocks_default(&clean_blocks);
    let mut chunks = Vec::with_capacity(chunkouts.len());
    let mut spatials = Vec::new();
    for (i, out) in chunkouts.iter().enumerate() {
        let chunk = chunkout_to_artifact(document_id, artifact_id, i, out);
        store::insert_chunk(db, &chunk).map_err(|e| DocsError::Storage {
            message: e.to_string(),
        })?;
        if let Some(spatial) = chunkout_spatial(&chunk.chunk_id, out, coord_space) {
            store::insert_chunk_spatial(db, &spatial).map_err(|e| DocsError::Storage {
                message: e.to_string(),
            })?;
            spatials.push(spatial);
        }
        // P2: page-break map (page-exact cites) — derived from the blocks; written on BOTH
        // paths (page precision needs no bbox). Per-block map (sentence-tight bbox) — Marker only.
        let breaks = page_breaks_from_blocks(&out.blocks);
        if !breaks.is_empty() {
            let rows: Vec<PageBreak> = breaks
                .iter()
                .map(|(off, page)| PageBreak {
                    chunk_id: chunk.chunk_id.clone(),
                    offset_in_chunk: *off,
                    page: *page,
                })
                .collect();
            store::insert_page_breaks(db, &rows).map_err(|e| DocsError::Storage {
                message: e.to_string(),
            })?;
        }
        // Any bbox-carrying coord space (marker, pdf-native) persists per-block rows —
        // doc_chunk_blocks is what the sentence layer derives tight bboxes from.
        if coord_space != COORD_NONE && !out.blocks.is_empty() {
            let mut rows: Vec<ChunkBlock> = Vec::with_capacity(out.blocks.len());
            for (bi, bl) in out.blocks.iter().enumerate() {
                // text_hash = sha256 of the exact bytes the block's span selects in the
                // chunk content (char_* columns hold BYTE offsets). A span that is not a
                // valid byte range on a char boundary is a corrupt block: refuse loudly
                // rather than store a row whose hash could never be recomputed.
                let text_hash = block_text_hash(
                    &chunk.content,
                    bl.char_start,
                    bl.char_end,
                    &chunk.chunk_id,
                    bi,
                )?;
                rows.push(ChunkBlock {
                    chunk_id: chunk.chunk_id.clone(),
                    block_idx: bi as u32,
                    char_start: bl.char_start,
                    char_end: bl.char_end,
                    page: bl.page,
                    x0: bl.bbox[0],
                    y0: bl.bbox[1],
                    x1: bl.bbox[2],
                    y1: bl.bbox[3],
                    block_type: block_type_str(bl.block_type),
                    text_hash,
                });
            }
            store::insert_chunk_blocks(db, &rows).map_err(|e| DocsError::Storage {
                message: e.to_string(),
            })?;
        }
        chunks.push(chunk);
    }

    store::insert_provenance_edge(
        db,
        &make_edge(artifact_id, document_id, ProvenanceEdgeType::DerivedFrom),
    )
    .map_err(|e| DocsError::Storage {
        message: e.to_string(),
    })?;

    Ok((chunks, spatials))
}

/// sha256 of the exact bytes a block's span selects in its chunk content.
/// `start..end` are BYTE offsets (the `char_*` column names are historical). A span that
/// is out of range or cuts a multi-byte character is a corrupt block and is refused
/// loudly: a row whose hash could never be recomputed must not be stored.
pub(crate) fn block_text_hash(
    content: &str,
    start: usize,
    end: usize,
    chunk_id: &str,
    block_idx: usize,
) -> Result<String, DocsError> {
    let text = content.get(start..end).ok_or_else(|| DocsError::Storage {
        message: format!(
            "block {block_idx} of {chunk_id} has span {start}..{end} outside the chunk content or off a char boundary (len {})",
            content.len()
        ),
    })?;
    Ok(sha256_str(text))
}

#[cfg(test)]
#[path = "block_chunking_tests.rs"]
mod tests;
