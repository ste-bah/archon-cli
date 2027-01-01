//! Tests of `heading_levels`: the size rule, the sidecar's headings and run-in headings.

use super::*;
use crate::paragraphs_sections::classify_document;
use crate::paragraphs_sections::test_support::*;

#[test]
fn small_unnumbered_candidates_are_not_headings() {
    assert!(too_small_for_heading(0.8));
    assert!(!too_small_for_heading(0.0), "unknown size never demotes");
    assert!(!too_small_for_heading(1.0));
    let body = "Participants completed the questionnaire before the eye-tracking session began, and the demographic table lists every category reported.";
    // a table row label in 9 pt under 11 pt body, followed by a long table note → demoted
    let blocks = vec![
        bvs(
            1,
            "SectionHeader",
            "Hispanic/Latinx",
            [50.0, 100.0, 150.0, 112.0],
            0.82,
        ),
        bvs(1, "Text", body, [50.0, 120.0, 300.0, 160.0], 1.0),
    ];
    assert_eq!(heading_levels(&blocks)[0], None);
    // the same label at body size keeps the textual verdict
    let blocks = vec![
        bvs(
            1,
            "SectionHeader",
            "Hispanic/Latinx",
            [50.0, 100.0, 150.0, 112.0],
            1.0,
        ),
        bvs(1, "Text", body, [50.0, 120.0, 300.0, 160.0], 1.0),
    ];
    assert!(heading_levels(&blocks)[0].is_some());
    // a dotted-numbered heading is trusted whatever its size
    let blocks = vec![
        bvs(
            1,
            "SectionHeader",
            "2.4 Datasets",
            [50.0, 100.0, 150.0, 112.0],
            0.8,
        ),
        bvs(1, "Text", body, [50.0, 120.0, 300.0, 160.0], 1.0),
    ];
    assert_eq!(heading_levels(&blocks)[0], Some(2));
}

#[test]
fn sidecar_headings_are_taken_as_set_and_nothing_else_is_promoted() {
    // with `Heading<n>` blocks in the document, their levels stand (an unnumbered level-3
    // 'Participants' under 'Method', APA style) and the textual rules promote no other block
    let body = "Participants were twenty students who took part in the study for course credit and gave consent.";
    let blocks = vec![
        bv(2, "Heading1", "Method", [50.0, 100.0, 150.0, 112.0]),
        bv(2, "Heading3", "Participants", [50.0, 120.0, 150.0, 132.0]),
        bv(2, "Text", body, [50.0, 140.0, 300.0, 180.0]),
        bv(2, "Text", "RESULTS", [50.0, 190.0, 150.0, 202.0]),
        bv(2, "SectionHeader", "Density", [50.0, 210.0, 150.0, 222.0]),
        bv(2, "Heading2", "2.2 Apparatus", [50.0, 230.0, 150.0, 242.0]),
        bv(2, "Text", body, [50.0, 250.0, 300.0, 290.0]),
    ];
    assert_eq!(
        heading_levels(&blocks),
        vec![Some(1), Some(3), None, None, None, Some(2), None]
    );
    let out = classify_document(&blocks);
    assert_eq!(out[2].section_path, "Method > Participants");
    assert_eq!((out[3].role, out[4].role), ("fragment", "fragment"));
    assert_eq!(out[6].section_path, "Method > 2.2 Apparatus");
    assert_eq!(out[1].level, 3);
}

#[test]
fn a_run_in_heading_opens_its_section_and_its_paragraph_keeps_its_role() {
    // 'RunIn<n>:<chars>' — the paragraph stays one body row, its path gets the title
    let blocks = vec![
        bv(1, "Heading1", "Abstract", [50.0, 100.0, 150.0, 112.0]),
        bv(
            1,
            "RunIn2:11",
            "Background: Mind wandering is common during reading and lectures.",
            [50.0, 120.0, 300.0, 140.0],
        ),
        bv(2, "Heading1", "2 Method", [50.0, 100.0, 150.0, 112.0]),
        bv(
            2,
            "RunIn2:13",
            "Participants. Twenty students took part in the study for course credit.",
            [50.0, 120.0, 300.0, 140.0],
        ),
        bv(
            2,
            "Text",
            "They gave written consent before the session began and were paid for their time.",
            [50.0, 150.0, 300.0, 170.0],
        ),
        bv(
            2,
            "RunIn2:19",
            "Inhibitory control—Controlling for pre-treatment scores, CET was superior to ICT.",
            [50.0, 180.0, 300.0, 200.0],
        ),
        bv(3, "Heading1", "3 Results", [50.0, 100.0, 150.0, 112.0]),
    ];
    let out = classify_document(&blocks);
    let got: Vec<(&str, &str)> = out
        .iter()
        .map(|c| (c.role, c.section_path.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("heading", "Abstract"),
            ("abstract", "Abstract > Background"),
            ("heading", "2 Method"),
            ("body", "2 Method > Participants"),
            ("body", "2 Method > Participants"),
            ("body", "2 Method > Inhibitory control"),
            ("heading", "3 Results"),
        ]
    );
    assert_eq!(run_in_heading("RunIn2:13"), Some((2, 13)));
    assert_eq!(run_in_heading("RunIn7:13"), None);
    assert_eq!(run_in_heading("RunIn2"), None);
    assert_eq!(sidecar_heading_level("Heading6"), Some(6));
    assert_eq!(sidecar_heading_level("SectionHeader"), None);
    assert!(is_text_type("RunIn2:13") && is_text_type("Text") && !is_text_type("Heading2"));
}

/// A document in which the sidecar marked one heading by its style, with the blocks set larger than the body left
/// as candidates.
fn lone_heading(body: &'static str) -> Vec<BlockView<'static>> {
    vec![
        bv(2, "Heading1", "References", [50.0, 100.0, 150.0, 112.0]),
        bv(2, "Text", body, [50.0, 120.0, 300.0, 160.0]),
        bv(2, "SectionHeader", "2 Usage", [50.0, 170.0, 150.0, 182.0]),
        bv(2, "Text", body, [50.0, 190.0, 300.0, 230.0]),
        bv(2, "SectionHeader", "Density", [50.0, 240.0, 150.0, 252.0]),
        bv(2, "Table", "1 2 3", [50.0, 260.0, 150.0, 272.0]),
    ]
}

#[test]
fn a_lone_heading_of_the_sidecar_leaves_the_others_to_the_text() {
    let body = "The text of the section runs on over the width of its column and it ends here with a full stop.";
    // the heading of the sidecar keeps its level, and a candidate has to open a section as in any other document
    assert_eq!(
        heading_levels(&lone_heading(body)),
        vec![Some(1), None, Some(1), None, None, None]
    );
    // a lone heading with nothing after it stays too: the sidecar saw its style
    let mut blocks = lone_heading(body);
    blocks.push(bv(3, "Heading1", "5 The Code", [50.0, 100.0, 150.0, 112.0]));
    assert_eq!(heading_levels(&blocks)[6], Some(1));
    // without a candidate the sidecar's headings are all there are
    let mut blocks = lone_heading(body);
    blocks[2].block_type = "Text";
    blocks[4].block_type = "Text";
    assert_eq!(heading_levels(&blocks)[2], None);
}

const BODY: &str = "The text of the section runs on over the width of its column and it ends here with a full stop.";

/// Page 1 of a package's manual: its title, `byline`, its date, `after` (a section of its own), and its first
/// numbered section.
fn title_page(byline: &'static str, after: &'static str) -> Vec<BlockView<'static>> {
    vec![
        bv(
            1,
            "SectionHeader",
            "The forloop package",
            [50.0, 60.0, 300.0, 80.0],
        ),
        bv(1, "SectionHeader", byline, [50.0, 90.0, 300.0, 100.0]),
        bv(
            1,
            "SectionHeader",
            "September 19, 2006",
            [50.0, 110.0, 300.0, 120.0],
        ),
        bv(1, "SectionHeader", after, [50.0, 130.0, 300.0, 140.0]),
        bv(1, "Text", BODY, [50.0, 150.0, 300.0, 190.0]),
        bv(
            1,
            "SectionHeader",
            "1 Implementation",
            [50.0, 200.0, 300.0, 210.0],
        ),
        bv(1, "Text", BODY, [50.0, 220.0, 300.0, 260.0]),
    ]
}

#[test]
fn the_date_and_the_authors_under_a_title_open_no_section() {
    let levels = heading_levels(&title_page("nsetzer", "Preface"));
    assert_eq!(levels[1..4], [None, None, Some(2)], "{levels:?}");
    assert_eq!((levels[0].is_some(), levels[5]), (true, Some(1)));
    // a title that stands right above its date is the title
    let mut blocks = title_page("nsetzer", "Preface");
    blocks.remove(1);
    let levels = heading_levels(&blocks);
    assert_eq!((levels[0].is_some(), levels[1]), (true, None), "{levels:?}");
}

#[test]
fn a_date_with_no_heading_above_it_keeps_its_section() {
    // the title is not a heading: without the date the text under it would be read as front matter
    let mut blocks = title_page("nsetzer", "Preface");
    blocks[0] = bv(1, "Text", "The forloop package", [50.0, 60.0, 300.0, 80.0]);
    let levels = heading_levels(&blocks);
    assert!(levels[2].is_some(), "{levels:?}");
}

#[test]
fn the_dates_of_a_list_of_changes_open_sections() {
    let blocks = vec![
        bv(
            1,
            "SectionHeader",
            "Changes to the package",
            [50.0, 60.0, 300.0, 80.0],
        ),
        bv(
            1,
            "SectionHeader",
            "14 February 2003",
            [50.0, 90.0, 300.0, 100.0],
        ),
        bv(1, "Text", BODY, [50.0, 110.0, 300.0, 150.0]),
        bv(
            1,
            "SectionHeader",
            "March 5, 2002",
            [50.0, 160.0, 300.0, 170.0],
        ),
        bv(1, "Text", BODY, [50.0, 180.0, 300.0, 220.0]),
    ];
    let levels = heading_levels(&blocks);
    assert!(levels[1].is_some() && levels[3].is_some(), "{levels:?}");
}

#[test]
fn every_month_name_of_a_title_page_date_is_a_date() {
    for date in [
        "January 5, 2001",
        "February 2002",
        "14 March 2003",
        "April 1st, 2004",
        "May 2005",
        "June 6, 2006",
        "July 2007",
        "8 August 2008",
        "September 19, 2006",
        "October 19, 2006",
        "19 October 2006",
        "October 2006",
        "November 2010",
        "December 24, 2011",
        "Sept. 2012",
        "Oct. 3, 2013",
        "März 2019",
        "1. Oktober 2020",
        "Dezember 2021",
        "Janvier 2020",
        "1er octobre 2022",
        "décembre 2023",
    ] {
        assert!(DATE_RE.is_match(date), "{date} is a date");
    }
    for not_a_date in [
        "Introduction",
        "October",
        "2006",
        "Results in October 2006",
        "Octopus 2006",
    ] {
        assert!(!DATE_RE.is_match(not_a_date), "{not_a_date} is not a date");
    }
}
