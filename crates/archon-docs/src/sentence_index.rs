//! The sentence layer (index-overhaul S2+S3): `doc_chunk_sentences`.
//!
//! A durable, deterministic sentence segmentation of the store's text-of-record —
//! the one layer standing between the block/byte/bbox machinery and sentence-level
//! verbatim granularity. Every chunk's content is segmented into byte-span sentences;
//! each sentence carries its sha256, its page (derived once from
//! `doc_chunk_page_breaks`) and a tight bbox (derived once from the
//! byte-overlapping `doc_chunk_blocks` on that page; "" when the extraction path
//! has no boxes — the D-contract's degradation case).
//!
//! Determinism contract: identical `(content, segmenter version)` produces an
//! identical table. `DERIVATION_VERSION` bumps on any rule change.
//!
//! Ported from archon-cli (primary) `sentence_index.rs`.
//! Store calls re-homed to v3's modular `store/` layout.

use std::collections::BTreeMap;

use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::errors::DocsError;
use crate::store;

pub use crate::sentence_index_segment::segment_sentences;

pub const DERIVATION_VERSION: &str = "sent-v1";

// ── schema ─────────────────────────────────────────────────────────────────────────────

/// Ensure the `doc_chunk_sentences` relation exists. Idempotent.
/// Called from `schema::ensure_doc_schema()`; defined here so ownership of the
/// sentence schema lives alongside the segmentation logic.
pub fn ensure_sentence_schema(db: &DbInstance) -> Result<(), DocsError> {
    match db.run_script(
        r#":create doc_chunk_sentences {
    chunk_id: String,
    sentence_idx: Int =>
    byte_start: Int,
    byte_end: Int,
    text_sha256: String,
    page: Int,
    bbox: String,
    derivation_version: String
}"#,
        Default::default(),
        ScriptMutability::Mutable,
    ) {
        Ok(_) => Ok(()),
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("already exists") || msg.contains("conflicts with an existing") {
                Ok(())
            } else {
                Err(DocsError::Storage {
                    message: format!("create doc_chunk_sentences: {msg}"),
                })
            }
        }
    }
}

// ── build + store ──────────────────────────────────────────────────────────────────────

pub struct SentenceBuildStats {
    pub chunks: usize,
    pub sentences: usize,
    pub with_bbox: usize,
    pub with_page: usize,
}

/// Marker block types whose box is a FIGURE region (used for figure-box inheritance).
fn is_figure_block(block_type: &str) -> bool {
    matches!(
        block_type,
        "Figure" | "Picture" | "FigureGroup" | "Image" | "PictureGroup"
    )
}

/// Blocks whose chunk text is not the PDF's prose: display equations (LaTeX) and
/// tables (the chunker's `[TABLE] Page N, R rows × C columns` rendering of the
/// cells). They are paragraph or element rows with a box, not sentences, so the sentence
/// layer skips them and the prose gates never draw such text as a "sentence".
fn is_non_prose_block(block_type: &str) -> bool {
    matches!(block_type, "Equation" | "Table")
}

/// Rebuild the sentence rows for one document — deterministic, and BATCHED: one
/// guarded delete + one guarded multi-row insert for the whole document (the
/// per-chunk version cycled the cross-process write lock ~150× per document and
/// turned the full-corpus build into hours).
///
/// Bbox derivation (in priority order):
/// 1. TIGHT: union of byte-overlapping TEXT blocks. Blocks are matched by byte
///    overlap alone; when the overlapping blocks span multiple pages (a sentence
///    crossing a page break, or off-by-one page attribution at chunk edges), the
///    union is restricted to the sentence's START page — this fixes the
///    page-attribution misses of the strict `block.page == page` rule.
/// 2. FIGURE-INHERITED: a sentence with no text-block overlap (image-OCR side-channel
///    text) inherits the union of FIGURE-type block boxes on its page, when the
///    document has any — coarser than line-tight, but a real drawable location.
/// 3. NONE: bbox = "" (the D-contract degradation case, counted).
pub fn rebuild_document(
    db: &DbInstance,
    document_id: &str,
) -> Result<SentenceBuildStats, DocsError> {
    ensure_sentence_schema(db)?;
    let chunks = store::list_chunks_for_doc(db, document_id).map_err(storage)?;
    let mut stats = SentenceBuildStats {
        chunks: 0,
        sentences: 0,
        with_bbox: 0,
        with_page: 0,
    };

    // Doc-wide batched reads: ONE query for all blocks and ONE for all page
    // breaks (grouped per chunk), instead of two guarded queries per chunk —
    // the per-chunk pattern cost ~0.6s/chunk in exclusive-lock round trips and
    // made rebuild time linear in chunk count (measured: 223-chunk doc = 130s).
    let mut all_breaks = store::list_page_breaks_for_doc(db, document_id).unwrap_or_default();
    let mut all_blocks = store::list_chunk_blocks_for_doc(db, document_id).unwrap_or_default();

    // Doc-wide page → union-of-figure-boxes map (for inheritance), gathered once.
    let mut figure_boxes: BTreeMap<u32, [f32; 4]> = BTreeMap::new();
    let mut per_chunk: Vec<(
        &crate::models::ChunkArtifact,
        Vec<crate::models::PageBreak>,
        Vec<crate::models::ChunkBlock>,
    )> = Vec::new();
    for chunk in &chunks {
        let breaks = all_breaks.remove(&chunk.chunk_id).unwrap_or_default();
        let blocks = all_blocks.remove(&chunk.chunk_id).unwrap_or_default();
        for bl in &blocks {
            if is_figure_block(&bl.block_type) {
                let e = figure_boxes
                    .entry(bl.page)
                    .or_insert([bl.x0, bl.y0, bl.x1, bl.y1]);
                *e = [
                    e[0].min(bl.x0),
                    e[1].min(bl.y0),
                    e[2].max(bl.x1),
                    e[3].max(bl.y1),
                ];
            }
        }
        per_chunk.push((chunk, breaks, blocks));
    }

    let mut rows: Vec<DataValue> = Vec::new();
    for (chunk, breaks, blocks) in &per_chunk {
        let spans = segment_sentences(&chunk.content);
        for (idx, (b0, b1)) in spans.iter().enumerate() {
            let page = page_at(breaks, *b0).unwrap_or(chunk.page_start);
            // 1. TIGHT: byte-overlap first; page restriction only to break multi-page ties.
            //    (doc_chunk_blocks' char_* columns hold bytes — bytes-to-bytes discipline.)
            let overlapping: Vec<&crate::models::ChunkBlock> = blocks
                .iter()
                .filter(|bl| {
                    !is_figure_block(&bl.block_type) && bl.char_start < *b1 && bl.char_end > *b0
                })
                .collect();
            if !overlapping.is_empty()
                && overlapping
                    .iter()
                    .all(|bl| is_non_prose_block(&bl.block_type))
            {
                continue; // equations and table renderings are not sentences
            }
            let pages: std::collections::BTreeSet<u32> =
                overlapping.iter().map(|bl| bl.page).collect();
            let chosen_page = if pages.len() > 1 {
                pages.iter().next().copied()
            } else {
                None
            };
            let mut bb: Option<[f32; 4]> = None;
            for bl in &overlapping {
                if let Some(cp) = chosen_page {
                    // multi-page overlap: keep the sentence's start-side page only
                    if bl.page != cp {
                        continue;
                    }
                }
                bb = Some(match bb {
                    None => [bl.x0, bl.y0, bl.x1, bl.y1],
                    Some(u) => [
                        u[0].min(bl.x0),
                        u[1].min(bl.y0),
                        u[2].max(bl.x1),
                        u[3].max(bl.y1),
                    ],
                });
            }
            // 2. FIGURE-INHERITED for image-OCR side-channel text.
            if bb.is_none()
                && let Some(f) = figure_boxes.get(&page)
            {
                bb = Some(*f);
            }
            let bbox_s = bb
                .map(|b| format!("[{},{},{},{}]", b[0], b[1], b[2], b[3]))
                .unwrap_or_default();
            if bb.is_some() {
                stats.with_bbox += 1;
            }
            if page > 0 {
                stats.with_page += 1;
            }
            let text = &chunk.content[*b0..*b1];
            rows.push(DataValue::List(vec![
                DataValue::from(chunk.chunk_id.as_str()),
                DataValue::from(idx as i64),
                DataValue::from(*b0 as i64),
                DataValue::from(*b1 as i64),
                DataValue::from(crate::hash::sha256_str(text).as_str()),
                DataValue::from(page as i64),
                DataValue::from(bbox_s.as_str()),
                DataValue::from(DERIVATION_VERSION),
            ]));
            stats.sentences += 1;
        }
        stats.chunks += 1;
    }

    // ONE guarded delete for the whole document (join through doc_chunks)…
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    crate::cozo_retry::run_script_guarded(
        db,
        "?[chunk_id, sentence_idx] := *doc_chunks{chunk_id, document_id}, document_id = $did, \
         *doc_chunk_sentences{chunk_id, sentence_idx} \
         :rm doc_chunk_sentences { chunk_id, sentence_idx }",
        params,
        ScriptMutability::Mutable,
        "rm doc_chunk_sentences (doc)",
    )
    .map_err(|e| DocsError::Storage {
        message: format!("rm sentences: {e}"),
    })?;
    // …and ONE guarded batched insert (chunked to keep single scripts bounded).
    for batch in rows.chunks(5000) {
        let mut params = BTreeMap::new();
        params.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        crate::cozo_retry::run_script_guarded(
            db,
            "?[chunk_id, sentence_idx, byte_start, byte_end, text_sha256, page, bbox, \
             derivation_version] <- $rows \
             :put doc_chunk_sentences { chunk_id, sentence_idx => byte_start, byte_end, \
             text_sha256, page, bbox, derivation_version }",
            params,
            ScriptMutability::Mutable,
            "put doc_chunk_sentences",
        )
        .map_err(|e| DocsError::Storage {
            message: format!("put sentences: {e}"),
        })?;
    }
    Ok(stats)
}

fn page_at(breaks: &[crate::models::PageBreak], byte: usize) -> Option<u32> {
    breaks
        .iter()
        .filter(|b| b.offset_in_chunk <= byte)
        .max_by_key(|b| b.offset_in_chunk)
        .map(|b| b.page)
}

/// Verify a sample of stored sentences: re-slice the chunk content by the stored
/// byte span and compare sha256. Returns `(checked, mismatches)`.
pub fn verify_sample(
    db: &DbInstance,
    sample: usize,
    seed: u64,
) -> Result<(usize, usize), DocsError> {
    let out = db
        .run_script(
            "?[chunk_id, sentence_idx, byte_start, byte_end, text_sha256] := \
             *doc_chunk_sentences{chunk_id, sentence_idx, byte_start, byte_end, text_sha256}",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .map_err(|e| DocsError::Storage {
            message: format!("sentence sample: {e}"),
        })?;
    if out.rows.is_empty() {
        return Ok((0, 0));
    }
    // deterministic LCG sample
    let mut state = seed;
    let mut pick = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize
    };
    let mut mismatches = 0usize;
    let mut checked = 0usize;
    let mut content_cache: BTreeMap<String, String> = BTreeMap::new();
    for _ in 0..sample.min(out.rows.len()) {
        let row = &out.rows[pick() % out.rows.len()];
        let chunk_id = row[0].get_str().unwrap_or_default().to_string();
        let (b0, b1) = (
            row[2].get_int().unwrap_or(0) as usize,
            row[3].get_int().unwrap_or(0) as usize,
        );
        let want = row[4].get_str().unwrap_or_default();
        let content = match content_cache.get(&chunk_id) {
            Some(c) => c.clone(),
            None => {
                let mut p = BTreeMap::new();
                p.insert("c".to_string(), DataValue::from(chunk_id.as_str()));
                let r = db
                    .run_script(
                        "?[content] := *doc_chunks{chunk_id, content}, chunk_id = $c",
                        p,
                        ScriptMutability::Immutable,
                    )
                    .map_err(|e| DocsError::Storage {
                        message: format!("chunk read: {e}"),
                    })?;
                let c = r
                    .rows
                    .first()
                    .and_then(|row| row[0].get_str())
                    .unwrap_or_default()
                    .to_string();
                content_cache.insert(chunk_id.clone(), c.clone());
                c
            }
        };
        checked += 1;
        let ok = content
            .get(b0..b1)
            .map(|s| crate::hash::sha256_str(s) == want)
            .unwrap_or(false);
        if !ok {
            mismatches += 1;
        }
    }
    Ok((checked, mismatches))
}

fn storage(e: anyhow::Error) -> DocsError {
    DocsError::Storage {
        message: e.to_string(),
    }
}

#[cfg(test)]
#[path = "sentence_index_tests.rs"]
mod tests;
