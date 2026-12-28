//! Notes printed under tables (moved out of `paragraphs_sections`,
//!): how a note begins, note markers and legend entries, and `mark_table_notes`.

use crate::paragraphs_sections::{BlockView, Classified};

/// A paragraph that begins like a table note: "Note.", "Notes:", "Source:",
/// "Abbreviations:", a symbol marker ("*", "†", "‡", "§") or a one-character marker followed
/// by a space or bracket ("a p < .05", "1 Adjusted for age"). A capitalised word ("A total
/// of…") is an ordinary sentence and never a note.
pub fn is_table_note_start(t: &str) -> bool {
    let t = t.trim_start();
    let lower = t.to_ascii_lowercase();
    if is_author_note(&lower) {
        return false;
    }
    for k in [
        "notes",
        "note",
        "sources",
        "source",
        "abbreviations",
        "abbreviation",
    ] {
        if let Some(rest) = lower.strip_prefix(k)
            && rest.starts_with(['.', ':', ' '])
        {
            return true;
        }
    }
    let mut ch = t.chars();
    match (ch.next(), ch.next()) {
        // ∗ U+2217 and ⁎ U+204E: the asterisks math and journal fonts print (Yupanqui 2026)
        (Some(c), _) if "*∗⁎＊†‡§¶#".contains(c) => true,
        (Some(c), Some(n))
            if (c.is_ascii_lowercase() || c.is_ascii_digit())
                && (n == ' ' || n == ')' || n == ',') =>
        {
            // a lone marker, not the start of a word or number ("a ", "1 ", "b)")
            true
        }
        _ => false,
    }
}

/// A first-page author footnote ("*Corresponding Author", "E-mail: …", "These authors contributed
/// equally") starts like a note but belongs to no table (Zeng 2024 p1).
fn is_author_note(lower: &str) -> bool {
    let t = lower.trim_start_matches(|c: char| "*∗⁎＊†‡§¶#0123456789 ".contains(c));
    [
        "corresponding",
        "e-mail",
        "email",
        "these authors",
        "equal contribution",
        "contributed equally",
        "present address",
    ]
    .iter()
    .any(|k| t.starts_with(k))
}

/// A block that is only a note marker ('*', '†', 'ⴱ', 'a'): at most 3 characters, no digits,
/// at most one letter.
pub fn is_marker_only(t: &str) -> bool {
    let t = t.trim();
    let n = t.chars().count();
    n > 0
        && n <= 3
        && !t.chars().any(|c| c.is_ascii_digit())
        && t.chars()
            .filter(|c| c.is_alphabetic() && c.is_ascii())
            .count()
            <= 1
}

/// A legend entry under a table: its first sentence is a term of at most 4 words ending in '.'
/// or ':' ("Viability. High: …", "Task and metric. Det., detection; …").
pub fn is_legend_entry(t: &str) -> bool {
    let t = t.trim_start();
    let Some(end) = t.find(['.', ':']) else {
        return false;
    };
    let head = &t[..end];
    let words = head.split_whitespace().count();
    (1..=4).contains(&words)
        && head.chars().next().is_some_and(|c| c.is_uppercase())
        && head
            .chars()
            .all(|c| c.is_alphabetic() || c.is_whitespace() || c == '-' || c == '/')
}

/// A note block may run on for this many words before it is taken for body text.
pub const NOTE_MAX_WORDS: u32 = 40;

/// How far below a table (points) its first note may start.
pub const TABLE_NOTE_REACH: f32 = 24.0;

/// A block set at most this share of the body size, directly under a table, is its note whatever its first word
/// ('Values in parentheses indicate one standard error of the mean (SEM).', Zelinsky 2008 p7: 7.5 pt under a 10 pt
/// body). Unknown sizes (0.0) never count.
pub const NOTE_REL_SIZE: f32 = 0.9;

/// A block under a table that is set smaller than the body (`NOTE_REL_SIZE`): a note, though it does not begin like
/// one.
pub fn is_small_note(b: &BlockView<'_>) -> bool {
    b.rel_size > 0.0 && b.rel_size <= NOTE_REL_SIZE
}

/// Mark the notes printed under tables: a body-like block that starts within
/// TABLE_NOTE_REACH below a table on its page, overlaps it horizontally and begins like a
/// note or is set smaller than the body, and the note blocks that follow it directly, take the role
/// `table-note`.
pub fn mark_table_notes(
    blocks: &[BlockView<'_>],
    tables: &[(u32, [f32; 4])],
    out: &mut [Classified],
) {
    // a footnote directly under a table is the table's note (Marker labels both `Footnote`)
    let body_like = |r: &str| matches!(r, "body" | "fragment" | "footnote");
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        let under = tables.iter().any(|(p, t)| {
            let gap = b.bbox[1] - t[3];
            *p == b.page
                && (-2.0..=TABLE_NOTE_REACH).contains(&gap)
                && b.bbox[2].min(t[2]) - b.bbox[0].max(t[0]) > 0.0
                // a note does not start inside a line of text: no text block sits left of it on
                // the same line (Chen 2023 p6 '433) = 6.089,' then '∗ p = 0.014 …').
                // Notes may be centred or indented (Psarra, Zanesco, Silvan), and a marker set as
                // its own block beside a note ('ⴱ' in Melby-Lervåg 2013) does not count.
                && !blocks.iter().any(|o| {
                    o.page == b.page
                        && !is_marker_only(o.text)
                        && !is_table_note_start(o.text) // notes set side by side on one line
                        && o.bbox[0] < b.bbox[0] - 1.0
                        && o.bbox[2] > t[0]
                        && o.bbox[0] < t[2]
                        && o.bbox[3].min(b.bbox[3]) - o.bbox[1].max(b.bbox[1]) > 0.5 * (b.bbox[3] - b.bbox[1]).min(o.bbox[3] - o.bbox[1])
                        && o.bbox[1] >= t[3] - 2.0
                })
        });
        // a note the native sidecar took for text of a table it did not take (`table-text` since `figure-text`
        // before: a turned page's 'Note.'), or for a figure's text, is the note of a table element it sits
        // under, when it begins like one
        let figure_note = |k: usize, out: &[Classified]| {
            matches!(out[k].role, "table-text" | "figure-text")
                && is_table_note_start(blocks[k].text)
        };
        if under
            && ((body_like(out[i].role) && (is_table_note_start(b.text) || is_small_note(b)))
                || figure_note(i, out))
        {
            out[i].role = "table-note";
            let mut prev = i;
            while prev + 1 < blocks.len() {
                let (a, n) = (&blocks[prev], &blocks[prev + 1]);
                let gap = n.bbox[1] - a.bbox[3];
                // the notes run on while each block sits directly under the last (≤ 12 pt, same
                // column) and is note-sized, marker or not ("Coefficients for which the 95%
                // credible interval …" under "Abbreviation: …", Angele 2025 T6)
                let same_column = a.bbox[2].min(n.bbox[2]) - a.bbox[0].max(n.bbox[0]) > 0.0;
                let lower = n.text.trim_start().to_ascii_lowercase();
                if n.page != a.page
                    || !(-2.0..=12.0).contains(&gap)
                    || !(body_like(out[prev + 1].role) || figure_note(prev + 1, out))
                    || !same_column
                    || (!is_table_note_start(n.text)
                        && !is_legend_entry(n.text)
                        && n.word_count >= NOTE_MAX_WORDS)
                    || is_author_note(&lower)
                {
                    break;
                }
                out[prev + 1].role = "table-note";
                prev += 1;
            }
            i = prev + 1;
            continue;
        }
        i += 1;
    }
}

#[cfg(test)]
#[path = "paragraphs_sections_table_notes_tests.rs"]
mod tests;
