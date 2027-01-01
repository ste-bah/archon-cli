//! The paper's notes outside the first page's flow. The front-matter rule reads the abstract's run; the same
//! notes printed elsewhere were left `body`: a journal's sidebar on page 3 (Scharfen 2021's keywords), the dates line
//! at an article's end (Koerner 2026 p11), an Elsevier preprint's footer (Gunawardena 2025 p1), Frontiers' sidebar
//! read after the abstract (Falch 2024 p1), ACM's reference format below the abstract (Zhang 2021 p1), the licence and
//! publisher's notes on the last page (Nature, Springer, Frontiers).
//!
//! `notes_outside_flow`, last of the role passes: a `body` row on any page whose form is unmistakably a note
//! (`note_form`) is `front-matter`, and so are the rows under it on its page: the text under a label set alone
//! ('CITATION'), the term list under a keywords label, short rows that are no piece of a sentence (a venue line, an
//! address, 'Licensee MDPI, Basel, Switzerland.'), the lower-case tail of a licence or citation sentence. A heading,
//! a drop cap, a new page or any other row ends what is under a note. Declarations (funding, contributions, conflicts,
//! ethics, data availability, acknowledgments) are the paper's own sections and stay body. Only `body` rows change.

use super::*;

/// The notes a row can be by its form outside the abstract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteForm {
    Dates,
    Keywords,
    Preprint,
    Citation,
    Licence,
    Correspondence,
    Editors,
    Doi,
    PublisherNote,
}

/// A date line is short ('Received: 25 January 2024; Received in revised form 18 July 2024; Accepted …', 15 words).
pub const DATES_MAX_WORDS: u32 = 40;
/// A preprint's footer or an arXiv stamp.
pub const PREPRINT_MAX_WORDS: u32 = 15;
/// A citation note with its many authors (Frazier 2023: 68 words), a publisher's note.
pub const CITATION_MAX_WORDS: u32 = 120;
/// A DOI line.
pub const DOI_MAX_WORDS: u32 = 10;
/// 'Published by Elsevier Ltd.' is a note; a longer row opening so is a sentence.
pub const PUBLISHED_BY_MAX_WORDS: u32 = 12;
/// A lower-case tail of a licence or citation sentence set apart ('permitted which does not comply with', Frontiers).
pub const TAIL_MAX_WORDS: u32 = 15;

/// A date: '18 December 2025', '30‑Aug‑2023', 'December 04, 2024', 'April 2019', '30.09.2022', '2024-03-26'; English
/// and German month names, abbreviated or not.
const DATE: &str = r"(\d{1,2}(st|nd|rd|th)?\.?[\s\-‑–]+MONTH,?[\s\-‑–]+\d{4}|MONTH\s+\d{1,2}(st|nd|rd|th)?,?\s+\d{4}|\d{1,2}[./-]\s?\d{1,2}[./-]\s?\d{2,4}|\d{4}[./-]\d{1,2}[./-]\d{1,2}|MONTH\s+\d{4})";
const MONTH: &str = r"(jan(uary)?|feb(ruary)?|mar(ch)?|apr(il)?|may|june?|july?|aug(ust)?|sep(t(ember)?)?|oct(ober)?|nov(ember)?|dec(ember)?|januar|februar|märz|mai|juni|juli|oktober|dezember)\.?";

/// A date's label and its date ('Received: 18 December 2025', 'PUBLISHED 26 March 2024', 'Published Online: April
/// 26, 2021', 'Manuscript received 8 July 2011', 'Eingereicht: 30.09.2022'): the label alone is no note, nor is
/// 'Received 12 sessions of training'.
static DATES_RE: LazyLock<Regex> = LazyLock::new(|| {
    let label = r"(received|accepted(\s+for\s+publication)?|revised|resubmitted|submitted|published(\s+online)?|available\s+online|first\s+published(\s+online)?|online\s+publication\s+date|manuscript\s+received|date\s+of\s+(publication|current\s+version|acceptance)|article\s+history\s*:?\s*received|eingereicht|angenommen|überarbeitet|veröffentlicht)";
    let date = DATE.replace("MONTH", MONTH);
    Regex::new(&format!(
        r"(?i)^\W*{label}\b(\s+in\s+revised\s+form)?(\s+on)?\s*:?\s*{date}"
    ))
    .expect("dates pattern")
});

static NOTE_KEYWORDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(key\s*-?\s*words?|index\s+terms|author\s+keywords|additional\s+key\s+words|schlüsselwörter)\b")
        .expect("note keywords pattern")
});

static PREPRINT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(preprint\s+submitted\s+to\b|arxiv:\s*\d{4}\.\d{4,5})")
        .expect("preprint pattern")
});

static CITATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(please\s+cite\s+(this\s+(article|paper)\s+)?as|acm\s+reference\s+format|how\s+to\s+cite(\s+this\s+(article|paper|chapter))?|to\s+cite\s+this\s+(article|paper)|cite\s+this\s+(article|paper)|citation\s*:)")
        .expect("citation pattern")
});

/// A licence or copyright line, as it opens: '© 2024 …', 'Copyright © 2022 …', 'Copyright 2004 Psychonomic Society',
/// 'Open Access This article is licensed …', 'This is an open-access article …', ACM's 'Permission to make digital …'.
static LICENCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*((copyright\s*:?\s*)?(©|\(c\)\s*(19|20)\d\d)|copyright\s+((19|20)\d\d|(is\s+)?held\s+by|by\s+the|the\s+authors?|of\s+the\s+authors?)|open\s+access\s+this\s+(article|chapter|book)|this\s+is\s+an\s+open[\s-]access\s+article|this\s+(article|work)\s+is\s+(an\s+open[\s-]access|licensed\s+under|distributed\s+under)|permission\s+to\s+make\s+digital)")
        .expect("licence pattern")
});

/// ACM's reference format, cut from its label ('Everitt, and Jeffrey P. Bigham. 2021. Screen Recognition: … ACM, New
/// York, NY, USA, 21 pages.', Zhang 2021 p1): a reference entry gives its pages as a range, never as 'N pages' after
/// ACM's city (no reference row of the 499 does).
static ACM_FORMAT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bnew\s+york,\s+ny,\s+usa,?\s+\d+\s+pages\b").expect("ACM format pattern")
});

static PUBLISHED_BY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\W*published\s+by\s+\S").expect("published-by pattern"));

static CORRESPONDENCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(\*\s*)?(correspond(ence|ing\s+authors?)\b|address\s+(for\s+)?correspondence|reprints?\s+and\s+permissions?|e-?mail(\s+address(es)?)?\s*:|korrespondenzadresse)")
        .expect("correspondence pattern")
});

static EDITORS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(edited\s+by|reviewed\s+by|academic\s+editor|handling\s+editor|associate\s+editor|section\s+editor|guest\s+editor)\b")
        .expect("editors pattern")
});

static DOI_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(doi\s*:?\s*10\.\d{3,}|https?://(dx\.)?doi\.org/10\.)")
        .expect("doi pattern")
});

static PUBLISHER_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*((disclaimer\s*/\s*)?publisher['’]?s\s+(note|disclaimer)|springer\s+nature\s+remains\s+neutral)")
        .expect("publisher note pattern")
});

/// A note's label set alone ('CITATION', 'KEYWORDS', 'COPYRIGHT', 'ACM Reference Format:', 'Please cite as:'): the
/// row under it is its text.
static NOTE_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(please\s+cite\s+(this\s+(article|paper)\s+)?as|citation|key\s*-?\s*words?|index\s+terms|copyright|acm\s+reference\s+format|how\s+to\s+cite(\s+this\s+(article|paper))?|correspondence|edited\s+by|reviewed\s+by|received|accepted|published|open\s+access)\s*:?\s*$")
        .expect("note label pattern")
});

static KEYWORDS_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(key\s*-?\s*words?|index\s+terms)\W*$").expect("keywords label pattern")
});

/// The note `t` is by its form, if it is one. A note opens with its label: a row whose first letter is lower case
/// is a piece of a sentence ('corresponding author upon reasonable request.'), unless it opens with '©' or '(c)'.
pub fn note_form(t: &str, words: u32) -> Option<NoteForm> {
    let t = t.trim();
    if words <= CITATION_MAX_WORDS && ACM_FORMAT_RE.is_match(t) {
        return Some(NoteForm::Citation); // its text may open mid-sentence, cut from its label
    }
    if words <= DOI_MAX_WORDS && DOI_RE.is_match(t) {
        return Some(NoteForm::Doi); // 'https://doi.org/…', 'doi: 10.…' in lower case
    }
    let lower = t
        .chars()
        .find(|c| c.is_alphanumeric())
        .is_some_and(char::is_lowercase);
    if lower && !t.starts_with('©') && !t.to_ascii_lowercase().starts_with("(c)") {
        return None;
    }
    let forms: [(bool, NoteForm); 9] = [
        (
            words <= DATES_MAX_WORDS && DATES_RE.is_match(t),
            NoteForm::Dates,
        ),
        (
            words <= NOTE_MAX_WORDS && NOTE_KEYWORDS_RE.is_match(t),
            NoteForm::Keywords,
        ),
        (
            words <= PREPRINT_MAX_WORDS && PREPRINT_RE.is_match(t),
            NoteForm::Preprint,
        ),
        (
            words <= CITATION_MAX_WORDS && CITATION_RE.is_match(t),
            NoteForm::Citation,
        ),
        (
            words <= STATEMENT_MAX_WORDS && LICENCE_RE.is_match(t),
            NoteForm::Licence,
        ),
        (
            words <= PUBLISHED_BY_MAX_WORDS && PUBLISHED_BY_RE.is_match(t),
            NoteForm::Licence,
        ),
        (
            words <= NOTE_MAX_WORDS && CORRESPONDENCE_RE.is_match(t),
            NoteForm::Correspondence,
        ),
        (
            words <= NOTE_MAX_WORDS && EDITORS_RE.is_match(t),
            NoteForm::Editors,
        ),
        (
            words <= CITATION_MAX_WORDS && PUBLISHER_NOTE_RE.is_match(t),
            NoteForm::PublisherNote,
        ),
    ];
    forms.iter().find(|(hit, _)| *hit).map(|(_, f)| *f)
}

/// `t` is a note's label set alone.
pub fn is_note_label(t: &str, words: u32) -> bool {
    words <= 4 && NOTE_LABEL_RE.is_match(t.trim())
}

/// A list of terms set apart by ';', '·', '|' or '•' (not commas: a sentence has those), with no sentence in it:
/// 'Perceptual functions · Multiple-object tracking · High-performance athletes · Brain training · Soccer'.
fn term_list(t: &str, words: u32) -> bool {
    let seps = t
        .chars()
        .filter(|c| matches!(c, ';' | '·' | '|' | '•'))
        .count() as u32;
    words <= LABELLED_MAX_WORDS
        && seps >= 2
        && seps * 4 >= words
        && !t.trim_end_matches('.').contains(". ")
}

/// Rows a note's run passes over: furniture and the rows the classifier set apart (a table's text too, as a figure's:
/// gave it a role of its own, not another place in the run).
fn passed_over(role: &str) -> bool {
    matches!(
        role,
        "fragment" | "folio" | "margin" | "footnote" | "figure-text" | "table-text"
    )
}

/// What is under a note while it runs: the note's form, its last row, whether it was a label set alone (and a
/// keywords label), its page, and the words of a citation so far (a citation note or label: its authors, title,
/// journal and links run over several rows).
struct Open {
    form: Option<NoteForm>,
    last: usize,
    label: bool,
    keywords: bool,
    page: u32,
    cited: Option<u32>,
}

/// A citation's label set alone: 'Please cite as:', 'CITATION', 'How to cite this article:'.
fn citation_label(t: &str, words: u32) -> bool {
    is_note_label(t, words)
        && (CITATION_RE.is_match(t)
            || t.trim_start_matches(|c: char| !c.is_alphabetic())
                .to_lowercase()
                .starts_with("citation"))
}

/// The words a row under a citation's label may hold, and the most the citation runs to (its authors, title,
/// journal and links: JMIR's 'Please cite as:' box, Chen 2021 p12).
pub const CITATION_ROW_MAX_WORDS: u32 = 40;

/// What `notes_outside_flow` changed, by rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteChanges {
    /// rows that are a note by their form, or a label set alone
    pub notes: usize,
    /// a term list under a keywords label on its page
    pub terms: usize,
    /// the text under a label, short rows under a note, the tail of a note's sentence
    pub under_notes: usize,
}

/// `body` rows that are the paper's notes by their form, and the rows under them, are `front-matter`.
pub fn notes_outside_flow(blocks: &[BlockView<'_>], out: &mut [Classified]) -> NoteChanges {
    let mut ch = NoteChanges::default();
    let mut open: Option<Open> = None;
    let mut keywords_page: Option<u32> = None; // a keywords note read on this page, no heading since
    for i in 0..out.len() {
        let b = &blocks[i];
        let (t, w) = (b.text.trim(), b.word_count);
        if out[i].role == "heading" {
            (open, keywords_page) = (None, None);
            continue;
        }
        let form = note_form(t, w);
        let label = is_note_label(t, w);
        if form == Some(NoteForm::Keywords) || (label && KEYWORDS_LABEL_RE.is_match(t)) {
            keywords_page = Some(b.page);
        }
        let cited = open.as_ref().and_then(|o| o.cited);
        // a citation's label or note opens a citation; any other note or row the earlier rules took ends it (the
        // keywords or a summary box between: Romeo 2024 p1, Wilkinson 2013 p1)
        let opens_citation = if citation_label(t, w) {
            Some(0)
        } else if form == Some(NoteForm::Citation) {
            Some(w)
        } else {
            None
        };
        let opens = |form: Option<NoteForm>, label: bool| Open {
            form,
            last: i,
            label,
            keywords: label && KEYWORDS_LABEL_RE.is_match(t),
            page: b.page,
            cited: opens_citation,
        };
        if out[i].role != "body" {
            open = if label {
                Some(opens(form, true)) // 'CITATION' as a fragment: the row under it is its text
            } else if passed_over(out[i].role) {
                if is_drop_cap(t) {
                    None // the paper's text begins (a drop cap read as margin text)
                } else {
                    open
                }
            } else if out[i].role == "front-matter" && (form.is_some() || open.is_some()) {
                // a note the earlier rules took, or a row under one: what follows may still be under it
                let form = form.or(open.as_ref().and_then(|o| o.form));
                Some(opens(form, false))
            } else {
                None
            };
            continue;
        }
        if label || form.is_some() {
            out[i].role = "front-matter";
            ch.notes += 1;
            open = Some(opens(form, label));
            continue;
        }
        if keywords_page == Some(b.page) && (term_list(t, w) || reads_as_keywords(t, w)) {
            out[i].role = "front-matter";
            ch.terms += 1;
            open = None;
            continue;
        }
        let under = open
            .as_ref()
            .filter(|o| o.page == b.page)
            .and_then(|o| under_note(o, blocks[o.last].text.trim(), t, w));
        match under {
            Some(label) => {
                out[i].role = "front-matter";
                ch.under_notes += 1;
                let form = open.as_ref().and_then(|o| o.form);
                let keywords = open.as_ref().is_some_and(|o| o.keywords);
                open = Some(Open {
                    form,
                    last: i,
                    label,
                    keywords: keywords && label,
                    page: b.page,
                    cited: cited.map(|c| c + w),
                });
            }
            None => open = None,
        }
    }
    ch
}

/// Whether the body row `t` is under the open note whose last row is `last`; Some(label) when it is, `label` telling
/// whether the rows after it are still a label's text (the terms under a keywords label).
fn under_note(o: &Open, last: &str, t: &str, w: u32) -> Option<bool> {
    if o.keywords {
        // under a keywords label: its terms, a list or a term on a row of its own
        return (reads_as_list(t, w) || reads_as_keywords(t, w) || (w <= 4 && !stopped(t)))
            .then_some(true);
    }
    if o.label && w <= LABELLED_MAX_WORDS {
        return Some(false); // the label's text ('CITATION' → 'Falch L and Lohan KS (2024), …')
    }
    if o.cited.is_some_and(|c| c + w <= LABELLED_MAX_WORDS)
        && w < CITATION_ROW_MAX_WORDS
        && !stopped(last)
    {
        return Some(false); // a citation's title, journal and links on their rows (Chen 2021 p12, JMIR)
    }
    if w < SHORT_ROW_WORDS && !sentence_piece(t, w) && !is_section_title(t) && !is_drop_cap(t) {
        return Some(false); // 'CHI '21, May 8–13, 2021, Yokohama, Japan', 'Licensee MDPI, Basel, Switzerland.'
    }
    let tail = matches!(
        o.form,
        Some(NoteForm::Licence | NoteForm::Citation | NoteForm::PublisherNote)
    ) && !stopped(last)
        && t.chars().next().is_some_and(char::is_lowercase)
        && w <= TAIL_MAX_WORDS;
    tail.then_some(false)
}

#[cfg(test)]
#[path = "paragraphs_front_notes_tests.rs"]
mod tests;
