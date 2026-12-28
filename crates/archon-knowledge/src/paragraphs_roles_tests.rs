//! The sidecar's `TableText` blocks, the text of a table the extraction did not take, get the
//! role `table-text`, treated by every rule as `figure-text` is (so that the only change against
//! the store before is `figure-text` → `table-text`).

use super::*;
use crate::paragraphs_front::test_support::{row, run, words};
use crate::paragraphs_sections::test_support::bv;

/// A paper with a probe block of `kind` before the first heading on page 1, inside the abstract, short in the body,
/// a bare number, and inside the reference list.
fn probes(kind: &str) -> Vec<(u32, String, String, f32)> {
    vec![
        row(1, kind, "Participants Mean SD Range Group Total"), // 0
        row(1, "Heading1", "Abstract"),
        row(1, "Text", &words("We measured gaze on phones", 120)),
        row(1, kind, "Gaze error in degrees by device and distance"), // 3
        row(2, "Heading1", "1 Introduction"),
        row(2, "Text", &words("Eye tracking on phones is", 90)),
        row(2, kind, "Unclear risk"), // 6
        row(2, kind, "12"),           // 7
        row(9, "Heading1", "References"),
        row(
            9,
            kind,
            "Smith, J. (1990). A study of reading. Vision Research, 14, 1–9.",
        ), // 9
    ]
}

const PROBES: [usize; 5] = [0, 3, 6, 7, 9];

#[test]
fn table_text_is_its_own_role_wherever_it_sits_as_figure_text_is() {
    // Young 2015's Cochrane tables set as text, Ohly 2016 p9's turned table: the sidecar's `TableText` is `table-text`
    // on the first page, in the abstract, short, a bare number or in the reference list, where a `Text` block would be
    // front matter, abstract, a fragment, a folio or a reference; `FigureText` is `figure-text` the same way
    let text = run(&probes("Text"));
    let table = run(&probes("TableText"));
    let figure = run(&probes("FigureText"));
    for i in PROBES {
        assert_eq!(table[i], "table-text", "probe {i}: {table:?}");
        assert_eq!(figure[i], "figure-text", "probe {i}: {figure:?}");
        assert!(
            !matches!(text[i], "table-text" | "figure-text"),
            "probe {i}: {text:?}"
        );
    }
    assert_eq!(text[7], "folio");
    assert_eq!(text[9], "reference");
    // the rows around the probes keep their roles whichever kind the probes are
    for i in (0..table.len()).filter(|i| !PROBES.contains(i)) {
        assert_eq!(table[i], figure[i], "row {i}");
    }
    // a narrow turned block at the page's edge is `margin` as text, the table's as `TableText`
    let edge = |kind: &'static str| {
        let blocks = vec![
            bv(4, "Heading1", "Results", [60.0, 60.0, 200.0, 72.0]),
            bv(
                4,
                kind,
                "Studies were assessed for selection bias",
                [10.0, 100.0, 18.0, 400.0],
            ),
        ];
        classify_document(&blocks)[1].role
    };
    assert_eq!(
        (edge("Text"), edge("TableText"), edge("FigureText")),
        ("margin", "table-text", "figure-text")
    );
}

#[test]
fn a_label_takes_its_description_from_the_table_s_text() {
    // a table's title set under its 'Table 2.' label inside the box the sidecar took as the table's text is the
    // label's description, as a figure's is
    let r = run(&[
        row(1, "Heading1", "Results"),
        row(1, "Text", &words("We found an effect of training", 40)),
        row(1, "Caption", "Table 2."),
        row(1, "TableText", "Characteristics of the included studies."),
        row(1, "TableText", "Methods"),
    ]);
    assert_eq!(
        r,
        ["heading", "body", "caption", "caption", "table-text"],
        "{r:?}"
    );
}

#[test]
fn a_run_of_reference_entries_passes_over_the_table_s_text() {
    // an untitled reference run passes over a table's text between its entries as over a figure's; were the
    // rows a gap, the first would be taken as an entry's tail and the second would end the run
    let entry = |n: u32| {
        row(
            6,
            "Text",
            &format!(
                "Smith, J., & Jones, K. ({}). A study of eye movements in reading number {n}. Vision Research, 14, 1–9.",
                1990 + n
            ),
        )
    };
    for (kind, role) in [("TableText", "table-text"), ("FigureText", "figure-text")] {
        let mut rows = vec![
            row(1, "Heading1", "Introduction"),
            row(1, "Text", &words("Reading is a complex skill", 80)),
            row(2, "Heading1", "Discussion"),
            row(2, "Text", &words("The results show an effect", 80)),
        ];
        rows.extend((1..=3).map(entry));
        rows.push(row(6, kind, "Unclear risk"));
        rows.push(row(6, kind, "Low risk"));
        rows.extend((4..=6).map(entry));
        let r = run(&rows);
        assert_eq!(
            r[4..],
            [
                "reference",
                "reference",
                "reference",
                role,
                role,
                "reference",
                "reference",
                "reference"
            ],
            "{kind}: {r:?}"
        );
    }
}

#[test]
fn a_note_s_run_passes_over_the_table_s_text() {
    // the rows under a citation's label are its text; a table's text between them is passed over, as a figure's
    for (kind, role) in [("TableText", "table-text"), ("FigureText", "figure-text")] {
        let rows = vec![
            row(1, "Heading1", "Abstract"),
            row(1, "Text", &words("We measured gaze on phones", 120)),
            row(1, "Heading1", "1 Introduction"),
            row(1, "Text", &words("Eye tracking on phones is", 90)),
            row(12, "Heading1", "Abbreviations"),
            row(12, "Text", "Please cite as:"),
            row(12, kind, "Group Mean SD"),
            row(
                12,
                "Text",
                "Chen HC, Tzeng SS, Hsiao YC, Chen RF, Hung EC, Lee OK",
            ),
        ];
        let r = run(&rows);
        assert_eq!(r[5..], ["fragment", role, "front-matter"], "{kind}: {r:?}");
    }
}

#[test]
fn a_role_outside_the_list_is_found() {
    // compute_rows refuses the document then (a role added later without being listed)
    let c = |role: &'static str| Classified {
        role,
        section_path: String::new(),
        level: 0,
    };
    assert_eq!(first_unlisted_role(&[c("body"), c("table-text")]), None);
    assert_eq!(
        first_unlisted_role(&[c("body"), c("table-cell"), c("figure")]),
        Some(1)
    );
    assert_eq!(first_unlisted_role(&[]), None);
}
