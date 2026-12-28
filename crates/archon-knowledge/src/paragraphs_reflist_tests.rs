use crate::paragraphs_front::test_support::*;

fn entry(page: u32, n: u32) -> (u32, String, String, f32) {
    row(
        page,
        "Text",
        &format!(
            "Smith, J., & Jones, K. ({}). A study of eye movements in reading number {n}. Vision Research, 14, 1–9.",
            1990 + n
        ),
    )
}

fn body(page: u32) -> Vec<(u32, String, String, f32)> {
    vec![
        row(page, "Heading1", "Introduction"),
        row(page, "Text", &words("Reading is a complex skill", 80)),
        row(page, "Heading1", "Discussion"),
        row(page, "Text", &words("The results show an effect", 80)),
    ]
}

#[test]
fn a_list_after_the_acknowledgments_with_no_heading_is_the_reference_list() {
    // Park 2022, Bánki 2022: the entries run on under 'Acknowledgments'; an entry's DOI set apart passes as a tail
    let mut rows = body(1);
    rows.push(row(2, "Heading1", "Acknowledgments"));
    rows.push(row(
        2,
        "Text",
        "We thank the participants for their time and patience.",
    ));
    for n in 1..=4 {
        rows.push(entry(2, n));
    }
    rows.push(row(
        2,
        "Text",
        "https://doi.org/10.1016/j.visres.2019.01.001",
    ));
    for n in 5..=7 {
        rows.push(entry(2, n));
    }
    let r = run(&rows);
    assert_eq!(r[4..6], ["heading", "body"]);
    // the DOI alone stays a fragment, passed over
    let want: Vec<&str> = (6..r.len())
        .map(|i| if i == 10 { "fragment" } else { "reference" })
        .collect();
    assert_eq!(r[6..], want[..], "{r:?}");
}

#[test]
fn a_few_citations_or_a_list_in_the_first_half_are_not_a_reference_list() {
    // four entries are no list; nor are entries in the paper's first half (a table of studies read as text)
    let mut rows = body(1);
    rows.push(row(2, "Heading1", "Funding"));
    for n in 1..=4 {
        rows.push(entry(2, n));
    }
    let r = run(&rows);
    assert!(r[5..].iter().all(|x| *x == "body"), "{r:?}");
    let mut rows = vec![row(1, "Heading1", "Studies included")];
    for n in 1..=6 {
        rows.push(entry(1, n));
    }
    rows.extend(body(2));
    rows.extend(body(3));
    rows.extend(body(4));
    let r = run(&rows);
    assert!(r[1..7].iter().all(|x| *x == "body"), "{r:?}");
}

#[test]
fn a_reference_heading_named_reference_or_reference_list_opens_the_list() {
    // Alharbi 2026 '8. REFERENCE', Smith 2010 'Reference List'
    for heading in ["8. REFERENCE", "Reference List"] {
        let mut rows = body(1);
        rows.push(row(2, "Heading1", heading));
        rows.push(entry(2, 1));
        rows.push(entry(2, 2));
        let r = run(&rows);
        assert_eq!(r[4..], ["heading", "reference", "reference"], "{heading}");
    }
}

#[test]
fn a_table_after_the_list_is_no_entry_and_a_piece_of_one_stays() {
    // Smith 2010 p24: the test names of an appendix table after the list its 'Reference List' heading opens
    let mut rows = body(1);
    rows.push(row(2, "Heading1", "Reference List"));
    rows.push(entry(2, 1));
    rows.push(entry(2, 2));
    for cell in [
        "Mental Control",
        "Useful Field of View",
        "WMS Facial Recognition",
    ] {
        rows.push(row(2, "Text", cell));
    }
    let r = run(&rows);
    assert_eq!(
        r[4..],
        [
            "heading",
            "reference",
            "reference",
            "fragment",
            "fragment",
            "fragment"
        ]
    );
    // an entry's pieces and entries without a number keep their role: a stop, a comma, a quote, a number, an
    // opening, a year or a link (Prystauka 2025, Redick 2019)
    let pieces = [
        "Psychology Press.",
        "43. Fan,",
        "Machine Translation: Encoder-Decoder Approaches.”",
        "J Neurosci 41",
        "Smith, J.",
        "WebGazer.Js. (n.d.). WebGazer.js. https://webgazer.cs.brown.edu/",
        "Gartner Hype Cycle. Retrieved from https://www.gartner.com/en/research",
    ];
    let mut rows = body(1);
    rows.push(row(2, "Heading1", "References"));
    rows.push(entry(2, 1));
    for t in pieces {
        rows.push(row(2, "Text", t));
    }
    let r = run(&rows);
    assert!(r[5..].iter().all(|x| *x == "reference"), "{r:?}");
}

#[test]
fn text_inside_a_figure_is_figure_text_and_a_label_can_still_take_its_description() {
    // the sidecar's FigureText blocks (Suryadarma 2025 p4's flowchart boxes, axis labels) are out of the
    // body; a bare caption label still takes the short description set inside the figure's box
    let r = run(&[
        row(1, "Heading1", "Results"),
        row(1, "Text", &words("We found an effect of training", 40)),
        row(1, "FigureText", "Session"),
        row(1, "FigureText", "Participant setting position"),
        row(1, "Caption", "Fig. 6."),
        row(1, "FigureText", "Data collection and processing flowchart"),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "body",
            "figure-text",
            "figure-text",
            "caption",
            "caption"
        ]
    );
}
