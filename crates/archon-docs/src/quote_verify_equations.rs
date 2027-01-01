//! Quote verification steps over display equations.
//!
//! A display equation is a row of its own in the text layer: an `Equation` block whose text is
//! the LaTeX the equation pass read (the equation pass's route B), set between the prose rows
//! before and after it. A quote copied out of a PDF viewer, or drawn from pdftotext's page text
//! (the random-sentence gate B5), holds the prose with the equation left out: 'Thus, The
//! equivalence between …' around Chen 2022 p19's (43)–(45). Read as the text stands, that quote
//! is only fuzzy.
//!
//! When neither of `find_fragment_bboxes`' exact readings finds a quote, it is tried once more
//! against the same text with the bytes of the document's `Equation` rows left out: the same
//! two readings (`matched_chars`, then the one that keeps breaks) and the same position map back
//! to the original bytes. Only equation rows are left out; prose, tables, captions and
//! footnotes never are. A match found there is exact, and:
//! - its fragments are the prose pieces on either side of the equation(s), each with its own
//!   chunk-local byte span, page and sentence-tight box (one chunk may give two fragments, and a
//!   piece over a page break one per page), so every offset slices text that is in the quote and
//!   no box covers the equation;
//! - `source_span` is the prose pieces joined with '\n', as for a match across chunks;
//! - `steps_over` names each equation row the match stepped over.
//!
//! A quote that holds the equation's LaTeX is found by the first reading, with nothing skipped.
//! A quote that holds the equation's printed symbols, or whose words differ, is not found here
//! and gets the fuzzy verdict it gets without this step.
//!
//! Such a match counts as verified but is reported apart.
//! [`QuoteLocation::verdict`] calls it [`Verdict::Stepped`], never plain exact, and every report or
//! gate that prints or totals verdicts gives it its own kind and count, worded by
//! [`QuoteLocation::verdict_label`] ('exact, stepping over (43), (44), (45) on p19'), so such
//! quotes can be seen and an ellipsis required when someone wants.

use std::collections::HashMap;

use cozo::DbInstance;

use super::{
    MatchKind, Normalized, QuoteLocation, Reconstructed, find_subslice, normalize, normalize_chars,
    normalize_keeping_breaks, storage,
};
use crate::errors::DocsError;
use crate::models::{ChunkArtifact, ChunkBlock};
use crate::quote_verify_fragments::{build_location, trim};
use crate::retrieval_query::{is_ignorable, matched_chars};
use crate::store;

/// `doc_chunk_blocks.block_type` of a display-equation row (Marker's `Equation`).
const EQUATION: &str = "Equation";

/// A display-equation row an exact match stepped over.
#[derive(Clone, Debug, PartialEq)]
pub struct SteppedEquation {
    pub chunk_id: String,
    /// The row's `doc_chunk_blocks.block_idx` in its chunk.
    pub block_idx: u32,
    /// Chunk-local UTF-8 byte span of the row in `doc_chunks.content`.
    pub byte_start: usize,
    pub byte_end: usize,
    pub page: u32,
    /// The row's box `[x0,y0,x1,y1]`, PDF points, top-left origin.
    pub bbox: [f32; 4],
    /// The row's text as stored: the equation's LaTeX.
    pub latex: String,
    /// The equation numbers the LaTeX carries as `\tag{…}` ("43"; one per row of an aligned
    /// display that numbers its rows; empty for an unnumbered equation).
    pub tags: Vec<String>,
}

/// The kind a report gives a location. A match found only with display-equation rows left
/// out is verified, but it is its own kind: no report or gate counts it as plain exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Verbatim (normalized) as the text reads: `MatchKind::Exact`, nothing stepped over.
    Exact,
    /// Verbatim with the display-equation rows in `steps_over` left out:
    /// `MatchKind::Exact` with `steps_over` not empty.
    Stepped,
    /// Approximate: `MatchKind::Fuzzy`.
    Fuzzy,
}

impl Verdict {
    /// The value of `docs verify-quote --json`'s `verdict`.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Exact => "exact",
            Verdict::Stepped => "stepped",
            Verdict::Fuzzy => "fuzzy",
        }
    }
}

impl QuoteLocation {
    /// The location's verdict: [`Verdict::Stepped`] exactly when the match is exact and stepped
    /// over at least one equation row.
    pub fn verdict(&self) -> Verdict {
        match self.match_kind {
            MatchKind::Fuzzy => Verdict::Fuzzy,
            MatchKind::Exact if self.steps_over.is_empty() => Verdict::Exact,
            MatchKind::Exact => Verdict::Stepped,
        }
    }

    /// The verdict as a report writes it: `exact`, `fuzzy`, or for a stepped match
    /// `exact, stepping over ` and the rows as [`steps_named`] names them.
    pub fn verdict_label(&self) -> String {
        match steps_named(&self.steps_over) {
            Some(rows) if self.verdict() == Verdict::Stepped => {
                format!("exact, stepping over {rows}")
            }
            _ => self.verdict().as_str().to_string(),
        }
    }
}

/// The equation rows a match stepped over, page by page in reading order: a numbered row by its
/// `\tag`s, an unnumbered row by its box ('(43), (44), (45) on p19'; '(53), unnumbered equation
/// [73,178,300,197] on p20'). `None` when nothing was stepped over. `docs verify-quote`,
/// the clause gate and the checks of a corpus's sentences name the rows so.
pub fn steps_named(steps: &[SteppedEquation]) -> Option<String> {
    let mut pages: Vec<(u32, Vec<String>)> = Vec::new();
    for e in steps {
        let named: Vec<String> = if e.tags.is_empty() {
            let [x0, y0, x1, y1] = e.bbox;
            vec![format!(
                "unnumbered equation [{x0:.0},{y0:.0},{x1:.0},{y1:.0}]"
            )]
        } else {
            e.tags.iter().map(|t| format!("({t})")).collect()
        };
        match pages.last_mut() {
            Some((page, names)) if *page == e.page => names.extend(named),
            _ => pages.push((e.page, named)),
        }
    }
    if pages.is_empty() {
        return None;
    }
    let named: Vec<String> = pages
        .iter()
        .map(|(page, names)| format!("{} on p{page}", names.join(", ")))
        .collect();
    Some(named.join("; "))
}

/// An equation row placed in the reconstructed document: `start..end` of `doc.original`.
struct EquationRow {
    start: usize,
    end: usize,
    chunk: usize,
    block: ChunkBlock,
}

impl EquationRow {
    fn named(&self, chunks: &[ChunkArtifact]) -> SteppedEquation {
        let b = &self.block;
        let latex = chunks[self.chunk].content[b.char_start..b.char_end].to_string();
        SteppedEquation {
            chunk_id: b.chunk_id.clone(),
            block_idx: b.block_idx,
            byte_start: b.char_start,
            byte_end: b.char_end,
            page: b.page,
            bbox: [b.x0, b.y0, b.x1, b.y1],
            tags: tags(&latex),
            latex,
        }
    }
}

/// The quote found with the document's equation rows left out, as an exact location naming the
/// rows it steps over; `None` when the document has no equation row or the quote is not there.
pub(super) fn step_over_equations(
    db: &DbInstance,
    document_id: &str,
    source_path: &str,
    chunks: &[ChunkArtifact],
    doc: &Reconstructed,
    quote: &str,
) -> Result<Option<QuoteLocation>, DocsError> {
    let rows = equation_rows(db, document_id, chunks, doc)?;
    if rows.is_empty() {
        return Ok(None);
    }
    let Some((a, b)) = span_without_equations(&doc.original, &rows, quote) else {
        return Ok(None);
    };
    // The rows inside the match. A match that crosses none is one the exact readings would
    // have found as the text reads; it is never reported as a step.
    let stepped: Vec<&EquationRow> = rows.iter().filter(|r| a < r.end && r.start < b).collect();
    if stepped.is_empty() {
        return Ok(None);
    }
    let (hit, local) = prose_fragments(doc, chunks, (a, b), &stepped);
    let source_span = hit
        .iter()
        .zip(&local)
        .map(|(&i, &(s, e))| &chunks[i].content[s..e])
        .collect::<Vec<_>>()
        .join("\n");
    let mut loc = build_location(
        db,
        document_id,
        source_path,
        chunks,
        &hit,
        Some(&local),
        None,
        source_span,
        1.0,
        MatchKind::Exact,
    );
    loc.steps_over = stepped.iter().map(|r| r.named(chunks)).collect();
    Ok(Some(loc))
}

/// The document's `Equation` rows in reading order, placed in `doc.original`. A row whose span
/// does not slice its chunk on char boundaries cannot be left out cleanly: it is reported and
/// kept as text (ingest refuses such rows, so this is a store defect).
fn equation_rows(
    db: &DbInstance,
    document_id: &str,
    chunks: &[ChunkArtifact],
    doc: &Reconstructed,
) -> Result<Vec<EquationRow>, DocsError> {
    let index: HashMap<&str, usize> = chunks
        .iter()
        .enumerate()
        .map(|(i, c)| (c.chunk_id.as_str(), i))
        .collect();
    let mut rows = Vec::new();
    for (chunk_id, blocks) in store::list_chunk_blocks_for_doc(db, document_id).map_err(storage)? {
        let Some(&i) = index.get(chunk_id.as_str()) else {
            continue;
        };
        let (offset, _, _) = doc.chunk_ranges[i];
        for block in blocks.into_iter().filter(|b| b.block_type == EQUATION) {
            let text = chunks[i].content.get(block.char_start..block.char_end);
            if text.is_none_or(str::is_empty) {
                tracing::warn!(
                    chunk_id = %chunk_id,
                    block_idx = block.block_idx,
                    span = ?(block.char_start, block.char_end),
                    "quote_verify: equation row does not slice its chunk; not stepped over"
                );
                continue;
            }
            rows.push(EquationRow {
                start: offset + block.char_start,
                end: offset + block.char_end,
                chunk: i,
                block,
            });
        }
    }
    rows.sort_by_key(|r| r.start);
    Ok(rows)
}

/// The first match of the quote in `original` read without the equation rows' bytes, as the
/// original byte span from its first to past its last matched character; the reading that keeps
/// breaks is tried second, as on the exact path.
fn span_without_equations(
    original: &str,
    rows: &[EquationRow],
    quote: &str,
) -> Option<(usize, usize)> {
    // `rows` is sorted and disjoint: the first row ending after `byte` is the only candidate.
    let outside = |&(byte, _): &(usize, char)| {
        let i = rows.partition_point(|r| r.end <= byte);
        !(i < rows.len() && rows[i].start <= byte)
    };
    let read = normalize_chars(original, matched_chars(original).filter(outside));
    first_span(original, &read, &normalize(quote).chars).or_else(|| {
        let kept = original
            .char_indices()
            .filter(|&(_, c)| !is_ignorable(c))
            .filter(outside);
        let read = normalize_chars(original, kept);
        first_span(original, &read, &normalize_keeping_breaks(quote).chars)
    })
}

/// `q`'s first occurrence in `read`, ending just past its last matched character (never on
/// the skipped text after it).
fn first_span(original: &str, read: &Normalized, q: &[char]) -> Option<(usize, usize)> {
    let start = find_subslice(&read.chars, q)?;
    let last = read.orig_byte[start + q.len() - 1];
    let end = last + original[last..].chars().next().map_or(0, char::len_utf8);
    Some((read.orig_byte[start], end))
}

/// The match `a..b` with the stepped rows cut out, as `(chunk index, chunk-local span)` pieces
/// in reading order: split at chunk boundaries too, trimmed of whitespace and ignorable
/// characters at both ends, empty pieces (between two stacked equations) dropped.
fn prose_fragments(
    doc: &Reconstructed,
    chunks: &[ChunkArtifact],
    (a, b): (usize, usize),
    stepped: &[&EquationRow],
) -> (Vec<usize>, Vec<(usize, usize)>) {
    let mut cuts = Vec::with_capacity(stepped.len() + 1);
    let mut from = a;
    for r in stepped {
        cuts.push((from, r.start));
        from = r.end;
    }
    cuts.push((from, b));
    let (mut hit, mut local) = (Vec::new(), Vec::new());
    for (ps, pe) in cuts {
        for i in doc.chunks_in_range(ps, pe) {
            let (s, e, _) = doc.chunk_ranges[i];
            let (ls, le) = trim(&chunks[i].content, ps.max(s) - s, pe.min(e) - s);
            if ls < le {
                hit.push(i);
                local.push((ls, le));
            }
        }
    }
    (hit, local)
}

/// The arguments of the LaTeX's `\tag{…}` and `\tag*{…}`, in order, braces balanced.
fn tags(latex: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = latex;
    while let Some(i) = rest.find("\\tag") {
        rest = &rest[i + "\\tag".len()..];
        let Some(arg) = rest.strip_prefix('*').unwrap_or(rest).strip_prefix('{') else {
            continue;
        };
        let mut depth = 1usize;
        let Some(end) = arg.char_indices().find_map(|(j, c)| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(j)
        }) else {
            break;
        };
        let t = arg[..end].trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
        rest = &arg[end + 1..];
    }
    out
}

#[cfg(test)]
#[path = "quote_verify_equations_tests.rs"]
mod tests;
