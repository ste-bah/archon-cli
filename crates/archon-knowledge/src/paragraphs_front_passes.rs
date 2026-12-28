//! `paragraphs_front`'s passes over the classified rows after the abstract's notes and end: an
//! unlabelled abstract (rule f), an abstract read beside the introduction's heading, the first page's keywords, and
//! the text of a document with no heading and no abstract.

use super::*;

/// rule (f): in a document with no abstract on its first two content pages, the first paragraph of
/// UNLABELLED_MIN_WORDS words on the first content page before any heading — front matter by its position — is
/// the abstract when keywords follow it or it is set apart from the body by size (Nature's summary paragraph).
/// The rows after it on that page carry it on while they open with a structured label (JAMA's 'RESULTS', set
/// without a colon), are set at its own size, or follow a row that stopped mid-sentence (Kang 2015, the next
/// column); after that, its paragraphs up to the first heading are body and its notes stay front matter.
/// Returns the abstract's index.
pub fn find_unlabelled_abstract(
    blocks: &[BlockView<'_>],
    out: &mut [Classified],
    first: u32,
    second: u32,
) -> Option<usize> {
    if blocks
        .iter()
        .zip(out.iter())
        .any(|(b, c)| c.role == "abstract" && b.page <= second)
    {
        return None;
    }
    // the first section heading: a heading that is not a section's title (the paper's title read as a heading,
    // Vartanian 2016) leaves the rows after it as they were, body, not front matter
    let heading = (0..out.len())
        .find(|&i| out[i].role == "heading" && is_section_title(blocks[i].text))
        .unwrap_or(out.len());
    let before_any_heading = |i: usize| !out[..i].iter().any(|c| c.role == "heading");
    let cand = (0..heading).find(|&i| {
        let b = &blocks[i];
        b.page == first
            && (out[i].role == "front-matter" || (out[i].role == "body" && !before_any_heading(i)))
            && b.block_type != "FrontMatter"
            && b.word_count >= UNLABELLED_MIN_WORDS
    })?;
    // the next row that is not a note, a mark or a margin line: keywords, after the sidebar's notes (Jung 2015)
    let next = (cand + 1..blocks.len()).find(|&j| {
        !matches!(out[j].role, "fragment" | "folio" | "margin" | "footnote")
            && abstract_note(blocks[j].text, blocks[j].word_count) != Some(Note::Other)
    });
    let keywords = next.is_some_and(|j| {
        abstract_note(blocks[j].text, blocks[j].word_count) == Some(Note::Keywords)
    });
    let r = blocks[cand].rel_size;
    let apart = r > 0.0 && (r >= UNLABELLED_LARGER || r <= UNLABELLED_SMALLER);
    if !(keywords || apart) {
        return None;
    }
    out[cand].role = "abstract";
    let mut under_label = false;
    let mut last = blocks[cand].text;
    let mut going = true;
    for i in cand + 1..heading {
        let b = &blocks[i];
        if b.page != first || out[i].role != "front-matter" || b.block_type == "FrontMatter" {
            continue;
        }
        if let Some(note) = abstract_note(b.text, b.word_count) {
            under_label = is_label_note(b.text) || note == Note::Keywords;
            continue;
        }
        if std::mem::take(&mut under_label) && b.word_count <= LABELLED_MAX_WORDS {
            continue;
        }
        if b.word_count < SHORT_ROW_WORDS {
            // a keyword list without its label ends the abstract (Foroughi 2016: an epigraph follows, set at the
            // abstract's size)
            if reads_as_list(b.text, b.word_count) || reads_as_keywords(b.text, b.word_count) {
                going = false;
            }
            continue;
        }
        let same_size = apart && (b.rel_size - r).abs() <= 0.02;
        going = going && (same_size || ABSTRACT_LABEL_RE.is_match(b.text) || !stopped(last));
        out[i].role = if going { "abstract" } else { "body" };
        last = b.text;
    }
    Some(cand)
}

/// Keywords on the paper's first page that no abstract run reached (Taylor & Francis prints them in a sidebar read
/// after the introduction's heading; ACM's 'Author Keywords' under the abstract column): the label and the terms
/// under it are front matter. Only body and fragment rows change. Returns how many.
pub fn first_page_keywords(blocks: &[BlockView<'_>], out: &mut [Classified], first: u32) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        if b.page != first || abstract_note(b.text, b.word_count) != Some(Note::Keywords) {
            i += 1;
            continue;
        }
        if matches!(out[i].role, "body" | "fragment") {
            out[i].role = "front-matter";
            n += 1;
        }
        let mut j = i + 1;
        while j < blocks.len()
            && blocks[j].page == first
            && matches!(out[j].role, "body" | "fragment")
        {
            let (t, w) = (blocks[j].text.trim(), blocks[j].word_count);
            let term = reads_as_list(t, w)
                || reads_as_keywords(t, w)
                || (w < SHORT_ROW_WORDS
                    && !sentence_piece(t, w)
                    && !is_section_title(t)
                    && !is_drop_cap(t));
            if !term {
                break;
            }
            out[j].role = "front-matter";
            n += 1;
            j += 1;
        }
        i = j;
    }
    n
}

/// An 'Abstract' heading read straight before the introduction's (ACM's two columns: 'ABSTRACT' and
/// 'INTRODUCTION' side by side, Khamis 2018): the first paragraph after them is the abstract. Returns its index.
pub fn abstract_beside_introduction(
    blocks: &[BlockView<'_>],
    out: &mut [Classified],
) -> Option<usize> {
    let skip = |r: &str| {
        matches!(
            r,
            "fragment" | "folio" | "margin" | "footnote" | "front-matter"
        )
    };
    let h = (0..out.len()).find(|&i| {
        out[i].role == "heading" && crate::paragraphs_sections::is_abstract_heading(blocks[i].text)
    })?;
    let next = (h + 1..out.len()).find(|&j| !skip(out[j].role))?;
    if out[next].role != "heading" || !is_section_title(blocks[next].text) {
        return None;
    }
    let para = (next + 1..out.len()).find(|&k| !skip(out[k].role))?;
    if out[para].role != "body"
        || blocks[para].word_count < SIZE_PARAGRAPH_WORDS * 2
        || blocks[para].page != blocks[h].page
    {
        return None;
    }
    out[para].role = "abstract";
    Some(para)
}

/// the text of a document that never opens it. The first content page is front matter by its position up
/// to the first heading or abstract; a document with neither anywhere (a corrigendum, an erratum, a one-page notice:
/// Chang 2012) would have no text of its own. There, the page's paragraphs of running text are body: rows of
/// SHORT_ROW_WORDS words at least that end a sentence, open with a letter, are no line of names, and are no note by
/// its form or by its label at any length (the 73-word 'Correspondence to: …' at the page's foot stays front matter).
/// Only rows the position rule made `front-matter` change, not the sidecar's `FrontMatter` blocks (a cover sheet).
/// Returns how many.
pub fn text_without_opening(blocks: &[BlockView<'_>], out: &mut [Classified], first: u32) -> usize {
    if out.iter().any(|c| matches!(c.role, "heading" | "abstract")) {
        return 0;
    }
    let mut n = 0;
    for (b, c) in blocks.iter().zip(out.iter_mut()) {
        if b.page == first
            && c.role == "front-matter"
            && b.block_type != "FrontMatter"
            && running_text(b.text.trim(), b.word_count)
        {
            c.role = "body";
            n += 1;
        }
    }
    n
}

/// A paragraph of the paper's own text, whatever its position: see `text_without_opening`.
fn running_text(t: &str, words: u32) -> bool {
    words >= SHORT_ROW_WORDS
        && stopped(t)
        && t.starts_with(char::is_alphabetic)
        && !reads_as_name_line(t)
        && abstract_note(t, words).is_none()
        && note_form(t, words).is_none()
        && !NOTE_LEAD_RE.is_match(t)
        && !EMAIL_RE.is_match(t)
}

#[cfg(test)]
#[path = "paragraphs_front_passes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "paragraphs_front_cases_tests.rs"]
mod cases_tests;

#[cfg(test)]
#[path = "paragraphs_front_samples_tests.rs"]
mod samples_tests;

#[cfg(test)]
#[path = "paragraphs_front_corrigendum_tests.rs"]
mod corrigendum_tests;

/// an abstract run (rows between two headings) with no structured label and more than ABSTRACT_MAX_WORDS
/// words is its first paragraph and the paper's text after it (Owen 2010, a Nature letter's PMC copy: 'Abstract'
/// over the summary paragraph and the letter, 1,197 words). Returns how many rows became body.
pub fn cap_long_abstract(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let mut changed = 0;
    let mut i = 0;
    while i < out.len() {
        if out[i].role != "abstract" {
            i += 1;
            continue;
        }
        let end = (i..out.len())
            .find(|&k| out[k].role == "heading")
            .unwrap_or(out.len());
        let run: Vec<usize> = (i..end).filter(|&k| out[k].role == "abstract").collect();
        let words: u32 = run.iter().map(|&k| blocks[k].word_count).sum();
        let labelled = run
            .iter()
            .any(|&k| ABSTRACT_LABEL_RE.is_match(blocks[k].text.trim_start()));
        if words > ABSTRACT_MAX_WORDS && !labelled {
            let first = run
                .iter()
                .position(|&k| blocks[k].word_count >= UNLABELLED_MIN_WORDS)
                .unwrap_or(0);
            for &k in &run[first + 1..] {
                out[k].role = if blocks[k].word_count >= 4 {
                    "body"
                } else {
                    "fragment"
                };
                changed += 1;
            }
        }
        i = end;
    }
    changed
}
