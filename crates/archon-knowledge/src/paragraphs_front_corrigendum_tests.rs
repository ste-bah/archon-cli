//! Chang 2012's page 1, a one-page corrigendum, and the cases around it. A line of authors' names is no
//! heading, whether its affiliation marks are joined to the names or set apart; the running text of a document
//! with no heading and no abstract is body, and its notes stay front matter.

use super::super::test_support::*;
use crate::paragraphs_sections::{BlockView, classify_document};

type Row = (&'static str, &'static str, [f32; 4], f32);

/// Chang 2012's page 1 as v1.1 stores it: the sidecar's block type, the text (joined marks), the box, and the
/// size relative to the document's body (7.47 pt: `build-paragraphs`' character-weighted median of its Text blocks).
const CHANG_2012_P1: [Row; 13] = [
    (
        "Text",
        "brain research 1470 (2012) 159",
        [220.48, 36.74, 379.06, 40.6],
        0.933,
    ),
    (
        "SectionHeader",
        "Available online at www.sciencedirect.com",
        [216.77, 66.93, 385.68, 76.52],
        1.205,
    ),
    (
        "Text",
        "www.elsevier.com/locate/brainres",
        [241.66, 126.53, 360.8, 135.05],
        1.071,
    ),
    (
        "SectionHeader",
        "Corrigendum",
        [51.87, 162.47, 131.77, 174.8],
        1.601,
    ),
    (
        "SectionHeader",
        "Corrigendum to ‘‘The effects of acute exercise on cognitive performance: A meta-analytic review’’",
        [51.87, 187.3, 524.11, 225.61],
        2.134,
    ),
    (
        "SectionHeader",
        "[Brain Res. 1453 (2012) 87–101]",
        [51.87, 231.12, 298.94, 247.55],
        2.134,
    ),
    (
        "SectionHeader",
        "Y.K. Chang1, J.D. Labban, J.I. Gapin2, J.L. Etniern",
        [51.87, 258.85, 337.32, 273.39],
        1.566,
    ),
    (
        "Text",
        "Department of Kinesiology, University of North Carolina at Greensboro, Greensboro, NC, USA",
        [51.87, 282.1, 387.0, 290.22],
        1.067,
    ),
    (
        "Text",
        "The authors regret an error which was found on page 91, Section 2.7.2, in the last sentence. It should read, ‘‘There was a significant difference in effect size relative to the age of the sample with larger positive effects observed for high school, adult, and older adult samples and a smaller (but still significantly different from zero) effect observed for young adult samples’’.",
        [51.87, 325.58, 548.06, 356.71],
        1.067,
    ),
    (
        "Text",
        "DOI of original article: http://dx.doi.org/10.1016/j.brainres.2012.02.068",
        [63.78, 648.9, 335.19, 657.12],
        1.067,
    ),
    ("Text", "n", [59.36, 658.8, 62.41, 661.83], 0.0),
    (
        "Text",
        "Correspondence to: P.O. Box 6170, Department of Kinesiology, University of North Carolina at Greensboro, Greensboro, NC 27402-6170, USA. Fax: þ1 336 334 3070, þ1 336 334 3037. E-mail address: JLEtnier@example.com (J.L. Etnier). 1 Present address: Graduate Institute of Coaching Science, National Taiwan Sport University, No. 250, Wenhua 1st Rd., Guishan Shiang, Taoyuan County 333, Taiwan, ROC. 2 Present address: Department of Kinesiology and Health Education, Southern Illinois University Edwardsville, Edwardsville, IL 62026, USA.",
        [51.87, 659.26, 523.61, 726.72],
        0.997,
    ),
    (
        "Text",
        "0006-8993/$ - see front matter & 2012 Elsevier B.V. All rights reserved. http://dx.doi.org/10.1016/j.brainres.2012.06.039",
        [51.87, 736.48, 307.17, 753.65],
        1.0,
    ),
];

/// The page's roles: its furniture, title and author line, the affiliation, the DOI line, the correspondence note and
/// the copyright line front matter, the corrigendum's sentence body, Elsevier's 'n' mark at the edge margin text.
const CHANG_2012_P1_ROLES: [&str; 13] = [
    "front-matter",
    "front-matter",
    "front-matter",
    "front-matter",
    "front-matter",
    "front-matter",
    "front-matter",
    "front-matter",
    "body",
    "front-matter",
    "margin",
    "front-matter",
    "front-matter",
];

/// Roles and section paths of rows on page 1.
fn classify(rows: &[Row]) -> (Vec<&'static str>, Vec<String>) {
    let views: Vec<BlockView<'_>> = rows
        .iter()
        .map(|(bt, text, bbox, rel)| BlockView {
            page: 1,
            block_type: bt,
            text,
            bbox: *bbox,
            word_count: text.split_whitespace().count() as u32,
            rel_size: *rel,
        })
        .collect();
    classify_document(&views)
        .into_iter()
        .map(|c| (c.role, c.section_path))
        .unzip()
}

#[test]
fn chang_2012_s_author_line_is_front_matter_and_its_sentence_body() {
    // v1.1: the author line a heading, the five rows under it body, every path the author line
    let (roles, paths) = classify(&CHANG_2012_P1);
    assert_eq!(roles, CHANG_2012_P1_ROLES);
    assert!(paths.iter().all(String::is_empty), "{paths:?}");
}

#[test]
fn the_author_line_reads_alike_with_its_marks_set_apart() {
    // v1's text of the line (13 words, refused by the 12-word cap alone): the same roles
    let mut rows = CHANG_2012_P1;
    rows[6].1 = "Y.K. Chang 1 , J.D. Labban, J.I. Gapin 2 , J.L. Etnier n";
    assert_eq!(classify(&rows).0, CHANG_2012_P1_ROLES);
}

#[test]
fn an_editorial_without_heading_or_abstract_has_its_text_on_page_one() {
    // two pages, no heading and no abstract: the author line (letter marks joined) and the notes are front matter,
    // the first page's paragraph and the second page body
    let r = run(&[
        row(1, "SectionHeader", "Editorial"),
        row(1, "SectionHeader", "A. Smitha, B. Jonesb"),
        row(
            1,
            "Text",
            "School of Psychology, University of Leeds, Woodhouse Lane, Leeds LS2 9JT, West Yorkshire, United Kingdom",
        ),
        row(1, "Text", &words("This issue brings together", 45)),
        row(
            1,
            "Text",
            "Corresponding author. E-mail address: a.smith@example.org (A. Smith).",
        ),
        row(2, "Text", &words("The second paper", 60)),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "front-matter",
            "body",
            "front-matter",
            "body"
        ]
    );
}

#[test]
fn an_author_line_another_rule_took_is_unchanged() {
    // a paper whose headings the sidecar found: the author line is no heading candidate and front matter by its
    // position; IEEE's line with 'Member, IEEE' is refused by the publisher rule; the text after the abstract is body
    let r = run(&[
        row(1, "Text", "Webcam gaze in the browser"),
        row(
            1,
            "Text",
            "Y.K. Chang1, J.D. Labban, J.I. Gapin2, J.L. Etniern",
        ),
        row(1, "Heading1", "Abstract"),
        row(1, "Text", &words("Browser-based gaze trackers are", 90)),
        row(1, "Heading1", "1 Introduction"),
        row(1, "Text", &words("Webcams are", 60)),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "heading",
            "abstract",
            "heading",
            "body"
        ]
    );
    let r = run(&[
        row(
            1,
            "SectionHeader",
            "John Smith, Member, IEEE, and Jane Doe, Fellow, IEEE",
        ),
        row(
            1,
            "Text",
            &words(
                "Department of Electrical Engineering, Stanford University",
                14,
            ),
        ),
        row(1, "Text", &words("Abstract— Eye tracking", 120)),
        row(1, "SectionHeader", "I. INTRODUCTION"),
        row(1, "Text", &words("Eye trackers are", 80)),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "abstract",
            "heading",
            "body"
        ]
    );
}

#[test]
fn the_first_page_of_a_paper_with_headings_stays_front_matter_before_them() {
    // no abstract, the first heading on page 2: the position rule keeps page 1's paragraph front matter (the new rule
    // reads only a document with no heading and no abstract anywhere)
    let r = run(&[
        row(1, "Text", "Reading in the dark"),
        row(1, "Text", &words("We report a study of reading", 40)),
        row(2, "Heading1", "Method"),
        row(2, "Text", &words("Participants were", 60)),
    ]);
    assert_eq!(r, ["front-matter", "front-matter", "heading", "body"]);
}
