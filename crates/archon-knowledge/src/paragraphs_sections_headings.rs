//! Which blocks are headings, and at what level (moved out of
//! `paragraphs_sections`): the native sidecar's `Heading<n>` / `RunIn<n>:<chars>` blocks, the
//! size rule, and `heading_levels`, which keeps a candidate only when it opened a section.

use crate::paragraphs_sections::{BlockView, is_folio, is_margin, is_reference_label};
use crate::paragraphs_sections_titles::{
    is_abstract_heading, is_all_caps, is_canonical_section_title, is_reference_heading,
    is_spaced_small_caps, looks_like_title, normalize_heading, numbered_depth, text_heading_level,
};

/// An unnumbered heading candidate set smaller than the body text is not a heading:
/// demographic-table row labels ("Hispanic/Latinx", "Race *") are bold 8–9 pt in 10–12 pt
/// papers and otherwise pass every textual test. Unknown sizes (0.0) never demote.
pub const MIN_HEADING_REL_SIZE: f32 = 0.97;

pub fn too_small_for_heading(rel_size: f32) -> bool {
    rel_size > 0.0 && rel_size < MIN_HEADING_REL_SIZE
}

/// The level of a native-sidecar heading block (`Heading2` → 2).
pub fn sidecar_heading_level(block_type: &str) -> Option<u8> {
    block_type
        .strip_prefix("Heading")?
        .parse::<u8>()
        .ok()
        .filter(|l| (1..=6).contains(l))
}

/// A paragraph that opens with a run-in heading (`RunIn2:13`: level 2, the text's first 13
/// characters, stop included).
pub fn run_in_heading(block_type: &str) -> Option<(u8, usize)> {
    let (l, n) = block_type.strip_prefix("RunIn")?.split_once(':')?;
    let level = l.parse::<u8>().ok().filter(|l| (1..=6).contains(l))?;
    Some((level, n.parse::<usize>().ok().filter(|n| *n > 0)?))
}

/// Running text: a `Text` block or a paragraph that opens with a run-in heading.
pub fn is_text_type(block_type: &str) -> bool {
    block_type == "Text" || run_in_heading(block_type).is_some()
}

/// The title of a run-in heading: the paragraph's first `chars` characters without the stop
/// that closes them ('Participants.' → 'Participants', 'Inhibitory control—' → 'Inhibitory control').
pub fn run_in_title(text: &str, chars: usize) -> String {
    let head: String = text.trim_start().chars().take(chars).collect();
    normalize_heading(head.trim_end_matches(|c: char| c.is_whitespace() || ".:—–".contains(c)))
}

/// Fewest words the block after an unnumbered heading must carry to count as the body of
/// the section it opened. Table cells, axis labels and panel letters fall well short.
pub const MIN_BODY_WORDS_AFTER_HEADING: u32 = 12;

/// An unnumbered heading text that recurs on this many pages of one document is a
/// running head or a stamp ("Author Manuscript", "(Continued)"), not a section title.
pub const RUNNING_HEAD_PAGES: usize = 3;

/// How many further heading candidates or short fragments the section-opening walk may
/// pass through before it must reach body text.
pub const HEADING_CHAIN: usize = 2;

/// The most `Heading<n>` blocks beside which the rules of the text still look for others: the sidecar leaves the
/// candidates (`SectionHeader`) in a document only when it marked a single heading by its style, and a pass after
/// that can mark the heading of the reference list.
const LONE_HEADINGS: usize = 2;

/// Heading level per block, decided before any path is built: the sidecar's headings if it marked any, else those
/// that the text shows (`text_heading_levels`), and both when a single heading was found by its style.
pub fn heading_levels(blocks: &[BlockView<'_>]) -> Vec<Option<u8>> {
    let marked: Vec<Option<u8>> = blocks
        .iter()
        .map(|b| sidecar_heading_level(b.block_type))
        .collect();
    let found = marked.iter().flatten().count();
    let run_ins = blocks
        .iter()
        .any(|b| run_in_heading(b.block_type).is_some());
    if found == 0 && !run_ins {
        return text_heading_levels(blocks);
    }
    let candidates = blocks.iter().any(|b| b.block_type == "SectionHeader");
    if run_ins || found > LONE_HEADINGS || !candidates {
        // the native sidecar found this document's headings (the PDF's outline, the numbering, the paper's heading
        // styles) and set their levels: no other block is promoted by the rules of the text.
        return marked;
    }
    marked
        .into_iter()
        .zip(text_heading_levels(blocks))
        .map(|(sidecar, text)| sidecar.or(text))
        .collect()
}

/// The headings that the text of the blocks shows. Numbered headings and the
/// canonical `Abstract` / `References` titles are trusted. Any other candidate is kept
/// only when it opened a section: the next substantive block (skipping folios, margin
/// stamps and reference labels) is a paragraph or list item of at least
/// `MIN_BODY_WORDS_AFTER_HEADING` words that is not itself a heading. A candidate followed
/// by another heading, a caption, a cell or nothing was a label (axis, table column,
/// figure panel) that only looked like a title; one whose text recurs on
/// `RUNNING_HEAD_PAGES` or more pages is a running head. Demoted candidates (None)
/// neither carry the `heading` role nor enter the section stack.
fn text_heading_levels(blocks: &[BlockView<'_>]) -> Vec<Option<u8>> {
    let raw: Vec<Option<u8>> = blocks
        .iter()
        .map(|b| {
            let t = b.text.trim();
            if b.block_type == "SectionHeader" {
                if !looks_like_title(t, b.word_count) {
                    return None;
                }
                Some(
                    numbered_depth(t).unwrap_or(if is_all_caps(t) || is_spaced_small_caps(t) {
                        1
                    } else {
                        2
                    }),
                )
            } else if b.block_type == "Text" {
                text_heading_level(t, b.word_count)
            } else {
                sidecar_heading_level(b.block_type)
            }
        })
        .collect();
    let n = raw.len();
    // Dotted numbers ("2.4 Datasets") are trusted; a single integer ("4 Errors (cm)",
    // "5 Yes") is how table rows begin too, so those candidates must open a section like
    // any unnumbered one.
    let trusted = |t: &str| {
        numbered_depth(t).is_some_and(|d| d >= 2)
            || is_reference_heading(t)
            || is_abstract_heading(t)
    };
    // an untrusted candidate set smaller than the body text is demoted here, before
    // the section-opening walk (which table rows followed by long notes would pass).
    let raw: Vec<Option<u8>> = raw
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let t = blocks[i].text.trim();
            if r.is_some() && !trusted(t) && too_small_for_heading(blocks[i].rel_size) {
                None
            } else {
                r
            }
        })
        .collect();
    // Pages on which each untrusted candidate text occurs.
    let mut pages_by_text: std::collections::HashMap<String, std::collections::BTreeSet<u32>> =
        std::collections::HashMap::new();
    for (i, b) in blocks.iter().enumerate() {
        let t = b.text.trim();
        if raw[i].is_some() && !trusted(t) {
            pages_by_text
                .entry(normalize_heading(t).to_lowercase())
                .or_default()
                .insert(b.page);
        }
    }
    let skippable = |b: &BlockView<'_>| {
        let t = b.text.trim();
        t.is_empty() || is_folio(t) || is_reference_label(t) || is_margin(b.bbox, b.word_count)
    };
    let title_block = title_block_lines(blocks, &raw, skippable);
    let body_like = |j: usize| {
        raw[j].is_none()
            && (is_text_type(blocks[j].block_type) || blocks[j].block_type == "ListItem")
            && blocks[j].word_count >= MIN_BODY_WORDS_AFTER_HEADING
    };
    // Did the candidate at `i` open a section? Walk forward over folios, margins and
    // labels; the walk may pass through at most `HEADING_CHAIN` further blocks that are
    // themselves heading candidates (a heading followed by its sub-heading) or short
    // fragments (a drop-cap or a split first line), and must end on body text. A table's
    // column labels end on cells or on another label chain, never on a paragraph.
    let opened_section = |i: usize| -> bool {
        let mut j = i + 1;
        let mut passed = 0usize;
        while j < n {
            if skippable(&blocks[j]) || title_block.contains(&j) {
                j += 1;
                continue;
            }
            if body_like(j) {
                return true;
            }
            let passable =
                raw[j].is_some() || (blocks[j].block_type == "Text" && blocks[j].word_count < 4);
            if !passable || passed == HEADING_CHAIN {
                return false;
            }
            passed += 1;
            j += 1;
        }
        false
    };
    (0..n)
        .map(|i| {
            let level = raw[i]?;
            if title_block.contains(&i) {
                return None;
            }
            let t = blocks[i].text.trim();
            if trusted(t) {
                return Some(level);
            }
            let recurring = pages_by_text
                .get(&normalize_heading(t).to_lowercase())
                .is_some_and(|p| p.len() >= RUNNING_HEAD_PAGES);
            if recurring {
                return None;
            }
            if opened_section(i) { Some(level) } else { None }
        })
        .collect()
}

/// A date as a title page prints it: "September 19, 2006", "14 February 2003", "1er octobre 2022", "März 2019".
static DATE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    // concat!: a backslash at the end of a line does not join lines in a raw string
    let month = concat!(
        r"(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|",
        r"oct(?:ober)?|nov(?:ember)?|dec(?:ember)?|januar|februar|märz|mai|juni|juli|oktober|dezember|",
        r"janvier|février|fevrier|mars|avril|juin|juillet|août|aout|septembre|octobre|novembre|décembre)\.?"
    );
    let day = r"\d{1,2}(?:st|nd|rd|th|er)?\.?";
    regex::Regex::new(&format!(
        r"(?i)^(?:{day}\s+(?:of\s+)?{month}|{month}\s+{day},?|{month})\s+\d{{4}}$"
    ))
    .expect("date pattern")
});

/// The lines of a title page that are heading candidates and open no section: its date and the line
/// between the title and the date (the authors: "nsetzer", "M. Marvan"). Only above the first numbered
/// or named section, and only when the document has no other date among its candidates: the dates of a
/// list of changes are its sections, and only under a title that is a heading candidate. The title itself
/// stays: it is the first line on its page, or the line right above the date.
fn title_block_lines(
    blocks: &[BlockView<'_>],
    raw: &[Option<u8>],
    skippable: impl Fn(&BlockView<'_>) -> bool,
) -> std::collections::BTreeSet<usize> {
    let mut out = std::collections::BTreeSet::new();
    let is_date = |i: usize| DATE_RE.is_match(blocks[i].text.trim());
    let first_section = (0..blocks.len())
        .find(|&i| {
            let t = blocks[i].text.trim();
            raw[i].is_some()
                && !is_date(i)
                && (numbered_depth(t).is_some() || is_canonical_section_title(t))
        })
        .unwrap_or(blocks.len());
    if (0..blocks.len())
        .filter(|&i| raw[i].is_some() && is_date(i))
        .count()
        > 1
    {
        return out;
    }
    let Some(date) = (0..first_section).find(|&i| is_date(i)) else {
        return out;
    };
    out.insert(date);
    // the line before `from` on its page
    let line_before = |from: usize| {
        (0..from)
            .rev()
            .take_while(|&j| blocks[j].page == blocks[from].page)
            .find(|&j| !skippable(&blocks[j]))
    };
    if let Some(above) = line_before(date)
        && line_before(above).is_some()
    {
        out.insert(above);
    }
    out.retain(|&i| raw[i].is_some());
    // the title above them is a heading: else the text under the date would be read as front matter
    let titled = out
        .first()
        .is_some_and(|&top| line_before(top).is_some_and(|j| raw[j].is_some()));
    if !titled {
        out.clear();
    }
    out
}

#[cfg(test)]
#[path = "paragraphs_sections_headings_tests.rs"]
mod tests;
