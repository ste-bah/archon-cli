//! Tests of how table notes begin and of `mark_table_notes`.

use super::*;
use crate::paragraphs_sections::classify_document;
use crate::paragraphs_sections::test_support::*;

#[test]
fn table_note_starts_and_marking() {
    assert!(is_table_note_start(
        "Note. M = mean; SD = standard deviation."
    ));
    assert!(is_table_note_start("Notes: values are medians."));
    assert!(is_table_note_start("* p < .05. ** p < .01."));
    assert!(is_table_note_start("a Adjusted for age and sex."));
    assert!(is_table_note_start("Source: authors' data."));
    assert!(!is_table_note_start(
        "A total of 40 participants took part."
    ));
    assert!(!is_table_note_start("Notably, the effect was larger."));
    assert!(!is_table_note_start(
        "1990 was the first year of the survey."
    ));
    let blocks = vec![
        bv(
            5,
            "Text",
            "Note. M = mean; SD = standard deviation; values are percentages.",
            [50.0, 410.0, 300.0, 420.0],
        ),
        bv(5, "Text", "* p < .05.", [50.0, 422.0, 120.0, 430.0]),
        bv(
            5,
            "Text",
            "A total of 40 participants completed both sessions and were included in the analysis.",
            [50.0, 450.0, 300.0, 480.0],
        ),
    ];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(5, [50.0, 200.0, 300.0, 400.0])], &mut out);
    let roles: Vec<&str> = out.iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["table-note", "table-note", "body"]);
    // the same note far from any table stays body
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(5, [50.0, 100.0, 300.0, 200.0])], &mut out);
    assert_eq!(out[0].role, "body");
}

#[test]
fn table_note_runs_on_without_a_marker_and_skips_author_notes() {
    // Angele 2025 p11: "Abbreviation: …" then "Coefficients for which …" 2 pt below
    let blocks = vec![
        bv(
            11,
            "Text",
            "Abbreviation: CI = 95% credible interval",
            [51.0, 248.0, 190.2, 255.8],
        ),
        bv(
            11,
            "Text",
            "Coefficients for which the 95% credible interval does not include 0 are shown in bold.",
            [51.0, 258.0, 340.1, 265.8],
        ),
        bv(
            11,
            "Text",
            "As we did for the original data, we calculated FFD, GD, and TVT on the downsampled data and fitted the same models to every sampling rate, which gives the estimates reported in the next table and the figures that follow it.",
            [51.0, 268.0, 289.2, 330.0],
        ),
    ];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(11, [51.0, 80.0, 544.0, 240.0])], &mut out);
    let roles: Vec<&str> = out.iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec!["table-note", "table-note", "body"],
        "a 40+ word paragraph is body again"
    );
    // Yupanqui 2026 p9: the math asterisk U+2217 starts a note
    assert!(is_table_note_start(
        "∗ Parameters reported (10.96 M), but no timing measurement."
    ));
    // Zeng 2024 p1: an author footnote is not a table note
    assert!(!is_table_note_start("*Corresponding Author"));
    assert!(!is_table_note_start("† These authors contributed equally."));
}

#[test]
fn table_note_must_start_at_the_table_edge_not_mid_line() {
    // Chen 2023 p6 — '433) = 6.089,' then '∗ p = 0.014, ω 2 = 0.011]; …' on one body line
    let blocks = vec![
        bv(6, "Text", "433) = 6.089,", [304.4, 206.1, 348.7, 215.7]),
        bv(
            6,
            "Text",
            "∗ p = 0.014, ω 2 = 0.011]; Median of correction latency:",
            [350.9, 204.1, 545.4, 215.8],
        ),
    ];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(6, [310.9, 95.0, 535.6, 183.1])], &mut out);
    assert_ne!(out[1].role, "table-note");
    // Yupanqui 2026 p9: a note left of the table's edge, then a long legend entry
    let blocks = vec![
        bv(
            9,
            "Text",
            "‡ Reported per sample, not per frame.",
            [49.4, 410.8, 546.0, 427.2],
        ),
        bv(
            9,
            "Text",
            "Viability. High: accuracy ≥ 94% and latency ≤ 33 ms.; Medium: accuracy ≥ 94% and latency ≤ 100 ms; Low: otherwise, which covers every model evaluated only on a desktop or workstation GPU without an embedded target, as the review found in most of the included studies and in every one of the transformer-based models it compared.",
            [49.4, 428.3, 546.0, 454.1],
        ),
    ];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(9, [61.2, 94.0, 545.3, 386.9])], &mut out);
    let roles: Vec<&str> = out.iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["table-note", "table-note"]);
    assert!(is_legend_entry(
        "Task and metric. Det., detection; Class., classification"
    ));
    assert!(!is_legend_entry(
        "The results show that participants in both groups improved."
    ));
}

#[test]
fn table_note_may_be_indented_and_may_follow_a_marker_block() {
    // Zanesco p7: a note indented 125 pt from the table's edge, nothing beside it
    let blocks = vec![bv(
        7,
        "Text",
        "Note: maximum likelihood estimates are reported for piecewise longitudinal analyses.",
        [176.6, 472.0, 544.2, 489.7],
    )];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(7, [51.0, 57.9, 544.3, 459.5])], &mut out);
    assert_eq!(out[0].role, "table-note");
    // Melby-Lervåg 2013 p8: the marker 'ⴱ' is its own block left of 'p ⬍ .05.'
    let blocks = vec![
        bv(8, "Text", "ⴱ", [48.0, 713.0, 51.0, 719.5]),
        bv(8, "Text", "p ⬍ .05.", [53.0, 713.4, 81.0, 723.8]),
    ];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(8, [48.0, 516.9, 545.5, 703.1])], &mut out);
    assert_eq!(out[1].role, "table-note");
    assert!(is_marker_only("ⴱⴱ") && is_marker_only("a") && !is_marker_only("433) = 6.089,"));
    // two notes side by side on one line: 'p ⬍ .05.' then 'p ⬍ .01.'
    let blocks = vec![
        bv(8, "Text", "p ⬍ .05.", [53.0, 713.4, 81.0, 723.8]),
        bv(8, "Text", "p ⬍ .01.", [100.0, 713.4, 128.0, 723.8]),
    ];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[(8, [48.0, 516.9, 545.5, 703.1])], &mut out);
    assert_eq!((out[0].role, out[1].role), ("table-note", "table-note"));
}

#[test]
fn a_small_block_under_a_table_is_its_note_whatever_its_first_word() {
    // Zelinsky 2008 p7: 'Values in parentheses …' set at 7.5 pt under a table, the body 10 pt
    let table = (7, [100.0, 120.0, 330.0, 175.0]);
    let note = "Values in parentheses indicate one standard error of the mean (SEM).";
    let prose = "There were no significant effects of occlusion in the other tracking conditions, and we interpret \
                 these patterns as being broadly consistent with the literature on multiple object tracking.";
    let blocks = vec![
        bvs(7, "Text", note, [103.3, 180.6, 329.7, 187.5], 0.75),
        bvs(7, "Text", prose, [72.0, 200.0, 540.0, 240.0], 1.0),
    ];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[table], &mut out);
    assert_eq!(out[0].role, "table-note");
    assert_eq!(
        out[1].role, "body",
        "the body text after the note is no note"
    );
    // the same words at the body's size, or of unknown size, under the table stay body: a sentence of the text
    for rel in [1.0, 0.0] {
        let blocks = vec![bvs(7, "Text", note, [103.3, 180.6, 329.7, 187.5], rel)];
        let mut out = classify_document(&blocks);
        mark_table_notes(&blocks, &[table], &mut out);
        assert_eq!(out[0].role, "body", "rel_size {rel}");
    }
    // set small but far under the table (a page footnote at the foot): not the table's
    let blocks = vec![bvs(7, "Text", note, [103.3, 700.0, 329.7, 707.0], 0.75)];
    let mut out = classify_document(&blocks);
    mark_table_notes(&blocks, &[table], &mut out);
    assert_eq!(out[0].role, "body");
}

#[test]
fn a_note_under_a_table_stays_its_note_though_the_sidecar_read_it_as_table_text() {
    // Frazier 2023 p48: a 'Note.' under a table, inside a table box the sidecar marked as table text
    // (`TableText`, role `table-text`, since; `FigureText` before, and a figure's text the same way)
    let table = (48, [60.0, 100.0, 540.0, 400.0]);
    for (kind, role) in [("TableText", "table-text"), ("FigureText", "figure-text")] {
        let blocks = vec![
            bv(
                48,
                kind,
                "Note. ASD=autism spectrum disorder. ID/GDD=intellectual disability.",
                [60.0, 405.0, 540.0, 420.0],
            ),
            bv(
                48,
                kind,
                "Social attention index",
                [60.0, 600.0, 160.0, 610.0],
            ),
        ];
        let mut out = classify_document(&blocks);
        assert_eq!(out[0].role, role);
        mark_table_notes(&blocks, &[table], &mut out);
        assert_eq!(out[0].role, "table-note", "{kind}");
        assert_eq!(
            out[1].role, role,
            "the table's text that is no note stays the table's"
        );
    }
}
