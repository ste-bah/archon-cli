//! V-3/V-4 — quote verification. Locate a (dissertation) quote in the corpus and return where it
//! is — document, page(s), and per-fragment bboxes — so a citation can be verified against the
//! source and a PDF highlight drawn. Catches misquotes/hallucinated quotes: an exact match confirms
//! the quote verbatim; a fuzzy match surfaces near-misses (OCR noise, transcription drift) with a
//! similarity score; no match means it is not in the corpus.
//!
//! Matching is whitespace/punctuation-normalized (smart quotes, dashes, soft hyphens and
//! zero-width characters, collapsed whitespace) with an offset map back to the ORIGINAL text, so
//! the returned span is verbatim source
//! and fragments attribute to the exact chunks a quote crosses. Fuzzy matching uses approximate
//! substring alignment (Sellers) so an OCR/transcription-drifted quote still resolves with a score.
//! A quote copied around a display equation is found exactly with the equation rows left out
//! (`quote_verify_equations.rs`).

use cozo::DbInstance;

use crate::errors::DocsError;
use crate::models::ChunkArtifact;
use crate::quote_verify_fragments::build_location;
use crate::retrieval::{self, SearchMode};
use crate::retrieval_query::{is_ignorable, matched_chars};
use crate::store;

#[path = "quote_verify_equations.rs"]
mod equations;

pub use crate::quote_verify_fragments::page_at;
pub use equations::{SteppedEquation, Verdict, steps_named};

/// Below this similarity a document is not reported as a location at all.
const REPORT_FLOOR: f64 = 0.60;
/// How many FTS candidate documents to reconstruct + match against.
const MAX_CANDIDATE_DOCS: usize = 8;

/// Whether the located text matched the quote verbatim (normalized) or approximately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchKind {
    Exact,
    Fuzzy,
}

/// The part of the match on one page of one chunk, with its page + bbox (for a PDF highlight).
#[derive(Clone, Debug)]
pub struct QuoteFragment {
    pub chunk_id: String,
    /// Page of the matched text. With offsets this is the page in force at `byte_start`
    /// according to `doc_chunk_page_breaks` (a sentence on the second page of a two-page
    /// chunk reports that second page); for a fuzzy match it is the page at the approximate
    /// alignment; failing both, the chunk's spatial page. `page_basis` says which.
    pub page: u32,
    /// `"offsets"` (exact span + page-break map), `"alignment"` (fuzzy alignment position +
    /// page-break map) or `"chunk"` (no page-break map: the chunk's first page).
    pub page_basis: &'static str,
    /// The chunk's box `[x0,y0,x1,y1]` on `page`; for a fuzzy match that is the page the
    /// alignment lands on, not necessarily the chunk's first. `None` on the pdftotext path
    /// (no real bbox), or when the spatial row lists no box for that page.
    pub bbox: Option<[f32; 4]>,
    pub coord_space: String,
    /// Chunk-local UTF-8 BYTE span of the matched text in `doc_chunks.content`
    /// (`content[byte_start..byte_end]` is the verbatim matched text of this fragment).
    /// `None` for a fuzzy match: an approximate alignment has no exact span and none is
    /// invented.
    pub byte_start: Option<usize>,
    pub byte_end: Option<usize>,
    /// Union of the sentence boxes (falling back to layout blocks) on `page` that overlap
    /// the byte span — a sentence-tight highlight rather than the whole chunk. `None`
    /// without offsets or without any box on that page.
    pub tight_bbox: Option<[f32; 4]>,
    /// The number printed on `page`, when the document's other pages bear it out (see
    /// `quote_verify_printed`). `None` where the page itself is not certain.
    pub page_printed: Option<String>,
}

/// Where a quote was located in one document.
#[derive(Clone, Debug)]
pub struct QuoteLocation {
    pub document_id: String,
    pub source_path: String,
    /// First and last page of the match. Where a fragment's `page_basis` is `"chunk"`, the pages
    /// of its chunk count, because the match may lie on any of them.
    pub page_start: u32,
    pub page_end: u32,
    /// 1.0 = verbatim (normalized) substring; `<1.0` = approximate.
    pub similarity: f64,
    pub match_kind: MatchKind,
    /// The verbatim SOURCE text over the matched span — compare against the quote to spot misquotes.
    pub source_span: String,
    /// The pieces of the match in reading order, each with page + bbox: one per chunk it crosses
    /// and, inside a chunk, one per page. A match that steps over equation rows has one per prose
    /// piece. So a chunk can appear more than once. A fuzzy match has one fragment.
    pub fragments: Vec<QuoteFragment>,
    /// The display-equation rows an exact match stepped over, in reading order;
    /// empty when the quote was found as the text reads.
    pub steps_over: Vec<SteppedEquation>,
}

/// Locate a quote across the corpus. FTS-narrows to candidate documents, reconstructs each and
/// matches (exact then fuzzy), and returns the locations ranked best-first (exact before fuzzy,
/// higher similarity first). Empty when nothing reaches [`REPORT_FLOOR`].
pub fn locate_quote(
    db: &DbInstance,
    quote: &str,
    max_results: usize,
) -> Result<Vec<QuoteLocation>, DocsError> {
    let mut doc_ids = candidate_documents(db, quote)?;
    doc_ids.truncate(MAX_CANDIDATE_DOCS);

    let mut locations: Vec<QuoteLocation> = Vec::new();
    for doc_id in doc_ids {
        if let Some(loc) = find_fragment_bboxes(db, &doc_id, quote)? {
            locations.push(loc);
        }
    }
    locations.sort_by(rank);
    locations.truncate(max_results);
    Ok(locations)
}

/// Exact before fuzzy; a match as the text reads before one that steps over equations;
/// then higher similarity; then earlier pages (stable, deterministic).
fn rank(a: &QuoteLocation, b: &QuoteLocation) -> std::cmp::Ordering {
    (a.match_kind == MatchKind::Fuzzy)
        .cmp(&(b.match_kind == MatchKind::Fuzzy))
        .then((!a.steps_over.is_empty()).cmp(&!b.steps_over.is_empty()))
        .then(
            b.similarity
                .partial_cmp(&a.similarity)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
        .then(a.page_start.cmp(&b.page_start))
}

/// FTS candidate documents for the quote (distinct, in relevance order). Falls back to hybrid search
/// when exact FTS finds nothing (a heavily drifted quote may only surface semantically).
fn candidate_documents(db: &DbInstance, quote: &str) -> Result<Vec<String>, DocsError> {
    let mut ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |results: &[retrieval::SearchResult], ids: &mut Vec<String>| {
        for r in results {
            if seen.insert(r.document_id.clone()) {
                ids.push(r.document_id.clone());
            }
        }
    };
    let exact = retrieval::search_with_mode(
        db,
        quote,
        24,
        SearchMode::Exact,
        retrieval::RetrievalWeights::default(),
    )?;
    push(&exact.results, &mut ids);
    if ids.is_empty() {
        let hybrid = retrieval::search(db, quote, 24)?;
        push(&hybrid.results, &mut ids);
    }
    Ok(ids)
}

/// Within one document, find the fragments (chunks + bboxes) whose reconstructed text contains the
/// quote verbatim (normalized), or best-approximates it. Returns `None` below [`REPORT_FLOOR`].
pub fn find_fragment_bboxes(
    db: &DbInstance,
    document_id: &str,
    quote: &str,
) -> Result<Option<QuoteLocation>, DocsError> {
    let mut chunks = store::list_chunks_for_doc(db, document_id).map_err(storage)?;
    if chunks.is_empty() {
        return Ok(None);
    }
    // Reading order: page, then chunk index within the page.
    chunks.sort_by(|a, b| {
        a.page_start
            .cmp(&b.page_start)
            .then(a.chunk_index.cmp(&b.chunk_index))
    });
    let doc = Reconstructed::build(&chunks);
    let q = normalize(quote).chars;
    if q.is_empty() {
        return Ok(None);
    }

    let source_path = store::get_doc_source(db, document_id)
        .ok()
        .flatten()
        .map(|d| d.source_path)
        .unwrap_or_default();

    // Exact (normalized) substring across the concatenated chunks: as search reads the text, then,
    // failing that, with whitespace after a zero-width space kept (in an abbreviation list,
    // 'SART\u{200B} Sustained' is a word space, not a line break).
    let exact = exact_span(&doc.original, &doc.norm, &q).or_else(|| {
        let q_kept = normalize_keeping_breaks(quote).chars;
        exact_span(
            &doc.original,
            &normalize_keeping_breaks(&doc.original),
            &q_kept,
        )
    });
    if let Some((a, b)) = exact {
        let hit_chunks = doc.chunks_in_range(a, b);
        // Chunk-local byte span of the match inside each crossed chunk.
        let local: Vec<(usize, usize)> = hit_chunks
            .iter()
            .map(|&i| {
                let (s, e, _) = doc.chunk_ranges[i];
                (a.max(s) - s, b.min(e) - s)
            })
            .collect();
        return Ok(Some(build_location(
            db,
            document_id,
            &source_path,
            &chunks,
            &hit_chunks,
            Some(&local),
            None,
            doc.original[a..b].to_string(),
            1.0,
            MatchKind::Exact,
        )));
    }

    // a quote copied around a display equation (a PDF viewer's copy, pdftotext's page
    // text) is exact against the text with the document's `Equation` rows left out.
    if let Some(loc) =
        equations::step_over_equations(db, document_id, &source_path, &chunks, &doc, quote)?
    {
        return Ok(Some(loc));
    }

    // Fuzzy: best approximate-substring alignment within the single best chunk.
    let mut best: Option<(usize, f64, usize)> = None; // (chunk index, similarity, alignment end byte)
    for (i, chunk) in chunks.iter().enumerate() {
        let cn = normalize(&chunk.content);
        if cn.chars.is_empty() {
            continue;
        }
        let (sim, end_idx) = approx_substring_alignment(&q, &cn.chars);
        if best.map(|(_, s, _)| sim > s).unwrap_or(true) {
            best = Some((i, sim, cn.orig_byte[end_idx.min(cn.chars.len())]));
        }
    }
    if let Some((i, sim, end_byte)) = best
        && sim >= REPORT_FLOOR
    {
        let hit = &chunks[i];
        // The alignment's end is a measured position; the quote's start is roughly its own
        // length before it. That is enough to pick the page inside a multi-page chunk, and
        // is reported as an alignment-based page — never as an offset.
        let approx_start = end_byte.saturating_sub(quote.len()).min(hit.content.len());
        return Ok(Some(build_location(
            db,
            document_id,
            &source_path,
            &chunks,
            &[i],
            None,
            Some(approx_start),
            hit.content.clone(),
            sim,
            MatchKind::Fuzzy,
        )));
    }
    Ok(None)
}

fn storage(e: anyhow::Error) -> DocsError {
    DocsError::Storage {
        message: e.to_string(),
    }
}

// ---- normalization + reconstruction --------------------------------------------------------------

/// A normalized string plus a map from each normalized char index to its ORIGINAL byte offset.
/// `orig_byte` has `chars.len() + 1` entries (the last is the original length sentinel), so a match
/// over `chars[i..j]` maps to the original byte span `orig_byte[i]..orig_byte[j]`.
struct Normalized {
    chars: Vec<char>,
    orig_byte: Vec<usize>,
}

/// Fold a char for matching: smart quotes/dashes → ascii, whitespace unified, everything
/// lowercased. The soft hyphen and the zero-width characters never get here: `normalize` reads
/// the text through retrieval's `matched_chars`, the one rule search and verification share.
fn fold_char(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{2032}' | '`' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2033}' => '"',
        '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
        '\u{00A0}' => ' ',
        c if c.is_whitespace() => ' ',
        c => c.to_ascii_lowercase(),
    }
}

/// Latin f-ligature (and long-s) compatibility codepoints → their letter sequences.
/// XeLaTeX/Latin-Modern born-digital PDFs emit U+FB00-family codepoints for ff/ffi/…
/// in ordinary English words ("diﬀicult"), which no admissibility probe flags (those
/// detect DROPPED ligatures) — so the fold must happen here or exact matching fails
/// against quotes typed with plain letters. One-to-many: handled in `normalize`,
/// every expanded char mapping back to the ligature's original byte offset.
fn fold_ligature(c: char) -> Option<&'static str> {
    match c {
        '\u{FB00}' => Some("ff"),
        '\u{FB01}' => Some("fi"),
        '\u{FB02}' => Some("fl"),
        '\u{FB03}' => Some("ffi"),
        '\u{FB04}' => Some("ffl"),
        '\u{FB05}' | '\u{FB06}' => Some("st"), // ﬅ (long s-t) / ﬆ
        _ => None,
    }
}

/// Normalize a string as search reads it (`matched_chars`), collapsing whitespace runs to one space
/// and tracking original byte offsets.
fn normalize(s: &str) -> Normalized {
    normalize_chars(s, matched_chars(s))
}

/// [`normalize`] that keeps whitespace after a zero-width space or soft hyphen (the ignorable
/// characters themselves are still skipped): the reading `find_fragment_bboxes` tries second.
fn normalize_keeping_breaks(s: &str) -> Normalized {
    normalize_chars(s, s.char_indices().filter(|&(_, c)| !is_ignorable(c)))
}

fn normalize_chars(s: &str, kept: impl Iterator<Item = (usize, char)>) -> Normalized {
    let mut chars = Vec::new();
    let mut orig_byte = Vec::new();
    let mut prev_space = false;
    for (byte, c) in kept {
        if let Some(expansion) = fold_ligature(c) {
            // One ligature → several letters; each maps to the ligature's byte so
            // matched spans still slice the original text on char boundaries.
            for f in expansion.chars() {
                chars.push(f);
                orig_byte.push(byte);
            }
            prev_space = false;
            continue;
        }
        match fold_char(c) {
            ' ' => {
                if prev_space || chars.is_empty() {
                    continue; // collapse runs; drop leading whitespace
                }
                chars.push(' ');
                orig_byte.push(byte);
                prev_space = true;
            }
            f => {
                chars.push(f);
                orig_byte.push(byte);
                prev_space = false;
            }
        }
    }
    // Drop a single trailing space so it never anchors a boundary.
    if chars.last() == Some(&' ') {
        chars.pop();
        orig_byte.pop();
    }
    orig_byte.push(s.len()); // sentinel
    Normalized { chars, orig_byte }
}

/// The document's chunks concatenated (original + normalized), with each chunk's ORIGINAL byte range
/// recorded so a matched byte range attributes back to the chunks it crosses.
struct Reconstructed {
    original: String,
    norm: Normalized,
    /// (orig_start, orig_end, chunk_index) in `original`, in reading order.
    chunk_ranges: Vec<(usize, usize, usize)>,
}

impl Reconstructed {
    fn build(chunks: &[ChunkArtifact]) -> Reconstructed {
        let mut original = String::new();
        let mut chunk_ranges = Vec::with_capacity(chunks.len());
        for (i, c) in chunks.iter().enumerate() {
            if i > 0 {
                original.push('\n'); // boundary → normalizes to a collapsible space
            }
            let start = original.len();
            original.push_str(&c.content);
            chunk_ranges.push((start, original.len(), i));
        }
        let norm = normalize(&original);
        Reconstructed {
            original,
            norm,
            chunk_ranges,
        }
    }

    /// Chunk indices whose original byte range overlaps `[a, b)`.
    fn chunks_in_range(&self, a: usize, b: usize) -> Vec<usize> {
        self.chunk_ranges
            .iter()
            .filter(|(s, e, _)| *s < b && a < *e)
            .map(|(_, _, i)| *i)
            .collect()
    }
}

/// The original byte span of `q`'s first occurrence in `norm`, ending at its last matched character.
fn exact_span(original: &str, norm: &Normalized, q: &[char]) -> Option<(usize, usize)> {
    let start = find_subslice(&norm.chars, q)?;
    let a = norm.orig_byte[start];
    Some((
        a,
        end_before_skipped(original, a, norm.orig_byte[start + q.len()]),
    ))
}

/// `end` moved back over characters matching skipped after the last matched one, so
/// an exact span never ends on a zero-width space or the line break taken at one.
pub(crate) fn end_before_skipped(text: &str, start: usize, mut end: usize) -> usize {
    while let Some(c) = text[start..end].chars().next_back() {
        if !(is_ignorable(c) || c.is_whitespace()) {
            break;
        }
        end -= c.len_utf8();
    }
    end
}

/// First index where `needle` occurs in `haystack` (naive; needles are short quotes).
fn find_subslice(haystack: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Similarity of the BEST approximate-substring alignment of `pattern` within `text`, in `[0,1]`
/// (`1.0` = `pattern` occurs exactly). Sellers' algorithm: a Levenshtein DP whose first row is 0 so
/// the match may start anywhere; the answer is the min over the last DP row. O(|pattern|·|text|).
/// Only the tests call it now that matching scores through retrieval's rule.
#[cfg(test)]
fn approx_substring_similarity(pattern: &[char], text: &[char]) -> f64 {
    approx_substring_alignment(pattern, text).0
}

/// The best alignment's similarity and the index in `text` just past where it ends (the
/// column of the minimal last-row cost; ties resolve to the earliest end).
fn approx_substring_alignment(pattern: &[char], text: &[char]) -> (f64, usize) {
    let m = pattern.len();
    if m == 0 {
        return (0.0, 0);
    }
    let mut prev: Vec<usize> = (0..=m).collect(); // column 0: delete all of pattern
    let mut best = m;
    let mut best_end = 0usize;
    for (j, &tc) in text.iter().enumerate() {
        let mut cur = vec![0usize; m + 1]; // first row stays 0 (match starts anywhere)
        for i in 1..=m {
            let cost = if pattern[i - 1] == tc { 0 } else { 1 };
            cur[i] = (prev[i - 1] + cost)
                .min(prev[i] + 1) // deletion in text
                .min(cur[i - 1] + 1); // insertion
        }
        if cur[m] < best {
            best = cur[m];
            best_end = j + 1;
        }
        prev = cur;
    }
    (1.0 - (best as f64 / m as f64), best_end)
}

#[cfg(test)]
#[path = "quote_verify_tests.rs"]
pub(crate) mod quote_verify_tests;
