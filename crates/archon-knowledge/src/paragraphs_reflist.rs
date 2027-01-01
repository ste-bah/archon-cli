//! a reference list read under no reference heading takes the `reference` role. Some papers print none
//! (PNAS's list after Materials and Methods, Jaeggi 2008, Szpunar 2013; Park 2022 and Bánki 2022 after their
//! acknowledgments), and in others reading order puts other sections between the heading and the list (Bastani
//! 2025: Karger's back-matter column read between 'References' and the entries on the next page).
//!
//! the list's pieces the run rule left as body (`list_continuations`): a column of entries the extraction set
//! as one block (Benedek 2017 p9, 293 words, nine entries), a block holding an entry's tail and the next entries
//! (Karger), a short run of entries at a column's foot (PNAS's entries 1–3 before Materials and Methods go on).

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::paragraphs_reftail::{entry_like, opens_like_entry, reads_as_prose, strong_entry};
use crate::paragraphs_sections::{BlockView, Classified};

/// A run is a list when it holds this many rows that are certainly entries.
pub const RUN_MIN_ENTRIES: usize = 5;
/// A row between two entries of a run that is no entry (an entry's tail set apart) has at most this many words.
pub const GAP_MAX_WORDS: u32 = 40;

/// A label or a table's cell in or after a list is a row of at most this many words.
pub const LABEL_MAX_WORDS: u32 = 8;

/// Rows a run passes over: page furniture, notes, stray pieces, a figure's or a table's own text.
fn passes_over(role: &str) -> bool {
    matches!(
        role,
        "margin" | "folio" | "footnote" | "fragment" | "figure-text" | "table-text"
    )
}

/// A row that may open or carry on a run: body or list text that is certainly an entry (it opens like one and has
/// a year) and does not read as prose.
fn entry_row(b: &BlockView<'_>, c: &Classified) -> bool {
    let t = b.text.trim();
    matches!(c.role, "body" | "list") && strong_entry(t) && !reads_as_prose(t, b.word_count)
}

/// Last of the reference passes: a run of RUN_MIN_ENTRIES rows or more that are certainly entries, ending in the
/// paper's second half, with at most one short row that is no entry between two of them (a tail; furniture and notes
/// are passed over), takes `reference`, up to a heading or a reference row. Returns how many rows changed.
pub fn untitled_reference_runs(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let n = out.len();
    let mut changed = 0;
    let mut i = 0;
    while i < n {
        if !entry_row(&blocks[i], &out[i]) {
            i += 1;
            continue;
        }
        let (mut entries, mut members, mut gap) = (1usize, vec![i], None::<usize>);
        let mut j = i + 1;
        while j < n {
            let role = out[j].role;
            if matches!(
                role,
                "heading" | "reference" | "reference-cont" | "reference-label"
            ) {
                break;
            }
            if passes_over(role) {
                j += 1;
                continue;
            }
            if entry_row(&blocks[j], &out[j]) {
                members.extend(gap.take());
                members.push(j);
                entries += 1;
            } else if gap.is_none()
                && blocks[j].word_count <= GAP_MAX_WORDS
                && !reads_as_prose(blocks[j].text.trim(), blocks[j].word_count)
            {
                gap = Some(j);
            } else {
                break;
            }
            j += 1;
        }
        if entries >= RUN_MIN_ENTRIES && members.last().is_some_and(|&k| k >= n / 2) {
            for &k in &members {
                out[k].role = "reference";
                changed += 1;
            }
        }
        i = j.max(i + 1);
    }
    changed
}

/// After the reference passes (captions, legends and running heads have taken their rows): a reference row of at most
/// LABEL_MAX_WORDS words with no digit, no year, no link and no entry's opening, that does not end like a piece of an
/// entry (a stop, a comma, a closing quote), is a label or a table's cell in or after the list, not an entry: a
/// fragment (Smith 2010 p24's test names after the list its 'Reference List' heading now opens; Van Dam 2017's
/// checklist; 'Recommended Reading'). Returns how many rows changed.
pub fn reference_labels(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let mut changed = 0;
    for (b, c) in blocks.iter().zip(out.iter_mut()) {
        let t = b.text.trim();
        let lower = t.to_lowercase();
        if matches!(c.role, "reference" | "reference-cont")
            && b.word_count <= LABEL_MAX_WORDS
            && !t.chars().any(|ch| ch.is_ascii_digit())
            && !entry_like(t)
            && !lower.contains("http")
            && !lower.contains("www.")
            && !lower.contains("doi")
            && !t.ends_with(['.', ',', ';', ':', '”', '"', '’', '\''])
        {
            c.role = "fragment";
            changed += 1;
        }
    }
    changed
}

/// An author-year entry inside a row: an author with initials, then the year in brackets ('Smallwood, J. (2013)',
/// 'Markson, L., and Paterson, K. B. (2009)'). Matches do not overlap, so the authors of one entry count once.
static AUTHOR_YEAR_ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\p{Lu}[\p{L}'’\-]+,\s+(\p{Lu}\.\s?-?){1,3}[^()]{0,300}?\((19|20)\d\d[a-z]?\)")
        .expect("author-year entry pattern")
});

/// A numbered entry inside a row: its number, its first author's name (one to three words) with initials, then a
/// year ('18 Agurto C, Ahmad O, … IEEE; 2019', '5 Barahim Bastani P, …', '[12] Smith J, …').
static NUMBERED_ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|\s)(\[\d{1,3}\]|\d{1,3}\.?)\s+\p{Lu}[\p{L}'’\-]+(\s+\p{Lu}[\p{L}'’\-]+){0,2},?\s+(\p{Lu}{1,3}\b|\p{Lu}\.)[^\[]{0,300}?\b(19|20)\d\d\b")
        .expect("numbered entry pattern")
});

static ENTRY_NUMBER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\[?(\d{1,3})[\].]?\s+\S").expect("entry number pattern"));

/// How many entries `t` holds, by either style.
pub fn entries_in(t: &str) -> usize {
    AUTHOR_YEAR_ENTRY_RE
        .find_iter(t)
        .count()
        .max(NUMBERED_ENTRY_RE.find_iter(t).count())
}

/// The number an entry opens with ('12. Smith', '[12] Smith', '12 Smith').
fn entry_number(t: &str) -> Option<u32> {
    ENTRY_NUMBER_RE.captures(t).and_then(|c| c[1].parse().ok())
}

/// The numbers of the first and the last entry a row holds: a column of entries 1–24 set as one block (Foroughi 2016
/// p5) is (1, 24); a row of one entry is (n, n).
fn entry_numbers(t: &str) -> Option<(u32, u32)> {
    let first = entry_number(t)?;
    let last = NUMBERED_ENTRY_RE
        .captures_iter(t)
        .filter_map(|c| {
            c[2].trim_matches(|ch: char| !ch.is_ascii_digit())
                .parse()
                .ok()
        })
        .last()
        .filter(|&n| n > first)
        .unwrap_or(first);
    Some((first, last))
}

fn is_reference(role: &str) -> bool {
    matches!(role, "reference" | "reference-cont")
}

/// A body or list row that belongs in a list by itself: an entry that does not read as prose, a row holding two
/// entries or more (a column set as one block reads as prose by its many stops), or one entry and no prose.
fn list_member(b: &BlockView<'_>, c: &Classified) -> bool {
    if !matches!(c.role, "body" | "list") {
        return false;
    }
    let t = b.text.trim();
    let prose = reads_as_prose(t, b.word_count);
    let n = entries_in(t);
    (strong_entry(t) && !prose) || n >= 2 || (n >= 1 && !prose)
}

/// A short body or list row that is no prose: between two members it is an entry's piece set apart.
fn list_gap(b: &BlockView<'_>, c: &Classified) -> bool {
    matches!(c.role, "body" | "list")
        && b.word_count <= GAP_MAX_WORDS
        && !reads_as_prose(b.text.trim(), b.word_count)
}

/// The row before `i` that is not furniture.
fn previous_content(out: &[Classified], i: usize) -> Option<usize> {
    (0..i).rev().find(|&k| !passes_over(out[k].role))
}

/// After the run rule: a run of list members in the paper's second half — at most one gap between two members,
/// furniture passed over — takes `reference` when it touches the list (a reference row right before or after it; a
/// row opening like an entry before it, after the list's last row, goes with it) or when its entries are numbered in
/// order and the list's numbering goes on from them (PNAS: 1–3, then '4.' in the list; a block holding 1–24, then
/// '25.') or up to them. Returns how many rows changed.
pub fn list_continuations(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let n = out.len();
    let numbers: BTreeSet<u32> = (0..n)
        .filter(|&k| is_reference(out[k].role))
        .filter_map(|k| entry_number(blocks[k].text))
        .collect();
    let mut changed = 0;
    let mut i = 0;
    while i < n {
        if !list_member(&blocks[i], &out[i]) {
            i += 1;
            continue;
        }
        let (mut members, mut entries, mut gap) = (vec![i], vec![i], None::<usize>);
        let mut touches = false;
        let mut j = i + 1;
        while j < n {
            let role = out[j].role;
            if matches!(role, "heading" | "reference-label") {
                break;
            }
            if is_reference(role) {
                touches = true;
                break;
            }
            if passes_over(role) {
                j += 1;
                continue;
            }
            if list_member(&blocks[j], &out[j]) {
                members.extend(gap.take());
                members.push(j);
                entries.push(j);
            } else if gap.is_none() && list_gap(&blocks[j], &out[j]) {
                gap = Some(j);
            } else {
                break;
            }
            j += 1;
        }
        if touches {
            members.extend(gap.take()); // an entry's piece between the run and the list
        }
        if let Some(p) = previous_content(out, i) {
            if is_reference(out[p].role) {
                touches = true;
            } else if list_gap(&blocks[p], &out[p])
                && opens_like_entry(blocks[p].text.trim())
                && previous_content(out, p).is_some_and(|q| is_reference(out[q].role))
            {
                members.insert(0, p); // '17 Caligari M, … Eye tracking com-' after the list's last row
                touches = true;
            }
        }
        let late = members.last().is_some_and(|&k| k >= n / 2);
        let numbered = || {
            let nums: Option<Vec<(u32, u32)>> = entries
                .iter()
                .map(|&k| entry_numbers(blocks[k].text))
                .collect();
            nums.is_some_and(|v| {
                v.windows(2).all(|w| w[1].0 == w[0].1 + 1)
                    && (numbers.contains(&(v[v.len() - 1].1 + 1))
                        || v[0].0.checked_sub(1).is_some_and(|p| numbers.contains(&p)))
            })
        };
        if late && (touches || numbered()) {
            for &k in &members {
                if out[k].role != "reference" {
                    out[k].role = "reference";
                    changed += 1;
                }
            }
        }
        i = j.max(i + 1);
    }
    changed
}

#[cfg(test)]
#[path = "paragraphs_reflist_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "paragraphs_reflist_pieces_tests.rs"]
mod pieces_tests;
