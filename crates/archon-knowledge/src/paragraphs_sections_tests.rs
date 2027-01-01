//! Tests of `classify_document` over whole small documents: roles, section paths, equations, footnotes and
//! reference continuations.

use super::test_support::*;
use super::*;

#[test]
fn classify_a_small_document() {
    let blocks = vec![
        bv(
            1,
            "Text",
            "Journal of Testing 12(3) 2020",
            [72.0, 20.0, 300.0, 30.0],
        ),
        bv(
            1,
            "Text",
            "Abstract—We study things carefully and report them.",
            [72.0, 100.0, 300.0, 140.0],
        ),
        bv(1, "Text", "I NTRODUCTION", [72.0, 150.0, 150.0, 160.0]),
        bv(
            1,
            "Text",
            "Body paragraph one with enough words to be the body of the section it sits under.",
            [72.0, 170.0, 300.0, 200.0],
        ),
        bv(1, "Text", "2.1 Datasets", [72.0, 210.0, 150.0, 220.0]),
        bv(
            1,
            "Text",
            "Under datasets we describe the data in full sentences.",
            [72.0, 230.0, 300.0, 260.0],
        ),
        bv(1, "Text", "Head", [200.0, 270.0, 220.0, 280.0]),
        bv(1, "Text", "17", [300.0, 760.0, 310.0, 770.0]),
        bv(2, "SectionHeader", "R EFERENCES", [72.0, 20.0, 150.0, 30.0]),
        bv(2, "Text", "[1]", [72.0, 40.0, 82.0, 48.0]),
        bv(
            2,
            "Text",
            "Smith, J. A study of studies. Journal, 2019.",
            [90.0, 40.0, 300.0, 60.0],
        ),
    ];
    let c = classify_document(&blocks);
    let roles: Vec<&str> = c.iter().map(|x| x.role).collect();
    assert_eq!(
        roles,
        vec![
            "front-matter",
            "abstract",
            "heading",
            "body",
            "heading",
            "body",
            "fragment",
            "folio",
            "heading",
            "reference-label",
            "reference"
        ]
    );
    assert_eq!(c[3].section_path, "INTRODUCTION");
    assert_eq!(c[5].section_path, "INTRODUCTION > 2.1 Datasets");
    assert_eq!(
        c[10].section_path, "REFERENCES",
        "a level-1 heading replaces the stack"
    );
}

#[test]
fn reference_continuations_are_their_own_role_only_in_the_reference_list() {
    // the native sidecar sets an entry's tail after a column or page break apart as `ReferenceCont`
    let entry = "Sala, G., & Gobet, F. (2017). Does far transfer exist? Negative evidence from chess, music,";
    let blocks = vec![
        bv(9, "Heading1", "5 Discussion", [50.0, 40.0, 200.0, 52.0]),
        bv(
            9,
            "ReferenceCont",
            "a stray block the sidecar marked outside any reference list, read as text",
            [50.0, 60.0, 300.0, 90.0],
        ),
        bv(9, "Heading1", "References", [50.0, 100.0, 200.0, 112.0]),
        bv(9, "Text", entry, [50.0, 120.0, 300.0, 150.0]),
        bv(
            10,
            "ReferenceCont",
            "and working memory training. Current Directions, 26, 515–520.",
            [50.0, 40.0, 300.0, 60.0],
        ),
        bv(
            10,
            "Text",
            "[2] K. Youssef, “Title,” 2020.",
            [50.0, 70.0, 300.0, 80.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec![
            "heading",
            "body",
            "heading",
            "reference",
            "reference-cont",
            "reference"
        ]
    );
}

#[test]
fn equation_role_from_classify_document_wherever_the_block_sits() {
    let body = "Body text about the calibration procedure with enough words to be a paragraph.";
    let blocks = vec![
        // page 1 before any heading: position alone would say front-matter
        bv(1, "Equation", "x = 1", [72.0, 300.0, 120.0, 312.0]),
        bv(1, "SectionHeader", "2 Method", [72.0, 330.0, 200.0, 344.0]),
        bv(1, "Text", body, [72.0, 350.0, 300.0, 400.0]),
        // short display equation: word count alone would say fragment
        bv(
            2,
            "Equation",
            "\\hat{g}(X_{i,j}) = \\hat{t}(X_{i,j}; \\Phi) + \\hat{b}_i",
            [72.0, 100.0, 300.0, 120.0],
        ),
        // inline LaTeX inside a Text block stays body
        bv(
            2,
            "Text",
            "We fit \\sigma^2 per subject and report the error in degrees for every trial run.",
            [72.0, 130.0, 300.0, 170.0],
        ),
        bv(3, "SectionHeader", "References", [72.0, 40.0, 200.0, 54.0]),
        // inside the references section
        bv(3, "Equation", "E = mc^2", [72.0, 60.0, 150.0, 72.0]),
        bv(
            3,
            "ListItem",
            "[1] A. Author. A paper. 2020.",
            [72.0, 80.0, 300.0, 92.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|x| x.role).collect();
    assert_eq!(
        roles,
        vec![
            "equation",
            "heading",
            "body",
            "equation",
            "body",
            "heading",
            "equation",
            "reference"
        ]
    );
}

#[test]
fn footnotes_keep_their_role_wherever_they_sit() {
    // a footnote is a footnote on page 1 before any heading (not front-matter), after the
    // abstract heading (not abstract), in the references (not reference), and a one-word note is
    // not a fragment; publisher boilerplate is front matter even inside the abstract
    let body = "Participants read two hundred sentences while their eye movements were recorded at 1000 Hz.";
    let blocks = vec![
        bv(
            1,
            "Footnote",
            "∗ Corresponding author.",
            [50.0, 700.0, 200.0, 710.0],
        ),
        bv(1, "SectionHeader", "Abstract", [50.0, 100.0, 120.0, 112.0]),
        bv(1, "Text", body, [50.0, 120.0, 300.0, 160.0]),
        bv(
            1,
            "Footnote",
            "1 This is measured by taking the root mean square of the angular distances.",
            [50.0, 650.0, 300.0, 670.0],
        ),
        bv(
            1,
            "FrontMatter",
            "https://doi.org/10.1016/j.image.2022.116804",
            [50.0, 720.0, 250.0, 728.0],
        ),
        bv(
            9,
            "SectionHeader",
            "References",
            [50.0, 100.0, 150.0, 112.0],
        ),
        bv(
            9,
            "Footnote",
            "7 https://osf.io/abcde",
            [50.0, 700.0, 150.0, 710.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec![
            "footnote",
            "heading",
            "abstract",
            "footnote",
            "front-matter",
            "heading",
            "footnote"
        ]
    );
    // a footnote directly under a table that reads like a note is the table's note (Marker labels both)
    let under = vec![
        bv(
            5,
            "Footnote",
            "* p < .05. ** p < .01.",
            [50.0, 410.0, 300.0, 420.0],
        ),
        bv(
            5,
            "Footnote",
            "3 The versions of R and all packages used are listed in the supplement.",
            [50.0, 700.0, 300.0, 712.0],
        ),
    ];
    let mut out = classify_document(&under);
    mark_table_notes(&under, &[(5, [50.0, 200.0, 300.0, 400.0])], &mut out);
    assert_eq!(
        out.iter().map(|c| c.role).collect::<Vec<_>>(),
        vec!["table-note", "footnote"]
    );
}
