//! Quote verification: the fragments of a match. `build_location` turns the chunks a
//! match crosses into a `QuoteLocation` whose fragments carry the chunk box, the page in force at
//! the match (from the page-break map, or the fuzzy alignment), a sentence-tight box on that page
//! and the printed page. A match that runs over a page break inside a chunk has one fragment per
//! page, so every fragment lies on one page.

use cozo::DbInstance;

use crate::models::{ChunkArtifact, ChunkBlock, PageBreak};
use crate::quote_verify::{MatchKind, QuoteFragment, QuoteLocation, end_before_skipped};
use crate::quote_verify_printed::printed_pages;
use crate::retrieval_query::is_ignorable;
use crate::store;

/// Which page is in force at byte `offset` of a chunk, from its page-break rows (sorted by
/// offset; the first row is offset 0).
pub fn page_at(breaks: &[PageBreak], offset: usize) -> Option<u32> {
    breaks
        .iter()
        .filter(|b| b.offset_in_chunk <= offset)
        .max_by_key(|b| b.offset_in_chunk)
        .map(|b| b.page)
}

/// `s..e` of `text` without the whitespace and ignorable characters at either end.
pub(crate) fn trim(text: &str, mut s: usize, e: usize) -> (usize, usize) {
    let e = end_before_skipped(text, s, e);
    while let Some(c) = text[s..e].chars().next() {
        if !(is_ignorable(c) || c.is_whitespace()) {
            break;
        }
        s += c.len_utf8();
    }
    (s, e)
}

/// The span `s..e` of a chunk cut at the page breaks inside it: one piece per page, without the
/// white space at the break. A span on one page comes back as it is.
fn per_page(content: &str, breaks: &[PageBreak], (s, e): (usize, usize)) -> Vec<(usize, usize)> {
    let mut cuts: Vec<usize> = breaks
        .iter()
        .map(|b| b.offset_in_chunk)
        .filter(|&o| s < o && o < e && content.is_char_boundary(o))
        .collect();
    if cuts.is_empty() {
        return vec![(s, e)];
    }
    cuts.sort_unstable();
    cuts.push(e);
    let mut from = s;
    let mut pieces = Vec::with_capacity(cuts.len());
    for to in cuts {
        let (ps, pe) = trim(content, from, to);
        if ps < pe {
            pieces.push((ps, pe));
        }
        from = to;
    }
    pieces
}

fn union_box(acc: Option<[f32; 4]>, b: [f32; 4]) -> Option<[f32; 4]> {
    Some(match acc {
        None => b,
        Some(a) => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
    })
}

/// Sentence rows of one chunk as (byte_start, byte_end, page, bbox).
fn chunk_sentences(db: &DbInstance, chunk_id: &str) -> Vec<(usize, usize, u32, Option<[f32; 4]>)> {
    let mut params = std::collections::BTreeMap::new();
    params.insert("cid".to_string(), cozo::DataValue::from(chunk_id));
    let Ok(res) = crate::cozo_retry::run_script_guarded(
        db,
        "?[byte_start, byte_end, page, bbox] := \
         *doc_chunk_sentences{chunk_id, byte_start, byte_end, page, bbox}, chunk_id = $cid",
        params,
        cozo::ScriptMutability::Immutable,
        "quote_verify sentences (chunk)",
    ) else {
        return Vec::new();
    };
    res.rows
        .iter()
        .map(|r| {
            (
                r[0].get_int().unwrap_or(0).max(0) as usize,
                r[1].get_int().unwrap_or(0).max(0) as usize,
                r[2].get_int().unwrap_or(0).max(0) as u32,
                parse_bbox(r[3].get_str().unwrap_or("")),
            )
        })
        .collect()
}

/// Sentence-tight box for a byte span on `page`: the union of sentence boxes overlapping
/// the span on that page; when the chunk has no sentence rows, the union of layout blocks
/// overlapping the span on that page; `None` when neither exists.
fn tight_bbox_for(
    db: &DbInstance,
    chunk_id: &str,
    blocks: &[ChunkBlock],
    page: u32,
    span: (usize, usize),
) -> Option<[f32; 4]> {
    let (ls, le) = span;
    let overlaps = |s: usize, e: usize| s < le && ls < e;
    let sentences = chunk_sentences(db, chunk_id);
    if !sentences.is_empty() {
        let mut acc = None;
        for (s, e, p, b) in &sentences {
            if overlaps(*s, *e)
                && *p == page
                && let Some(b) = b
            {
                acc = union_box(acc, *b);
            }
        }
        if acc.is_some() {
            return acc;
        }
    }
    let mut acc = None;
    for bl in blocks {
        if overlaps(bl.char_start, bl.char_end) && bl.page == page && bl.block_type != "Table" {
            acc = union_box(acc, [bl.x0, bl.y0, bl.x1, bl.y1]);
        }
    }
    acc
}

/// `local_spans[k]` is the chunk-local byte span of the match inside `all_chunks[hit_indices[k]]`;
/// `None` for a fuzzy match (no exact span exists).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_location(
    db: &DbInstance,
    document_id: &str,
    source_path: &str,
    all_chunks: &[ChunkArtifact],
    hit_indices: &[usize],
    local_spans: Option<&[(usize, usize)]>,
    alignment_start: Option<usize>,
    source_span: String,
    similarity: f64,
    match_kind: MatchKind,
) -> QuoteLocation {
    let breaks = store::list_page_breaks_for_doc(db, document_id).unwrap_or_default();
    let blocks = store::list_chunk_blocks_for_doc(db, document_id).unwrap_or_default();
    let locators = store::list_locators_for_doc(db, document_id).unwrap_or_default();
    let printed = printed_pages(&locators, all_chunks, &blocks);
    let mut fragments: Vec<QuoteFragment> = Vec::new();
    // First and last page of each fragment.
    let mut pages: Vec<(u32, u32)> = Vec::new();
    for (k, &i) in hit_indices.iter().enumerate() {
        let chunk = &all_chunks[i];
        let chunk_breaks = breaks.get(&chunk.chunk_id).map_or(&[][..], Vec::as_slice);
        let chunk_blocks = blocks.get(&chunk.chunk_id).map_or(&[][..], Vec::as_slice);
        // A span must sit on char boundaries of the content; anything else is a bug upstream
        // and is reported as "no offsets" rather than a wrong slice.
        let span = local_spans
            .and_then(|s| s.get(k).copied())
            .filter(|&(s, e)| chunk.content.get(s..e).is_some());
        let spans = match span {
            Some(span) => per_page(&chunk.content, chunk_breaks, span)
                .into_iter()
                .map(Some)
                .collect(),
            None => vec![None],
        };
        for span in spans {
            let f = fragment_for(
                db,
                chunk,
                span,
                alignment_start,
                chunk_breaks,
                chunk_blocks,
                &printed,
            );
            // Without a page-break map the fragment names its chunk's first page, but the match
            // may lie on any page of the chunk.
            pages.push(if f.page_basis == "chunk" {
                (chunk.page_start, chunk.page_end)
            } else {
                (f.page, f.page)
            });
            fragments.push(f);
        }
    }
    QuoteLocation {
        document_id: document_id.to_string(),
        source_path: source_path.to_string(),
        page_start: pages.iter().map(|p| p.0).min().unwrap_or(0),
        page_end: pages.iter().map(|p| p.1).max().unwrap_or(0),
        similarity,
        match_kind,
        source_span,
        fragments,
        // filled by the equation step, the one caller that steps over rows
        steps_over: Vec::new(),
    }
}

/// Build a fragment for a chunk: the chunk box on the page in force, from its `doc_chunk_spatial`
/// row. The page comes from the span's start (page-break map), or from the alignment when there is
/// no span; the box is that page's, never the first page's. A sentence-tight box needs a span.
fn fragment_for(
    db: &DbInstance,
    chunk: &ChunkArtifact,
    span: Option<(usize, usize)>,
    alignment_start: Option<usize>,
    breaks: &[PageBreak],
    blocks: &[ChunkBlock],
    printed: &std::collections::BTreeMap<u32, String>,
) -> QuoteFragment {
    let spatial = store::get_chunk_spatial(db, &chunk.chunk_id).ok().flatten();
    let spatial_page = spatial.as_ref().map_or(chunk.page_start, |s| s.page_num);
    let (page, page_basis) = match (span, alignment_start) {
        (Some((s, _)), _) if page_at(breaks, s).is_some() => {
            (page_at(breaks, s).unwrap(), "offsets")
        }
        (None, Some(a)) if page_at(breaks, a).is_some() => {
            (page_at(breaks, a).unwrap(), "alignment")
        }
        _ => (spatial_page, "chunk"),
    };
    let (bbox, coord_space) = match spatial {
        Some(s) => {
            // `super_box` is the box on the chunk's first page, so it answers only for that page.
            // A match on a later page of the chunk — exact or aligned — takes that page's box, and
            // nothing when the row has no entry for it rather than another page's box.
            let on_page = if page != s.page_num {
                box_on_page(&s.blocks, page)
            } else {
                parse_bbox(&s.super_box)
            };
            // Both bbox-carrying coord spaces are trustworthy (PDF points, top-left origin);
            // "pdf-native" comes from the born-digital glyph-position extractor.
            let trusted = s.coord_space == "marker" || s.coord_space == "pdf-native";
            (on_page.filter(|_| trusted), s.coord_space)
        }
        None => (None, "none".to_string()),
    };
    let tight_bbox = span.and_then(|sp| tight_bbox_for(db, &chunk.chunk_id, blocks, page, sp));
    let page_is_known = page_basis != "chunk" || chunk.page_start == chunk.page_end;
    QuoteFragment {
        chunk_id: chunk.chunk_id.clone(),
        page,
        page_basis,
        bbox,
        coord_space,
        byte_start: span.map(|(s, _)| s),
        byte_end: span.map(|(_, e)| e),
        tight_bbox,
        page_printed: printed.get(&page).filter(|_| page_is_known).cloned(),
    }
}

/// The chunk's box on `page`, from the per-page list of its spatial row.
fn box_on_page(pages_json: &str, page: u32) -> Option<[f32; 4]> {
    let pages: serde_json::Value = serde_json::from_str(pages_json).ok()?;
    let on_page = pages
        .as_array()?
        .iter()
        .find(|p| p["page_num"].as_u64() == Some(u64::from(page)))?;
    serde_json::from_value(on_page["super_box"].clone()).ok()
}

pub(crate) fn parse_bbox(s: &str) -> Option<[f32; 4]> {
    let v: Vec<f32> = serde_json::from_str(s).ok()?;
    if v.len() == 4 {
        Some([v[0], v[1], v[2], v[3]])
    } else {
        None
    }
}

#[cfg(test)]
#[path = "quote_verify_fragments_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "quote_verify_page_break_tests.rs"]
mod page_break_tests;
