//! Material after the reference list.
//!
//! A reference list runs from its heading to the next heading, and everything printed after the entries without a
//! heading of its own used to take the role `reference`: figure legends on a manuscript's figure pages, author
//! biographies, publisher's and licence notes, table notes, running heads, Cochrane's characteristics tables. Here,
//! per row, so that entries read after such material in column order stay `reference` (Chen 2023 p10):
//! - `ends_reference_list`: a back section's title the heading pass did not take ('Appendix A …', Cochrane's
//!   'C H A R A C T E R I S T I C S O F S T U D I E S') is a heading, and the list ends there;
//! - `refine_reference_rows`: a caption label, a biography, a back-matter note, the list's own note, a table note or a
//!   running head takes its own role;
//! - `reference_legend_runs`: after the label captions took their descriptions, a row that is not an entry and
//!   follows a caption carries the legend on (Mishra 2014 p24, a legend's second page).

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use regex::Regex;

use crate::paragraphs_sections::{BlockView, Classified, is_caption_text};

/// A back section's title is short: an appendix's title may carry a few words ('Appendix A Instructions for the
/// Eye-Tracking Setup a)').
pub const BACK_TITLE_MAX_WORDS: usize = 16;
/// A running head is short, and said again on this many pages; it may carry a year (• APRIL 2020), and no entry is
/// printed on three pages.
pub const RUNNING_MAX_WORDS: u32 = 12;
pub const RUNNING_MIN_PAGES: usize = 3;
/// A legend's continuation is a row of this many words at least.
pub const LEGEND_MIN_WORDS: u32 = 4;

static YEAR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(1[89]\d\d|20[0-3]\d)[a-z]?\b|\bin\s+press\b|\bforthcoming\b|\bn\.\s?d\.")
        .expect("year pattern")
});

/// How an entry opens: its number ('[12]', '12. Smith'), or an author ('Smith, J.', 'Meyer, DE.,', 'Smith, John',
/// 'Smith JA,').
static ENTRY_START_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(\[\d{1,3}\]|\d{1,3}\.?\s+\p{Lu}|\*?\p{Lu}[\p{L}'’\-]+,\s+(\p{Lu}{1,3}\.?[,;.\s]|\p{Lu}\p{Ll}+)|\*?\p{Lu}[\p{L}'’\-]+\s+\p{Lu}{1,3}[,.])")
        .expect("entry start pattern")
});

/// A row reads as a reference entry or a piece of one: it has a year, or opens like an entry.
pub fn entry_like(t: &str) -> bool {
    YEAR_RE.is_match(t) || ENTRY_START_RE.is_match(t)
}

static BACK_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*(appendix(\s+[A-Z0-9]{1,3}\b.*)?|appendices|supplementary\s+(material|materials|information|data|figures|tables)|supporting\s+information|characteristics\s+of\s+(included\s+|excluded\s+|ongoing\s+)?studies.*|data\s+and\s+analyses|what['’]?s\s+new|history|contributions\s+of\s+authors|declarations\s+of\s+interest|sources\s+of\s+support|differences\s+between\s+protocol\s+and\s+review|index\s+terms|(author\s+)?biograph(y|ies)|about\s+the\s+authors?)\s*$",
    )
    .expect("back title pattern")
});

/// A section's number and the title after it ('8 History').
static NUMBERED_TITLE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{1,2}\.?\s+(\p{Lu}.*)$").expect("numbered title pattern"));

/// Letter-spaced capitals read as one word: 'C H A R A C T E R I S T I C S O F' → 'CHARACTERISTICSOF'; nothing
/// else changes.
fn despaced(t: &str) -> String {
    let pieces: Vec<&str> = t.split_whitespace().collect();
    let single = pieces.iter().filter(|p| p.chars().count() == 1).count();
    if pieces.len() >= 6 && single * 10 >= pieces.len() * 8 {
        pieces.concat()
    } else {
        t.to_string()
    }
}

/// The despaced Cochrane titles: 'CHARACTERISTICSOFSTUDIES', 'DATAANDANALYSES', …
const SPACED_BACK_TITLES: [&str; 8] = [
    "characteristicsofstudies",
    "dataandanalyses",
    "appendices",
    "whatsnew",
    "history",
    "contributionsofauthors",
    "declarationsofinterest",
    "sourcesofsupport",
];

/// `t`, read inside a reference list, is a back section's title the heading pass did not take: the list ends there.
pub fn ends_reference_list(t: &str, word_count: u32) -> bool {
    let t = t.trim();
    if entry_like(t) && !t.to_ascii_lowercase().starts_with("appendix") {
        // a number opens an entry too, but no entry is such a title alone
        return !YEAR_RE.is_match(t)
            && (word_count as usize) <= BACK_TITLE_MAX_WORDS
            && NUMBERED_TITLE_RE
                .captures(t)
                .is_some_and(|c| BACK_TITLE_RE.is_match(&c[1]));
    }
    let flat: String = despaced(t)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect();
    if t.split_whitespace().count() >= 6
        && SPACED_BACK_TITLES.iter().any(|k| flat.starts_with(k))
        && despaced(t) != t
    {
        return true;
    }
    (word_count as usize) <= BACK_TITLE_MAX_WORDS && BACK_TITLE_RE.is_match(t)
}

static BIOGRAPHY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(received\s+(the|his|her)\s+([bm]\.?\s?[se]\.?|b\.?\s?sc|m\.?\s?sc|m\.?\s?eng|ph\.?\s?d|bachelor|master|doctor|diploma)|is\s+currently\s+(a|an|the|with|pursuing|working)|(he|she)\s+is\s+(a|an|currently|now|the)\s|research\s+interests\s+(include|are|lie)|was\s+born\s+in|\((student\s+|senior\s+|life\s+)?(member|fellow),?\s+ieee\)|^(dr|prof)\.?\s+[\p{L}\-]+\s+is\s+(a|an|the|currently)\s|\bis\s+an?\s+(senior\s+|associate\s+|assistant\s+|full\s+)?(fellow|professor|lecturer|reader)\s+(of|at|in|with)\b|\bholds\s+(an?\s+)?(b\.?\s?sc|m\.?\s?sc|ph\.?\s?d|ma|ms|bs|master|bachelor|doctor)|\bis\s+an?\s+ph\.?\s?d\.?\s+(candidate|student))",
    )
    .expect("biography pattern")
});

/// Back matter set after the entries: the publisher's and licence notes, the declarations, how to cite.
static BACK_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*(publisher['’]?s\s+note|ready\s+to\s+submit\s+your\s+research|submit\s+your\s+(next\s+)?manuscript|springer\s+nature\s+remains\s+neutral|psychopen\s+gold|open\s+access\s+this\s+article|this\s+(article|work)\s+is\s+(licensed|an\s+open[\s-]access|distributed)|(conflicts?\s+of\s+interest|competing\s+interests?|declaration\s+of\s+competing\s+interests?|funding|author\s+contributions?|data\s+availability|ethics\s+(approval|statement)|acknowledge?ments?|consent\s+(to|for)\s+\w+)(\s+statement)?\s*[:.]|how\s+to\s+cite|corresponding\s+author|correspondence\s*(:|to\b)|e-?mail\s*:|(received|accepted|published)\s*:?\s*\d|©)",
    )
    .expect("back note pattern")
});

/// The publisher's and licence notes as the PDFs open them: MDPI's 'Disclaimer/Publisher's Note:' and 'c 2018 by the
/// authors. Licensee MDPI' (© read as 'c'), Frontiers' 'Copyright © 2022 Li, … This is an open-access article',
/// Springer's chapter licence, a licence sentence carried on to the next column, 'The other author declares …'. Each
/// opens the row: an entry for a licence page ('Creative Commons. (2017). About the licenses.') opens otherwise.
static LICENCE_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\W*((disclaimer\s*/\s*)?publisher['’]?s\s+note|(copyright\s*)?(©|\(c\)|c)\s*(19|20)\d\d\b.{0,160}(open[\s-]access|licensee|creative\s+commons|distributed\s+under)|open\s+access\s+this\s+(article|chapter|book)\s+is\s+licensed|the\s+images\s+or\s+other\s+third\s+party\s+material|distributed\s+under\s+the\s+terms\s+of\s+the\s+creative\s+commons|the\s+(other\s+|remaining\s+)?authors?\s+declares?\b)",
    )
    .expect("licence note pattern")
});

/// The list's own note: 'References marked with an asterisk indicate studies included in the meta-analysis.'
static LIST_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(references?\s+(marked|preceded|indicated)\s+(with|by)|(marked|indicated)\s+with\s+an?\s+asterisk|asterisks?\s+(indicate|denote|mark)|indicates\s+the\s+major\s+publication)",
    )
    .expect("list note pattern")
});

static TABLE_NOTE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\W*((?i:notes?)\s*[.:]|\*{1,3}\s*(?i:p)\s*[<=>≤]|(?i:abbreviations?)\s*:)")
        .expect("table note pattern")
});

/// An author list printed after the entries ('Tim Whitfield 1 · Thorsten Barnhofer 2 · Rebecca Acabchuk 3 · …').
static AUTHOR_LIST_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\p{Lu}[\p{L}'’\-]+\s+){1,3}\d{1,2}(,\d{1,2})*\s*[·•|]")
        .expect("author list pattern")
});

/// A sentence that ends and the next that opens: 'shield ongoing internal processes. These', '… experiments [40]. Both',
/// '… study). The' (a year in parentheses does not count: '(2019). Title' opens every APA entry). An entry has one or two
/// ('… in reading. Vision Research'), prose many.
static SENTENCE_BREAK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\p{Ll}{3,}|\p{Ll}\)|\])[.!?]\s+\p{Lu}\p{Ll}").expect("sentence break pattern")
});

/// Prose in a reference list (box text, a legend without its label: Green 2012 p16, Dux 2009 p24): a long row that
/// does not open like an entry and holds PROSE_MIN_SENTENCES sentence breaks.
pub const PROSE_MIN_WORDS: u32 = 40;
pub const PROSE_MIN_SENTENCES: usize = 3;

pub fn reads_as_prose(t: &str, word_count: u32) -> bool {
    word_count >= PROSE_MIN_WORDS
        && !ENTRY_START_RE.is_match(t)
        && SENTENCE_BREAK_RE.find_iter(t).count() >= PROSE_MIN_SENTENCES
}

/// The role a reference row takes when it is not an entry, or None.
pub fn reference_row_role(t: &str, word_count: u32) -> Option<&'static str> {
    let t = t.trim();
    if is_caption_text(t, word_count) {
        return Some("caption");
    }
    if BIOGRAPHY_RE.is_match(t) {
        return Some("front-matter");
    }
    if BACK_NOTE_RE.is_match(t)
        || LICENCE_NOTE_RE.is_match(t)
        || (LIST_NOTE_RE.is_match(t) && !YEAR_RE.is_match(t))
        || AUTHOR_LIST_RE.find_iter(t).count() >= 3
    {
        return Some("front-matter");
    }
    // a table note cites years: only an entry's opening sets it apart
    if TABLE_NOTE_RE.is_match(t)
        && !ENTRY_START_RE.is_match(t.trim_start_matches(|c: char| !c.is_alphanumeric()))
    {
        return Some("table-note");
    }
    None
}

/// A row's text with its digits masked and spacing and case set aside: a running head said again on each page.
fn running_key(t: &str) -> String {
    t.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| {
            if c.is_ascii_digit() {
                '0'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

/// The reference rows that are not entries take their own role. Returns how many changed.
pub fn refine_reference_rows(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let mut pages: HashMap<String, BTreeSet<u32>> = HashMap::new();
    for b in blocks.iter().filter(|b| b.word_count <= RUNNING_MAX_WORDS) {
        pages.entry(running_key(b.text)).or_default().insert(b.page);
    }
    let mut changed = 0;
    for (b, c) in blocks.iter().zip(out.iter_mut()) {
        if !matches!(c.role, "reference" | "reference-cont") {
            continue;
        }
        let role = reference_row_role(b.text, b.word_count).or_else(|| {
            let running = b.word_count <= RUNNING_MAX_WORDS
                && pages
                    .get(&running_key(b.text))
                    .is_some_and(|p| p.len() >= RUNNING_MIN_PAGES);
            running.then_some("margin")
        });
        if let Some(role) = role {
            c.role = role;
            changed += 1;
        }
    }
    changed
}

/// After the label captions took their descriptions: a reference row that is not an entry, of LEGEND_MIN_WORDS
/// words or more, right after a caption (margin text, folios and fragments in between pass) carries the legend on, on
/// the same page or the next (Mishra 2014 p24, Anguera 2013 p17). Returns how many changed.
pub fn reference_legend_runs(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let mut changed = 0;
    let mut last: Option<usize> = None; // the last row that is not margin text, a folio or a fragment
    for i in 0..out.len() {
        if matches!(out[i].role, "margin" | "folio" | "fragment" | "footnote") {
            continue;
        }
        let after_caption =
            last.is_some_and(|k| out[k].role == "caption" && blocks[i].page <= blocks[k].page + 1);
        if matches!(out[i].role, "reference" | "reference-cont")
            && after_caption
            && blocks[i].word_count >= LEGEND_MIN_WORDS
            && !entry_like(blocks[i].text)
        {
            out[i].role = "caption";
            changed += 1;
        }
        last = Some(i);
    }
    changed
}

/// A row that is certainly an entry: it opens like one and has a year.
pub fn strong_entry(t: &str) -> bool {
    ENTRY_START_RE.is_match(t) && YEAR_RE.is_match(t)
}

/// A row that opens like an entry, with or without its year ('9 Kerber KA, Burke JF, … Use of', cut at a column's
/// foot).
pub fn opens_like_entry(t: &str) -> bool {
    ENTRY_START_RE.is_match(t)
}

/// On the page where a back section's title ended the list, rows after it that are certainly entries are the other
/// column's entries read after the title (Zhao 2016 p11: 'APPENDIX A' below the left column, then the right column's
/// 'Thorell …' to 'Zhao …'): they stay `reference`, up to the next heading, even where a label caption took one
/// as its description. Returns how many.
pub fn entries_after_back_title(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let mut changed = 0;
    let mut page: Option<u32> = None; // the page of a back title that ended a list
    let mut last_reference = false; // the last content row before was a reference
    for i in 0..out.len() {
        let b = &blocks[i];
        if out[i].role == "heading" {
            page = (last_reference && ends_reference_list(b.text, b.word_count)).then_some(b.page);
            last_reference = false;
            continue;
        }
        if page == Some(b.page)
            && matches!(out[i].role, "body" | "fragment" | "list" | "caption")
            && strong_entry(b.text)
        {
            out[i].role = "reference";
            changed += 1;
        }
        if !matches!(out[i].role, "margin" | "folio" | "fragment" | "footnote") {
            last_reference = matches!(out[i].role, "reference" | "reference-cont");
        }
    }
    changed
}

/// Last: a reference row that reads as prose is body (box text, a legend whose label is not in the text layer).
/// After the legend runs, so that a legend after its label stays a caption. Returns how many.
pub fn reference_prose(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let mut changed = 0;
    for (b, c) in blocks.iter().zip(out.iter_mut()) {
        if matches!(c.role, "reference" | "reference-cont")
            && reads_as_prose(b.text.trim(), b.word_count)
        {
            c.role = "body";
            changed += 1;
        }
    }
    changed
}

static SUPPLEMENTARY_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(supplementa(ry|l)|suppl\.)\s+(figure|fig\.?|table)\s*S?\d+[a-z]?\W*$")
        .expect("supplementary label pattern")
});

/// A supplementary figure's or table's label alone ('SUPPLEMENTARY FIGURE 1', Frontiers) heads a description of
/// several rows on a page of supplementary material (Chen 2023 p10: up to five): the body and fragment rows after it
/// are its caption, up to the next caption label or heading. Returns how many.
pub fn supplementary_runs(blocks: &[BlockView<'_>], out: &mut [Classified]) -> usize {
    let mut changed = 0;
    let mut open: Option<u32> = None; // the page of the open supplementary label
    for i in 0..out.len() {
        let b = &blocks[i];
        if out[i].role == "heading"
            || (out[i].role == "caption" && is_caption_text(b.text, b.word_count))
        {
            open = (out[i].role == "caption" && SUPPLEMENTARY_LABEL_RE.is_match(b.text.trim()))
                .then_some(b.page);
            continue;
        }
        if open.is_some_and(|p| b.page == p) && matches!(out[i].role, "body" | "fragment") {
            out[i].role = "caption";
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
#[path = "paragraphs_reftail_tests.rs"]
mod tests;
