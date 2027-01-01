//! Captions (moved out of `paragraphs_sections`): paragraphs that begin
//! like a caption, a label-only caption and the description that continues it, and a caption set across the
//! two text columns above a full-width table.

use crate::paragraphs_sections::{BlockView, Classified};
use crate::paragraphs_sections_titles::is_reference_heading;

/// How far below a label-only caption (points) the description may start and still be its
/// continuation (Al Zaidawi Table 8 — label y 171–177, description from y 180).
pub const CAPTION_CONTINUATION_GAP: f32 = 14.0;

/// A label's 'Supplementary' prefix set aside ('SUPPLEMENTARY FIGURE 1', 'Supplemental Table 2', 'Suppl. Fig. 3'),
/// the label after it decides.
fn without_supplementary(t: &str) -> &str {
    let lower = t.to_ascii_lowercase();
    ["supplementary ", "supplemental ", "suppl. ", "suppl "]
        .iter()
        .find(|p| lower.starts_with(*p))
        .map(|p| t[p.len()..].trim_start())
        .unwrap_or(t)
}

/// A caption block that is only its label: "Table 8", "TABLE IV", "Fig. 3", "Figure S2." —
/// the description printed on the next line arrives as a separate block. The label may be closed by a
/// bar, as Frontiers and Wiley set it ('FIGURE 2 |').
pub fn is_bare_caption_label(t: &str) -> bool {
    let t = without_supplementary(t.trim()).trim_end_matches(['.', ':', '|', ' ', '\u{a0}']);
    let lower = t.to_ascii_lowercase();
    let Some(key) = ["figure", "fig.", "fig", "table", "tab."]
        .iter()
        .find(|k| lower.starts_with(*k))
    else {
        return false;
    };
    let rest = lower[key.len()..].trim_matches([' ', '\u{a0}']);
    !rest.is_empty()
        && rest.len() <= 6
        && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
        && rest
            .chars()
            .any(|c| c.is_ascii_digit() || "ivxl".contains(c))
}

/// `b` continues the caption line `a`: on the same page, either directly below it in
/// the same column (gap from −4 pt, lines that touch, to CAPTION_CONTINUATION_GAP or 2.5 line
/// heights of the LABEL line `line_h` for double-spaced manuscripts — never the height of a
/// multi-line description, which would reach a heading far below) or on the same line just to its right (APA:
/// "Table 1." then the description, at most 24 pt after the label), or opening on the label's own line and running on
/// under it (van Boxtel 2024 p7, 'FIGURE 2' then 'Schematic overview of task sequence. Trials began …', its
/// box from the label's top and left edge: the description's first line goes on beside the label; a paragraph whose line
/// holds the words 'Table 4' further in is no description of them, Schwaighofer 2015 p19).
pub(crate) fn continues_caption(a: &BlockView<'_>, b: &BlockView<'_>, line_h: f32) -> bool {
    if b.page != a.page {
        return false;
    }
    let line_h = line_h.max(1.0);
    let gap = b.bbox[1] - a.bbox[3];
    let overlap = a.bbox[2].min(b.bbox[2]) - a.bbox[0].max(b.bbox[0]) > 0.0;
    let below = overlap && (-4.0..=CAPTION_CONTINUATION_GAP.max(2.5 * line_h)).contains(&gap);
    let on_its_line = overlap
        && (b.bbox[1] - a.bbox[1]).abs() <= 2.0
        && (b.bbox[0] - a.bbox[0]).abs() <= 2.0
        && b.bbox[2] > a.bbox[2] + 2.0
        && b.bbox[3] > a.bbox[3] + 2.0;
    let beside = b.bbox[0] >= a.bbox[2] - 2.0
        && b.bbox[0] - a.bbox[2] <= 24.0
        && b.bbox[1] < a.bbox[3]
        && a.bbox[1] < b.bbox[3];
    below || beside || on_its_line
}

/// Give a label-only caption its description: the block directly below it in the
/// same column (gap ≤ CAPTION_CONTINUATION_GAP), and one more block while the first has not
/// ended its sentence, take the role `caption`. Each block keeps its own paragraph row; the
/// element layer joins the group. Only body-like roles are taken over.
pub fn extend_label_captions(blocks: &[BlockView<'_>], out: &mut [Classified]) {
    for i in 0..blocks.len() {
        if out[i].role != "caption" || !is_bare_caption_label(blocks[i].text) {
            continue;
        }
        let label_h = blocks[i].bbox[3] - blocks[i].bbox[1];
        // reference/abstract: a table in an appendix after the reference list, or on page 1; never the reference
        // list's own heading (a supplementary label just above it); a table's title the sidecar took for the
        // table's text (`table-text`) as a figure's (`figure-text`)
        let takes = |j: usize, out: &[Classified]| {
            matches!(
                out[j].role,
                "body"
                    | "fragment"
                    | "heading"
                    | "front-matter"
                    | "reference"
                    | "reference-cont"
                    | "abstract"
                    | "figure-text"
                    | "table-text"
            ) && !(out[j].role == "heading" && is_reference_heading(blocks[j].text))
        };
        let mut prev = i;
        for step in 0..2 {
            let mut j = prev + 1;
            if j >= blocks.len()
                || !continues_caption(&blocks[prev], &blocks[j], label_h)
                || !takes(j, out)
            {
                // the label's description need not come next in the reading order (Benedetto 2015 p4, a
                // table's title under its 'Table 1' read after the column's text; Redick 2012 p6, 'Four possible
                // outcomes …' beside 'Figure 4.' read before it): the block that continues the label where it
                // stands, the nearest one, is its description. Only the label's own: a second block follows in order.
                // A label whose description is a caption already (Dewi 2022 p8: the caption's text read again) is
                // left; a heading is never taken this way.
                let continued = |k: usize| {
                    k != i
                        && blocks[k].page == blocks[i].page
                        && continues_caption(&blocks[i], &blocks[k], label_h)
                };
                let found = (step == 0
                    && !(0..blocks.len()).any(|k| continued(k) && out[k].role == "caption"))
                .then(|| {
                    (0..blocks.len())
                        .filter(|&k| continued(k) && takes(k, out) && out[k].role != "heading")
                        .min_by(|&a, &b| {
                            let d = |k: usize| (blocks[k].bbox[1] - blocks[i].bbox[3]).abs();
                            d(a).total_cmp(&d(b))
                        })
                })
                .flatten();
                match found {
                    Some(k) => j = k,
                    None => break,
                }
            }
            out[j].role = "caption";
            out[j].level = 0;
            prev = j;
            if blocks[j].text.trim_end().ends_with(['.', ':']) {
                break; // the description ended its sentence
            }
        }
    }
}

/// A caption set smaller than this share of the body size may have its second half in the other column without a
/// table under it.
pub const CAPTION_REL_SIZE: f32 = 0.92;

/// The second half of a caption and the caption set in sizes this close (shares of the body size).
pub const CAPTION_SIZE_TOLERANCE: f32 = 0.04;

/// A caption set across the two text columns: the left half ends mid-sentence, and the block in the
/// other column with the same top edge is its second half, taking the role `caption`, when it lies above a full-width
/// table under the caption (Kaduk 2023 Tables 2 and 4), or, with no table there, when it goes on with the sentence (a
/// lower-case first letter) in the caption's own size, smaller than the body's (a figure's caption under the figure:
/// Dougherty 2015 p4, '… The study label includes days of training for studies' | 'that included between-groups
/// manipulations of length of training …'). A label alone ('Table 4') ends nothing: the other column's text beside it
/// is the page's.
pub fn extend_captions_across_columns(
    blocks: &[BlockView<'_>],
    tables: &[(u32, [f32; 4])],
    out: &mut [Classified],
) {
    for i in 0..blocks.len() {
        let c = &blocks[i];
        if out[i].role != "caption" || c.text.trim_end().ends_with(['.', ':']) {
            continue;
        }
        let Some(t) = tables
            .iter()
            .filter(|(p, _)| *p == c.page)
            .map(|(_, t)| t)
            .find(|t| {
                (-2.0..=40.0).contains(&(t[1] - c.bbox[3]))
                    && t[0] <= c.bbox[0] + 5.0
                    && t[2] >= c.bbox[2] + 100.0
            })
        else {
            if is_bare_caption_label(c.text) || c.rel_size <= 0.0 || c.rel_size > CAPTION_REL_SIZE {
                continue;
            }
            for j in 0..blocks.len() {
                let b = &blocks[j];
                if j != i
                    && b.page == c.page
                    && matches!(out[j].role, "body" | "fragment")
                    && (b.bbox[1] - c.bbox[1]).abs() <= 4.0
                    && b.bbox[0] >= c.bbox[2] - 2.0
                    && b.text.trim_start().starts_with(char::is_lowercase)
                    && b.rel_size > 0.0
                    && (b.rel_size - c.rel_size).abs() <= CAPTION_SIZE_TOLERANCE
                {
                    out[j].role = "caption";
                    out[j].level = 0;
                }
            }
            continue;
        };
        for j in 0..blocks.len() {
            let b = &blocks[j];
            if j == i || b.page != c.page || !matches!(out[j].role, "body" | "fragment") {
                continue;
            }
            if (b.bbox[1] - c.bbox[1]).abs() <= 4.0
                && b.bbox[0] >= c.bbox[2] - 2.0
                && b.bbox[3] <= t[1] + 2.0
            {
                out[j].role = "caption";
                out[j].level = 0;
            }
        }
    }
}

/// The labels a caption opens with. An algorithm's or a listing's title is its caption ('Algorithm 2: Face-detect
/// miss', Medeiros 2021 p7); those two are never bare labels (`is_bare_caption_label`), so an algorithm's
/// first line under its title is not taken as its description.
const CAPTION_LABELS: [&str; 7] = [
    "figure",
    "fig.",
    "fig",
    "table",
    "tab.",
    "algorithm",
    "listing",
];

/// A paragraph that begins like a figure or table caption ("Fig. 3.", "Figure 2:",
/// "TABLE 1", "Table S2") and carries at least a few words. The extractor marks only some
/// captions as `Caption` blocks; the rest arrive as `Text` and would otherwise be body.
pub fn is_caption_text(t: &str, word_count: u32) -> bool {
    if word_count < 2 {
        return false;
    }
    let t = without_supplementary(t.trim_start());
    // Match the label case-insensitively, then keep working on the ORIGINAL text (the
    // case of the word after the number decides between a caption and a reference).
    // `to_ascii_lowercase` keeps byte offsets, so the label length carries over.
    let lower = t.to_ascii_lowercase();
    let Some(label_len) = CAPTION_LABELS
        .iter()
        .find(|k| lower.starts_with(*k))
        .map(|k| k.len())
    else {
        return false;
    };
    let rest = t[label_len..].trim_start_matches([' ', '\u{a0}']);
    // optional single letter (Table S2, Figure A1), then the number
    let rest = match rest.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => &rest[1..],
        _ => rest,
    };
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return false;
    }
    // A panel's letter set against the number belongs to it ('Figure 2B shows', 'Figure 7a,b show'); a
    // capitalised word set against it does not ('Table 1Demographic …').
    let mut after = &rest[digits..];
    let mut next = after.chars();
    if next.next().is_some_and(|c| c.is_ascii_alphabetic())
        && !next.next().is_some_and(char::is_alphabetic)
    {
        after = &after[1..];
    }
    caption_starts(after.trim_start_matches([' ', '\u{a0}']))
}

/// What follows a caption's label and number (as the sidecar's `CAPTION_RE` reads it): the end ("Table 1"),
/// a separator ("Fig. 3.", "Figure 2:", "Figure 1 |", "Table 1 —"), a capitalised word ("TABLE 1 Overview"), or a
/// parenthesis followed by one of these ("Figure 1 (color online).", "Fig. 1 (A) The network") is the caption's; a
/// lower-case word ("Figure 4 shows", "Table 2 lists", "Figure 1 (a) shows"), a comma or a semicolon ("Figure 13, 14,
/// and 15 show", "Fig. 8, we show", "Fig. 13(a), the iris plane") is the running text's: an in-text reference.
fn caption_starts(after: &str) -> bool {
    let running = |c: char| c.is_ascii_lowercase() || c == ',' || c == ';';
    match after.chars().next() {
        None => true,
        Some(c) if running(c) => false,
        Some('(') => {
            let close = after.find(')').map(|i| i + 1).unwrap_or(after.len());
            !after[close..].trim_start().starts_with(running)
        }
        Some(_) => true,
    }
}

#[cfg(test)]
#[path = "paragraphs_sections_captions_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "paragraphs_sections_captions_label_tests.rs"]
mod label_tests;
