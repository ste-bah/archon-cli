//! The paper's first pages and the edges of its abstract.
//!
//! Pure functions over one document's blocks in reading order and the roles `classify_document` gave them.
//!
//! - **The first content page.** The native sidecar marks a cover sheet and the contents pages after it
//!   `FrontMatter`. The first content page is the first page holding any other block, and the page-1
//!   rules read it in place of page 1.
//! - **The abstract's notes and end** (`refine_abstract`). The abstract runs from its heading or lead to the
//!   next heading. Inside that run:
//!   - the paper's notes are front matter: keywords, copyright and licence lines, dates, correspondence, DOI
//!     and links, trial registration, 'Additional Information', affiliation lines, and the short rows under them;
//!   - the abstract ends at such a note when the text after it does not carry on the abstract's sentence;
//!   - it also ends where the abstract is set smaller than the body and a later paragraph is at body size.
//!
//!   What follows the end, up to the next heading, is body.
//! - **An unlabelled abstract** (`find_unlabelled_abstract`): a long paragraph on the first content page before
//!   any heading, followed by keywords or set apart from the body by its size.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::paragraphs_sections::{BlockView, Classified};

/// A row of fewer words is short: a keyword list, a label, an address line.
pub const SHORT_ROW_WORDS: u32 = 12;
/// A note is at most this long; a longer row is a paragraph, whatever it mentions…
pub const NOTE_MAX_WORDS: u32 = 60;
/// …but for a statement that says what it is in its first words (a licence, a permission, the funding).
pub const STATEMENT_MAX_WORDS: u32 = 250;
/// The row under a note's label ('ACM Reference Format:', 'Citation:') goes with it up to this long…
pub const LABELLED_MAX_WORDS: u32 = 80;
/// …and a statement under a declaration's label ('Author Contributions', Owen 2010: 284 words) up to this long.
pub const DECLARATION_MAX_WORDS: u32 = 400;
/// No abstract without structured labels is longer: such a run is its first paragraph and the paper's text.
pub const ABSTRACT_MAX_WORDS: u32 = 800;
/// An abstract set at most this size of the body is set smaller…
pub const ABSTRACT_SMALL: f32 = 0.95;
/// …and a paragraph set at least this size after it is at body size.
pub const BODY_SIZE: f32 = 0.97;
/// A paragraph this long sets the abstract's size, or ends it by its own.
pub const SIZE_PARAGRAPH_WORDS: u32 = 20;
/// No abstract is shorter: a run of fewer words is its first line, and the abstract goes on after a note.
pub const ABSTRACT_MIN_WORDS: u32 = 40;
/// An unlabelled abstract is a paragraph of this many words at least.
pub const UNLABELLED_MIN_WORDS: u32 = 80;
/// Set apart from the body by size: this much larger or smaller.
pub const UNLABELLED_LARGER: f32 = 1.05;
pub const UNLABELLED_SMALLER: f32 = 0.93;

/// The first two content pages (1-based): pages holding a block that is not `FrontMatter`. Page 1 is passed
/// over only when it holds text and all of it is `FrontMatter` (a cover sheet); a page 1 without text (a
/// figure, a table) is still the first page, as before.
pub fn content_pages(blocks: &[BlockView<'_>]) -> (u32, u32) {
    let has_text = |b: &&BlockView<'_>| !b.text.trim().is_empty();
    let pages: BTreeSet<u32> = blocks
        .iter()
        .filter(has_text)
        .filter(|b| b.block_type != "FrontMatter")
        .map(|b| b.page)
        .collect();
    let mut on_one = blocks
        .iter()
        .filter(has_text)
        .filter(|b| b.page == 1)
        .peekable();
    let cover = on_one.peek().is_some() && on_one.all(|b| b.block_type == "FrontMatter");
    let first = if cover {
        pages.first().copied().unwrap_or(1)
    } else {
        1
    };
    (
        first,
        pages
            .range(first + 1..)
            .next()
            .copied()
            .unwrap_or(first + 1),
    )
}

static KEYWORDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*(key\s*-?\s*words?|index\s+terms|author\s+keywords|additional\s+key\s+words|acm\s+classification|ccs\s+concepts|cr\s+categories|categories\s+and\s+subject\s+descriptors|subject\s+terms)\b",
    )
    .expect("keywords pattern")
});

/// Notes that open with their label: dates, editors, citation, correspondence, links, statements. A date's label
/// needs its date ('Received 12 October', 'Accepted: 5 May'), so that 'Published studies show …' is not one.
static NOTE_LEAD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*((received|accepted|revised|submitted|published(\s+online)?|available\s+online|first\s+published)\s*:?\s*(\d|(\w+\.?\s+){0,3}\d)|published\s+online\s*$|published\s+by\b|article\s+history|handling\s+editor|associate\s+editor|full\s+list\s+of\s+author\s+information|academic\s+editor|edited\s+by|reviewed\s+by|citation\s*:|to\s+cite\s+this|to\s+(cite|share)\s*:|how\s+to\s+cite|cite\s+this\s+article|corresponding\s+author|correspondence\s*(:|to\b|should|concerning)|e-?mail(\s+address(es)?)?\s*:|doi\b|https?://|www\.|trial\s+registration|registration\s*:|additional\s+information|supplementary\s+(information|materials?)|supporting\s+information|supplemental\s+materials?|open\s+data\s*(link)?\s*:|funding\s*(:|\.|information|statement|sources?)|conflicts?\s+of\s+interest|competing\s+interests?|data\s+availability|availability\s+of\s+data|code\s+availability|ethics\s+(approval|statement)|ethical\s+approval|study\s+approval|consent\s+(to|for)\s+(participate|publication)|informed\s+consent\s*:|authors?['’]?\s+contributions|preregistration\s+link|author\s+contributions|acm\s+reference\s+format|article\s+info|authors?['’]?\s+contact\s+information|abbreviations\s*:)",
    )
    .expect("note lead pattern")
});

/// Statements that say what they are in their first words and may run long: licences, permissions, funding,
/// declarations (ACM's 'Permission to make digital or hard copies …', 95 words).
static STATEMENT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*(this\s+is\s+an\s+open[\s-]access|this\s+(article|work)\s+is\s+(an\s+open[\s-]access|licensed|distributed|published\s+under)|open\s+access\s+this\s+article|published\s+with\s+licen[cs]e\s+by|permission\s+to\s+make\s+digital|publisher['’]?s\s+(disclaimer|note)\s*:|(this|the)\s+(work|research|study|project)\s+(was|is|has\s+been)\s+(partly\s+|partially\s+)?(supported|funded|conducted\s+with\s+(the\s+)?support)|(funding|support)\s+for\s+this\s+(work|research|study|project)|the\s+authors?\s+(declare|report|have\s+no|has\s+no)|conceptuali[sz]ation\b[^.]{0,80}:|this\s+article\s+(is\s+a\s+\w+\s+direct\s+submission|contains\s+supporting))",
    )
    .expect("statement pattern")
});

/// Notes that say what they are anywhere in a short row.
static NOTE_ANY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(©|\bcopyright\b|all\s+rights\s+reserved|creative\s+commons|\blicen[cs]e[ds]?\b|\blicensee\b|\bopen\s+access\b|check\s+for\s+updates|clinicaltrials\.gov|\bNCT\d{8}\b|\bprospero\b|\bdoi:?\s*10\.\d|doi\.org/|[\w.+-]+@[\w-]+\.[\w.-]+|\bvol(\.|ume)?\s*\d+\s*\||direct\s+submission|\bzip\s+code\b|\bphone\s*:|\bfax\s*:|\btel\.?\s*:|^\W*Ó\s*(19|20)\d\d\b|^\s*[\w.-]+\.(com|org|net|edu|gov)(/\S*)?\s*$)",
    )
    .expect("note pattern")
});

static AFFILIATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(universit\w*|department|dept\.|institut\w*|school\s+of|faculty\s+of|hospital|laborator\w*|college|centre|center\s+for|ministry|clinic)\b",
    )
    .expect("affiliation pattern")
});

/// A structured abstract's label alone or opening its paragraph ('Methods', 'Results:', 'Objectives Despite …',
/// JAMA's 'CONCLUSIONS AND RELEVANCE Working …'): part of the abstract, never a note. The label is followed by a
/// colon, a stop or a dash, the end of the row, or a capital: 'interventions; impulsivity; …' is a keyword list.
static ABSTRACT_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\W*(?i:background|objectives?|methods?|methodology|results?|conclusions?|purpose|aims?|design|setting|participants|interventions?|measurements?|main\s+outcome\s+measures?|findings|interpretation|significance|importance|context|limitations|discussion|introduction|materials\s+and\s+methods|study\s+design|data\s+sources|review\s+methods|practitioner\s+summary)(\s+(?i:and)\s+\w+)?(\s*[:.—–]|\s*$|\s+\p{Lu})",
    )
    .expect("abstract label pattern")
});

/// An address line: an institution's name, a comma, and no sentence (most of its longer words capitalised).
fn reads_as_affiliation(t: &str, words: u32) -> bool {
    if words > 25 || !t.contains(',') || !AFFILIATION_RE.is_match(t) {
        return false;
    }
    let long: Vec<&str> = t
        .split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 4)
        .collect();
    let capital = long
        .iter()
        .filter(|w| {
            w.chars()
                .find(|c| c.is_alphabetic())
                .is_some_and(char::is_uppercase)
        })
        .count();
    !long.is_empty() && capital * 2 >= long.len()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Keywords,
    Other,
}

static EMAIL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").expect("e-mail pattern"));

/// A letter-spaced label ('S C I E N T I F I C I N V E S T I G AT I O N S', the journal's rotated section label):
/// six pieces at least, nearly all of one or two letters.
fn is_spaced_label(t: &str) -> bool {
    let pieces: Vec<&str> = t.split_whitespace().collect();
    pieces.len() >= 6
        && pieces.iter().filter(|p| p.chars().count() <= 2).count() * 10 >= pieces.len() * 8
}

/// The paper's note this row is, if it is one.
pub fn abstract_note(t: &str, words: u32) -> Option<Note> {
    let t = t.trim();
    if is_spaced_label(t) {
        return Some(Note::Other); // a rotated label at the page's edge (Wilkinson 2013)
    }
    if words <= STATEMENT_MAX_WORDS && STATEMENT_RE.is_match(t) {
        return Some(Note::Other);
    }
    if words > NOTE_MAX_WORDS {
        return None;
    }
    if KEYWORDS_RE.is_match(t) {
        return Some(Note::Keywords);
    }
    if ABSTRACT_LABEL_RE.is_match(t) && !NOTE_LEAD_RE.is_match(t) {
        return None;
    }
    let short_note = words < 40 && NOTE_ANY_RE.is_match(t);
    // an address line with its e-mail ('Some University, Somewhere, name@example.com; A. Coauthor, …')
    let addresses = EMAIL_RE.is_match(t) && AFFILIATION_RE.is_match(t);
    (NOTE_LEAD_RE.is_match(t) || short_note || addresses || reads_as_affiliation(t, words))
        .then_some(Note::Other)
}

/// A keyword list: terms set apart by ';', '·', '|', '•' or commas, and no sentence in it ('Text reading; mobile
/// computing; gaze tracking; …', 13 words).
fn reads_as_list(t: &str, words: u32) -> bool {
    let seps = t
        .chars()
        .filter(|c| matches!(c, ';' | '·' | '|' | '•' | ',' | '兩'))
        .count() as u32;
    words <= LABELLED_MAX_WORDS
        && seps >= 2
        && seps * 4 >= words
        && !t.trim_end_matches('.').contains(". ")
}

/// A piece of a keyword list in a short row: terms set apart by ';', '·' or '•', or a row ending with ',' or ';'
/// ('Executive functions;', 'greenspace; mental fatigue; restorative environments'; Taylor & Francis prints the
/// keywords beside the abstract, so they come after it in reading order).
fn reads_as_keywords(t: &str, words: u32) -> bool {
    let t = t.trim();
    words < SHORT_ROW_WORDS
        && (t.contains([';', '·', '•']) || t.ends_with([',', ';']))
        && !t.contains(". ")
}

static DECLARATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(authors?['’]?\s+contributions?|funding|conflicts?\s+of\s+interest|competing\s+interests?|acknowledge?ments?|ethics|data\s+availability|disclosures?)\b")
        .expect("declaration pattern")
});

/// A note that is its label alone ('ACM Reference Format:', 'Citation:'): the row under it is its text.
fn is_label_note(t: &str) -> bool {
    let t = t.trim();
    let words = t.split_whitespace().count();
    (t.ends_with(':') && words <= 6) || (words <= 4 && NOTE_LEAD_RE.is_match(t))
}

/// `t` carries on the abstract after a note set in its way (a column's foot): the abstract's last row stopped
/// mid-sentence, `t` opens with a structured label, or the abstract so far is shorter than any abstract (its
/// first line set as a block of its own: Zhang (Han) 2020). A row in lower case after a full stop is not enough
/// (the rest of a drop-capped word: Bastani 2024).
fn carries_on(last: &str, t: &str, words: u32) -> bool {
    !stopped(last) || ABSTRACT_LABEL_RE.is_match(t.trim_start()) || words < ABSTRACT_MIN_WORDS
}

/// A drop cap set as a row of its own ('C' of 'Cerebrovascular', JAHA): the paper's text begins.
fn is_drop_cap(t: &str) -> bool {
    let mut c = t.trim().chars();
    c.next().is_some_and(char::is_uppercase) && c.next().is_none()
}

/// A section title the heading pass did not take ('I. INTRODUCTION', '1 Introduction', 'Methods'): a section
/// name, numbered or not. The paper's text begins.
static SECTION_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*((\d{1,2}(\.\d{1,2})*|[ivx]{1,4})\.?\s+)?(introduction|background|related\s+work|literature\s+review|methods?|materials\s+and\s+methods|methodology|results|discussion|general\s+discussion|conclusions?|references)\s*$",
    )
    .expect("section title pattern")
});

/// A structured abstract's label set alone as a heading (Cochrane: 'Background', 'Search methods', 'Selection
/// criteria', 'Data collection and analysis', 'Main results', "Authors' conclusions").
static ABSTRACT_LABEL_HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*(background|objectives?|aims?|purpose|methods?|methodology|design|setting|participants|interventions?|measurements?|main\s+outcome\s+measures?|results?|main\s+results|findings|conclusions?|authors['’]?\s+conclusions|interpretation|significance|importance|context|limitations|search\s+methods|selection\s+criteria|data\s+collection\s+and\s+analysis|data\s+sources|study\s+selection|data\s+extraction(\s+and\s+synthesis)?|review\s+methods|materials\s+and\s+methods)\s*[:.]?\s*$",
    )
    .expect("abstract label heading pattern")
});

/// The label a heading is, if it is a structured abstract's ('search methods'), as a key.
pub fn abstract_label_key(t: &str) -> Option<String> {
    ABSTRACT_LABEL_HEADING_RE.is_match(t.trim()).then(|| {
        t.to_lowercase()
            .chars()
            .filter(|c| c.is_alphabetic())
            .collect()
    })
}

/// `t` is a section title (`SECTION_TITLE_RE`).
pub fn is_section_title(t: &str) -> bool {
    SECTION_TITLE_RE.is_match(t.trim())
}

/// A line of names or an address ('B Zeynep Gunes Ozkan', '· Rei Yasuda 6'): most of its words of two letters or
/// more are capitalised, or it has no letters at all ('·').
fn reads_as_name_line(t: &str) -> bool {
    let named: Vec<&str> = t
        .split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .collect();
    let capital = named
        .iter()
        .filter(|w| {
            w.chars()
                .find(|c| c.is_alphabetic())
                .is_some_and(char::is_uppercase)
        })
        .count();
    capital * 2 > named.len() || !t.chars().any(char::is_alphabetic)
}

/// A short row that is a piece of a sentence ('erebrovascular accidents are the underlying cause'), not a name,
/// an address or a term: it starts in lower case and is no keyword list.
fn sentence_piece(t: &str, words: u32) -> bool {
    t.trim_start()
        .chars()
        .next()
        .is_some_and(char::is_lowercase)
        && !reads_as_keywords(t, words)
        && !reads_as_list(t, words)
}

/// The row ends a sentence.
fn stopped(t: &str) -> bool {
    t.trim_end()
        .trim_end_matches(['"', '\'', '”', '’', ')', ']'])
        .ends_with(['.', '!', '?'])
}

/// What `refine_abstract` changed, by rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AbstractChanges {
    pub notes: usize,
    pub under_notes: usize,
    pub ended_by_note: usize,
    pub ended_by_size: usize,
    pub after_end: usize,
}

/// The abstract's notes and end (rules a–c), over the roles `classify_document` gave. Only rows whose role
/// is `abstract` change; a heading closes the run.
pub fn refine_abstract(
    blocks: &[BlockView<'_>],
    out: &mut [Classified],
    first: u32,
) -> AbstractChanges {
    let mut ch = AbstractChanges::default();
    let mut words = 0u32; // abstract words so far in this run
    let mut last = String::new(); // the abstract's last row
    let mut size = 0.0f32; // the abstract's size: its first paragraph's
    let mut under_note = false; // the rows before were a note and the short rows under it
    let mut under_label = false; // the row before was a note's label alone
    let mut declaration_label = false; // …and the label a declaration's: its statement may run long
    let mut under_keywords = false; // the note was a keywords label: its terms may run to a long list
    let mut keywords_seen = false; // a keywords label in this run: its terms may come after the abstract
    let mut pending = false; // a note came after abstract text: the next row says whether the abstract goes on
    let mut ended = false;
    for (b, c) in blocks.iter().zip(out.iter_mut()) {
        if c.role == "heading" {
            // a note set as a heading keeps the abstract's run open, as `classify_document` does
            if !ended && abstract_note(b.text, b.word_count).is_some() {
                (under_note, under_label) = (true, is_label_note(b.text));
                // a 'Keywords' heading: its terms follow (Novack 2025)
                if abstract_note(b.text, b.word_count) == Some(Note::Keywords) {
                    (under_keywords, keywords_seen) = (true, true);
                }
                pending |= words > 0;
                continue;
            }
            (words, size, under_note, pending, ended, keywords_seen) =
                (0, 0.0, false, false, false, false);
            last.clear();
            continue;
        }
        // a drop cap after abstract text ('T' of 'The term …', Mézière 2023; read as margin text at the column's
        // edge) opens the paper's text: the abstract ends before it
        if matches!(c.role, "margin" | "abstract") && is_drop_cap(b.text) && words > 0 && !ended {
            ended = true;
            ch.after_end += 1;
            if c.role == "abstract" {
                c.role = "fragment";
            }
            continue;
        }
        // a keywords label read before the abstract's first row (Corbett 2015): its terms may follow inside the run
        if c.role == "front-matter" && abstract_note(b.text, b.word_count) == Some(Note::Keywords) {
            (under_note, under_keywords, keywords_seen) = (true, true, true);
            under_label = is_label_note(b.text);
            continue;
        }
        if c.role != "abstract" {
            continue;
        }
        let t = b.text.trim();
        if let Some(note) = abstract_note(t, b.word_count) {
            c.role = "front-matter";
            ch.notes += 1;
            under_note = true;
            under_keywords = note == Note::Keywords;
            keywords_seen |= under_keywords;
            under_label = is_label_note(t);
            declaration_label = under_label && DECLARATION_RE.is_match(t);
            pending |= words > 0 && !ended;
            continue;
        }
        if is_section_title(t) {
            // the heading pass missed it (Guglielmo 2023 p3 'I. INTRODUCTION'): the paper's text begins
            (under_note, pending, ended) = (false, false, true);
            c.role = if b.word_count < 4 { "fragment" } else { "body" };
            ch.after_end += 1;
            continue;
        }
        let most = if declaration_label {
            DECLARATION_MAX_WORDS
        } else {
            LABELLED_MAX_WORDS
        };
        let labelled = std::mem::take(&mut under_label) && b.word_count <= most;
        // under a keywords label: a list, or a term on a row of its own ('cognition', 'dementia': Corbett 2015)
        let listed = under_keywords
            && (reads_as_list(t, b.word_count) || (b.word_count <= 4 && !stopped(t)));
        let keyword_terms = keywords_seen && reads_as_keywords(t, b.word_count);
        if is_drop_cap(t) {
            under_note = false;
        }
        let short =
            b.word_count < SHORT_ROW_WORDS && !is_drop_cap(t) && !sentence_piece(t, b.word_count);
        // a line of names: before any abstract text, read after the heading (Hagihara 2026: '· Rei Yasuda 6');
        // after it, the corresponding author at the column's foot (Bixler 2016: '✉ Robert Bixler')
        let name_line = short && reads_as_name_line(t);
        if name_line && words > 0 && !ended {
            pending = true;
        }
        if (keyword_terms || name_line || under_note && (labelled || listed || short))
            && !ABSTRACT_LABEL_RE.is_match(t)
        {
            c.role = "front-matter";
            ch.under_notes += 1;
            if keyword_terms {
                (under_note, under_keywords) = (true, true); // 'attentional biases;' then 'depression'
            }
            continue;
        }
        under_note = false;
        if !ended && pending {
            pending = false;
            if !carries_on(&last, t, words) {
                ended = true;
                ch.ended_by_note += 1;
            }
        }
        if !ended
            && size > 0.0
            && size < ABSTRACT_SMALL
            && b.word_count >= SIZE_PARAGRAPH_WORDS
            && b.rel_size >= BODY_SIZE
            && b.rel_size - size >= 0.05
        {
            ended = true;
            ch.ended_by_size += 1;
        }
        if ended {
            // as `classify_document` reads a row after the abstract: names and lines on the first page are
            // front matter, a short row elsewhere a fragment, a piece of a sentence body
            c.role = if b.word_count >= SHORT_ROW_WORDS {
                "body"
            } else if b.page == first && !is_drop_cap(t) && reads_as_name_line(t) {
                "front-matter"
            } else if b.word_count < 4 {
                "fragment"
            } else {
                "body"
            };
            ch.after_end += 1;
            continue;
        }
        words += b.word_count;
        last = t.to_string();
        if size == 0.0 && b.word_count >= SIZE_PARAGRAPH_WORDS && b.rel_size > 0.0 {
            size = b.rel_size;
        }
    }
    ch
}

// The passes after `refine_abstract` (rules f and the first page's keywords), in a file of their own.
#[path = "paragraphs_front_passes.rs"]
mod passes;
pub use passes::{
    abstract_beside_introduction, cap_long_abstract, find_unlabelled_abstract, first_page_keywords,
    text_without_opening,
};

// The notes outside the first page's flow, last of the role passes.
#[path = "paragraphs_front_notes.rs"]
mod notes;
pub use notes::{NoteChanges, NoteForm, is_note_label, note_form, notes_outside_flow};

#[cfg(test)]
#[path = "paragraphs_front_test_support.rs"]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "paragraphs_front_tests.rs"]
mod tests;
