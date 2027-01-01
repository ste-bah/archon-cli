//! Role and section-path classification for the paragraph layer.
//!
//! Pure functions over the block sequence of one document in reading order. Nothing here
//! touches the store; `paragraphs::compute_rows` feeds it and writes the result.
//!
//! Roles (`ROLES`): `heading`, `abstract`, `body`, `list`, `caption`, `reference`, `reference-label`, `reference-cont`,
//! `front-matter`, `folio`, `margin`, `fragment`, `equation`, `footnote`, `table-note`, `figure-text` (text set inside
//! a figure: axis labels, legends, flowchart boxes, and code or algorithm lines; the sidecar's
//! `FigureText` blocks), `table-text` (text of a table the extraction did not take: the sidecar's `TableText` blocks,
//! a role of its own). A `reference-cont` row is
//! the tail of the reference entry before it, set apart by a column or page break (the native sidecar's
//! `ReferenceCont` blocks); every other reference row is one entry with its number. Section paths are built from headings:
//! numbered headings take their depth from the dotted number, unnumbered ones are level 1
//! when set in capitals (journal styles print "I NTRODUCTION" as spaced small caps) and
//! level 2 otherwise; paths are capped at three levels. A document from the native sidecar that
//! carries `Heading<n>` / `RunIn<n>:<chars>` blocks has its headings and levels decided
//! there (the PDF's outline, the numbering, the paper's heading styles): those are taken as set.
//!
//! The rule families are sibling modules, re-exported here: heading text
//! (`paragraphs_sections_titles`), heading levels (`paragraphs_sections_headings`), captions
//! (`paragraphs_sections_captions`) and table notes (`paragraphs_sections_table_notes`).

use crate::paragraphs_front as front;
use crate::paragraphs_reflist as reflist;
use crate::paragraphs_reftail as reftail;

pub use crate::paragraphs_sections_captions::{
    CAPTION_CONTINUATION_GAP, extend_captions_across_columns, extend_label_captions,
    is_bare_caption_label, is_caption_text,
};
pub use crate::paragraphs_sections_headings::{
    HEADING_CHAIN, MIN_BODY_WORDS_AFTER_HEADING, MIN_HEADING_REL_SIZE, RUNNING_HEAD_PAGES,
    heading_levels, is_text_type, run_in_heading, run_in_title, sidecar_heading_level,
    too_small_for_heading,
};
pub use crate::paragraphs_sections_table_notes::{
    NOTE_MAX_WORDS, TABLE_NOTE_REACH, is_legend_entry, is_marker_only, is_table_note_start,
    mark_table_notes,
};
pub use crate::paragraphs_sections_titles::{
    is_abstract_heading, is_all_caps, is_canonical_section_title, is_reference_heading,
    is_spaced_small_caps, is_structured_abstract_lead, looks_like_title, normalize_heading,
    numbered_depth, text_heading_level,
};

use crate::paragraphs_sections_captions::continues_caption;
use crate::paragraphs_sections_titles::is_summary_heading;

/// One block as the classifier sees it.
#[derive(Clone, Debug)]
pub struct BlockView<'a> {
    pub page: u32,
    pub block_type: &'a str,
    pub text: &'a str,
    pub bbox: [f32; 4],
    pub word_count: u32,
    /// Block font size ÷ the document's body size; 0.0 when unknown.
    pub rel_size: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classified {
    pub role: &'static str,
    pub section_path: String,
    /// Heading level when the block is a heading (1..=3; 1..=6 from the native sidecar), else 0.
    pub level: u8,
}

/// Every role the builder gives: `compute_rows` refuses a row whose role is not
/// here; a role the builder emits but this list omits stops the build.
pub const ROLES: [&str; 17] = [
    "heading",
    "abstract",
    "body",
    "list",
    "caption",
    "table-note",
    "footnote",
    "equation",
    "reference",
    "reference-label",
    "reference-cont",
    "front-matter",
    "folio",
    "margin",
    "fragment",
    "figure-text",
    "table-text",
];

/// The first row whose role is not in `ROLES`, if any.
pub fn first_unlisted_role(out: &[Classified]) -> Option<usize> {
    out.iter().position(|c| !ROLES.contains(&c.role))
}

/// An abstract that is still open this many pages after its heading has no closing
/// heading in the text layer; the paragraphs are body, not abstract.
pub const ABSTRACT_MAX_PAGE_SPAN: u32 = 1;

pub fn is_reference_label(t: &str) -> bool {
    let t = t.trim();
    t.len() <= 6
        && t.starts_with('[')
        && t.ends_with(']')
        && t[1..t.len() - 1].chars().all(|c| c.is_ascii_digit())
}

pub fn is_folio(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && t.len() <= 4 && t.chars().all(|c| c.is_ascii_digit())
}

/// Page-edge stamps and rotated margin text: at the very left edge, or narrower than tall.
pub fn is_margin(bbox: [f32; 4], word_count: u32) -> bool {
    let w = bbox[2] - bbox[0];
    let h = bbox[3] - bbox[1];
    bbox[0] < 20.0 || w < 15.0 || (w < h && word_count <= 12)
}

/// Classify every block of a document, in reading order. Headings open sections; the
/// abstract and reference sections re-label the paragraphs under them; material on the first
/// content page before the abstract or the first heading is front matter. The first content page
/// is page 1 unless the native sidecar marked a cover sheet or contents pages before it;
/// the abstract's notes and end are then set by `paragraphs_front`, the running text of a
/// document with no heading and no abstract, and the notes printed elsewhere, last, by
/// `paragraphs_front::notes_outside_flow`.
pub fn classify_document(blocks: &[BlockView<'_>]) -> Vec<Classified> {
    let mut out = Vec::with_capacity(blocks.len());
    let (first_page, second_page) = front::content_pages(blocks);
    let mut stack: Vec<(u8, String)> = Vec::new(); // (level, title)
    let mut in_abstract = false;
    let mut abstract_page = 0u32;
    let mut in_references = false;
    let mut seen_heading_or_abstract = false;
    // abstract text has been read; a section title ('Introduction', '2 Method') has been read
    let (mut abstract_found, mut sections_begun) = (false, false);
    let mut abstract_labels: Vec<String> = Vec::new(); // the abstract's labels read as headings
    let mut abstract_text_in_run = false; // text read under the abstract's heading
    let mut text_on_first_page = false; // a row of four words or more read on the first content page

    let levels = heading_levels(blocks);
    for (i, b) in blocks.iter().enumerate() {
        let t = b.text.trim();
        let control_only = !t.is_empty() && t.chars().all(|c| c.is_control() || c.is_whitespace());
        // a label's description is never a heading: keep it off the section stack
        let continues_label = i > 0
            && out.last().is_some_and(|c: &Classified| c.role == "caption")
            && is_bare_caption_label(blocks[i - 1].text)
            && continues_caption(
                &blocks[i - 1],
                b,
                blocks[i - 1].bbox[3] - blocks[i - 1].bbox[1],
            );
        let heading_level = if continues_label { None } else { levels[i] };
        // a back section's title the heading pass missed ends the reference list
        let heading_level = heading_level.or_else(|| {
            (in_references && reftail::ends_reference_list(t, b.word_count)).then_some(1)
        });
        if in_abstract && b.page > abstract_page + ABSTRACT_MAX_PAGE_SPAN {
            in_abstract = false;
        }

        // a section name opening the paper's first page, before any text, with a short row after it, is the
        // journal's article-type label ('METHODS', Frontiers: Bott 2017), not a section
        let type_label = heading_level.is_some()
            && b.page == first_page
            && !text_on_first_page
            && front::is_section_title(t)
            && !t.chars().any(char::is_lowercase)
            && !is_abstract_heading(t)
            && blocks
                .get(i + 1)
                .is_some_and(|n| n.word_count < front::SIZE_PARAGRAPH_WORDS);
        if type_label {
            out.push(Classified {
                role: "front-matter",
                section_path: String::new(),
                level: 0,
            });
            continue;
        }
        if let Some(level) = heading_level {
            let title = normalize_heading(t);
            // 'Summary' opens the abstract only on the first two content pages (Vidal 2013 p5: the paper's summary),
            // and the heading is set as one, capitalised: not a flow diagram's 'abstract' (Ferreira 2023 p13)
            // a structured abstract's label set as a heading ('Background', 'Search methods', Cochrane) keeps the
            // abstract open when it follows the abstract's heading or another label, once per label: a
            // 'Background' after the abstract's text, or a second one, is the paper's (BMC)
            let label = front::abstract_label_key(t).filter(|k| {
                in_abstract
                    && (!abstract_labels.is_empty() || !abstract_text_in_run)
                    && !abstract_labels.contains(k)
            });
            // a sidebar's note set as a heading inside the abstract ('Funding information', Wiley: D'Mello 2021)
            // does not close it
            let sidebar_note = in_abstract
                && abstract_text_in_run
                && front::abstract_note(t, b.word_count).is_some();
            if let Some(key) = label {
                abstract_labels.push(key);
            } else if sidebar_note {
            } else {
                in_abstract = is_abstract_heading(t)
                    && (b.page <= second_page || !is_summary_heading(t))
                    && t.trim_start_matches(|c: char| !c.is_alphabetic())
                        .starts_with(char::is_uppercase);
                abstract_page = b.page;
                abstract_labels.clear();
                abstract_text_in_run = false;
                sections_begun |= front::is_section_title(t);
            }
            in_references = is_reference_heading(t);
            seen_heading_or_abstract = true;
            while stack.last().is_some_and(|(l, _)| *l >= level) {
                stack.pop();
            }
            stack.push((level, title));
            let path = stack
                .iter()
                .map(|(_, s)| s.as_str())
                .collect::<Vec<_>>()
                .join(" > ");
            out.push(Classified {
                role: "heading",
                section_path: path,
                level,
            });
            continue;
        }

        // a paragraph that opens with a run-in heading opens that section and stays a
        // paragraph, with the role its position gives it (body, abstract, reference, …)
        if let Some((level, chars)) = run_in_heading(b.block_type) {
            let title = run_in_title(t, chars);
            if !title.is_empty() {
                while stack.last().is_some_and(|(l, _)| *l >= level) {
                    stack.pop();
                }
                stack.push((level, title));
            }
        }
        let path = stack
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join(" > ");
        // on the first two content pages (after a cover, or a title page: Astor 2025 p2), until abstract text or
        // the paper's sections have been read: a journal's sidebar heading ('Conflict of interest:', einstein)
        // does not stop it, and a mark before the word ('❚ ABSTRACT') is passed over
        // ('Abstract' as a word: not 'Abstracts | DGHNOKHC …', Taeger 2022); a block that is the label alone,
        // letter-spaced or not ('A B S T R A C T', Elsevier), opens the abstract and is front matter itself
        let lead = t.trim_start_matches(|c: char| !c.is_alphanumeric());
        let label_only = is_abstract_heading(t);
        // the word itself ('Abstract— While …') on the first content page counts after the introduction's heading
        // too (Akgül 2026: the left column's abstract read after the right column's 'I. INTRODUCTION'), and a
        // label of its own after an abstract opens the second one (Chaves 2020: 'R É S U M É')
        let word_lead = ["Abstract", "ABSTRACT", "Summary", "SUMMARY"]
            .iter()
            .any(|w| {
                lead.strip_prefix(w)
                    .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphabetic() || c == '-'))
            });
        let abstract_lead = (first_page..=second_page).contains(&b.page)
            && b.block_type != "FrontMatter"
            && (!abstract_found || label_only)
            && (!sections_begun || (word_lead && b.page == first_page && !abstract_found))
            && (word_lead || label_only || is_structured_abstract_lead(lead));
        if abstract_lead {
            in_abstract = true;
            abstract_page = b.page;
            seen_heading_or_abstract = true;
        }
        let role: &'static str = if control_only || t.is_empty() {
            "fragment"
        } else if abstract_lead && label_only {
            "front-matter"
        } else if b.block_type == "Equation" {
            // A display equation (LaTeX from the Marker route) is its own role wherever
            // it sits: never a fragment for being short, never front-matter or reference by
            // position (— the role used to exist only in the test-only first_pass_role).
            "equation"
        } else if b.block_type == "Footnote" {
            // A footnote is a footnote wherever it sits: at the foot of a page after the
            // abstract, in a reference section, or on page 1 before the first heading.
            "footnote"
        } else if b.block_type == "FrontMatter" {
            "front-matter"
        } else if b.block_type == "Abstract" {
            // an unlabelled abstract the sidecar told apart from the body by its face; the paragraphs
            // after it are the paper's
            seen_heading_or_abstract = true;
            "abstract"
        } else if b.block_type == "Caption" {
            "caption"
        } else if b.block_type == "FigureText" {
            // text the sidecar found inside a figure's box (not prose): a figure's own text, out of the body
            "figure-text"
        } else if b.block_type == "TableText" {
            // text of a table the extraction did not take, wherever it sits, as `figure-text` is:
            // out of the body, never a folio, margin, fragment or reference by position; its own role so that the
            // annotation and study-card passes read it
            "table-text"
        } else if b.block_type == "ListItem" {
            if in_references { "reference" } else { "list" }
        } else if is_folio(t) {
            "folio"
        } else if is_reference_label(t) {
            "reference-label"
        } else if is_margin(b.bbox, b.word_count) {
            "margin"
        } else if !in_references && is_caption_text(t, b.word_count) {
            "caption"
        } else if in_references {
            // an entry's tail after a column or page break is `reference-cont` (outside a reference
            // list, or when it is a folio or margin text, such a block is read like any text block)
            if b.block_type == "ReferenceCont" {
                "reference-cont"
            } else {
                "reference"
            }
        } else if in_abstract {
            "abstract"
        } else if b.page == first_page && !seen_heading_or_abstract {
            "front-matter"
        } else if b.word_count < 4 {
            "fragment"
        } else {
            "body"
        };
        abstract_found |= role == "abstract" && b.word_count >= front::SIZE_PARAGRAPH_WORDS;
        text_on_first_page |= b.page == first_page && b.word_count >= 4;
        abstract_text_in_run |= role == "abstract";
        // a lead read after the paper's sections began is its block alone (Akgül 2026): the rows after it are the
        // other column's
        if abstract_lead && sections_begun && !label_only {
            in_abstract = false;
        }
        out.push(Classified {
            role,
            section_path: path,
            level: 0,
        });
    }
    front::refine_abstract(blocks, &mut out, first_page);
    front::find_unlabelled_abstract(blocks, &mut out, first_page, second_page);
    front::abstract_beside_introduction(blocks, &mut out);
    front::first_page_keywords(blocks, &mut out, first_page);
    front::cap_long_abstract(blocks, &mut out);
    // no heading and no abstract anywhere (a corrigendum): the first page's running text is body
    front::text_without_opening(blocks, &mut out, first_page);
    reftail::refine_reference_rows(blocks, &mut out);
    extend_label_captions(blocks, &mut out);
    reftail::reference_legend_runs(blocks, &mut out);
    reftail::entries_after_back_title(blocks, &mut out);
    reftail::reference_prose(blocks, &mut out);
    reftail::supplementary_runs(blocks, &mut out);
    // a list read under no reference heading (none printed, or other sections read between)
    reflist::untitled_reference_runs(blocks, &mut out);
    // the list's pieces the run rule left as body (columns of entries in one block, short runs)
    reflist::list_continuations(blocks, &mut out);
    reflist::reference_labels(blocks, &mut out);
    // the paper's notes outside the first page's flow (dates, keywords, licences, citation notes …)
    front::notes_outside_flow(blocks, &mut out);
    out
}

#[cfg(test)]
#[path = "paragraphs_sections_test_support.rs"]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "paragraphs_sections_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "paragraphs_roles_tests.rs"]
mod roles_tests;
