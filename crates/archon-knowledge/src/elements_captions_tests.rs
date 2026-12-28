use super::*;

fn cand(id: &str, page: u32, bbox: [f32; 4], role: &str, text: &str) -> CaptionCandidate {
    CaptionCandidate {
        para_id: id.into(),
        page,
        bbox,
        text: text.into(),
        role: role.into(),
        ordinal: 0,
    }
}

fn cando(
    id: &str,
    page: u32,
    ordinal: u32,
    bbox: [f32; 4],
    role: &str,
    text: &str,
) -> CaptionCandidate {
    CaptionCandidate {
        ordinal,
        ..cand(id, page, bbox, role, text)
    }
}

#[test]
fn caption_group_joins_a_label_and_its_description() {
    // Al Zaidawi 2022 p7 Table 8: label, description, then the table below
    let c = vec![
        cando(
            "label",
            7,
            3,
            [306.6, 171.15, 329.72, 177.14],
            "caption",
            "Table 8",
        ),
        cando(
            "desc",
            7,
            4,
            [306.6, 179.73, 557.69, 194.24],
            "caption",
            "Effect of gender and age groups on average user identification accuracy over 50 runs with VT = 22 using 51 features.",
        ),
        cando(
            "next",
            7,
            5,
            [306.6, 400.0, 557.69, 420.0],
            "caption",
            "Table 9. Another caption",
        ),
    ];
    // the nearest caption to the table is the description; the group starts at the label
    assert_eq!(caption_group(1, &c), vec![0, 1]);
    assert_eq!(caption_group(0, &c), vec![0, 1]);
    // a caption with its own label is never pulled into the group before it
    assert_eq!(caption_group(2, &c), vec![2]);
}

#[test]
fn caption_group_of_a_full_caption_is_itself() {
    let c = vec![
        cando(
            "a",
            2,
            0,
            [50.0, 100.0, 300.0, 110.0],
            "caption",
            "Table 1. Sample characteristics by group",
        ),
        cando(
            "b",
            2,
            1,
            [50.0, 112.0, 300.0, 120.0],
            "caption",
            "continued on the next line without a label",
        ),
    ];
    assert_eq!(caption_group(0, &c), vec![0]);
    assert_eq!(
        caption_group(1, &c),
        vec![1],
        "no bare label before it: a group of one"
    );
}

#[test]
fn caption_group_takes_two_lines_while_the_sentence_runs_on() {
    let c = vec![
        cando("l", 4, 0, [50.0, 100.0, 90.0, 108.0], "caption", "Table 3"),
        cando(
            "d1",
            4,
            1,
            [50.0, 110.0, 300.0, 118.0],
            "caption",
            "Correlations between pretest performance and gains in the",
        ),
        cando(
            "d2",
            4,
            2,
            [50.0, 120.0, 300.0, 128.0],
            "caption",
            "training group across all functions.",
        ),
    ];
    assert_eq!(caption_group(2, &c), vec![0, 1, 2]);
    assert_eq!(caption_group(1, &c), vec![0, 1, 2]);
}

#[test]
fn table_note_follows_its_table() {
    let table = [50.0, 200.0, 300.0, 400.0];
    let c = vec![
        cando(
            "n1",
            5,
            6,
            [50.0, 410.0, 300.0, 420.0],
            "table-note",
            "Note. M = mean.",
        ),
        cando(
            "n2",
            5,
            7,
            [50.0, 422.0, 120.0, 430.0],
            "table-note",
            "* p < .05.",
        ),
        cando(
            "far",
            5,
            9,
            [50.0, 700.0, 300.0, 710.0],
            "table-note",
            "Note. another table's note",
        ),
        cando(
            "body",
            5,
            8,
            [50.0, 450.0, 300.0, 480.0],
            "body",
            "A total of 40 participants.",
        ),
    ];
    assert_eq!(table_notes(5, table, &c), vec![0, 1]);
    assert!(
        table_notes(5, [400.0, 200.0, 550.0, 400.0], &c).is_empty(),
        "other column: no notes"
    );
    assert!(table_notes(6, table, &c).is_empty(), "other page: no notes");
}

#[test]
fn caption_pairing_prefers_the_expected_side_within_reach() {
    let fig = [72.0, 100.0, 300.0, 250.0];
    let cands = vec![
        cand(
            "above",
            4,
            [72.0, 60.0, 300.0, 90.0],
            "caption",
            "Table 1. Above",
        ),
        cand(
            "below",
            4,
            [72.0, 262.0, 300.0, 290.0],
            "caption",
            "Figure 2. Below",
        ),
        cand(
            "far",
            4,
            [72.0, 600.0, 300.0, 620.0],
            "caption",
            "Figure 9. Far",
        ),
        cand(
            "otherpage",
            5,
            [72.0, 255.0, 300.0, 280.0],
            "caption",
            "Figure 3.",
        ),
        cand("body", 4, [72.0, 300.0, 300.0, 400.0], "body", "Body text"),
        cand(
            "sidecol",
            4,
            [330.0, 255.0, 540.0, 280.0],
            "caption",
            "Figure 4. Other column",
        ),
    ];
    // A figure takes the caption below it; a table the one above it.
    assert_eq!(nearest_caption(4, fig, true, &cands), Some(1));
    assert_eq!(nearest_caption(4, fig, false, &cands), Some(0));
    // Only the preferred side present → still paired (a table captioned below).
    let below_only = vec![cands[1].clone()];
    assert_eq!(nearest_caption(4, fig, false, &below_only), Some(0));
    // Beyond CAPTION_REACH, another page, another column, or a body paragraph → none.
    let none = vec![
        cands[2].clone(),
        cands[3].clone(),
        cands[4].clone(),
        cands[5].clone(),
    ];
    assert_eq!(nearest_caption(4, fig, true, &none), None);
    // Owner fallback: nearest body paragraph on the page.
    assert_eq!(nearest_body(4, fig, &cands), Some(4));
    assert_eq!(
        nearest_body(4, fig, &[]),
        None,
        "0 paragraphs → no owner, no error"
    );
}

#[test]
fn caption_group_takes_the_half_in_the_other_column() {
    // Kaduk 2023 p12: two caption halves side by side, same top edge
    let c = vec![
        cando(
            "left",
            12,
            2,
            [51.0, 58.4, 289.2, 101.3],
            "caption",
            "Table 2 Accuracy: ANOVA results of the mean distance to target … explained by",
        ),
        cando(
            "right",
            12,
            3,
            [306.1, 58.4, 544.3, 81.3],
            "caption",
            "the independent variable; df: degrees of freedom representing the number of observations",
        ),
        cando(
            "other",
            12,
            5,
            [51.0, 284.8, 289.3, 424.9],
            "caption",
            "Table 5 provides a comprehensive summary",
        ),
    ];
    assert_eq!(caption_group(0, &c), vec![0, 1]);
}
