//! Tests of caption text, label-only captions and their descriptions, and captions across two columns.

use super::*;
use crate::paragraphs_sections::classify_document;
use crate::paragraphs_sections::test_support::*;

#[test]
fn caption_pattern_paragraphs_are_captions() {
    assert!(is_caption_text(
        "Fig. 1. Overview of GazeNet appearance-based estimation",
        7
    ));
    assert!(is_caption_text(
        "Figure 2: Mean blink rate per condition",
        6
    ));
    assert!(is_caption_text(
        "TABLE 1 Overview of publicly available datasets",
        6
    ));
    assert!(is_caption_text("Table S2. Supplementary results", 4));
    assert!(
        is_caption_text("Table 1", 2),
        "a bare table label above a table is a caption"
    );
    assert!(is_caption_text("Figure 1 | Study design and timeline", 6));
    assert!(
        !is_caption_text(
            "Figure 4 shows the cumulative error curves of the methods.",
            10
        ),
        "an in-text reference is not a caption"
    );
    assert!(!is_caption_text(
        "Table 2 lists the demographic variables.",
        6
    ));
    assert!(!is_caption_text("Figure 1 (a) shows the setup.", 6));
    assert!(
        !is_caption_text("Figure", 1),
        "a bare label is not a caption"
    );
    assert!(!is_caption_text(
        "Figures of speech are common in prose.",
        7
    ));
    assert!(!is_caption_text(
        "Tables were cleared before the session began.",
        7
    ));
    let blocks = vec![
        bv(2, "Text", "2.1 Datasets", [72.0, 20.0, 150.0, 30.0]),
        bv(
            2,
            "Text",
            "Fig. 2. Sample images from the dataset showing the considerable variation.",
            [72.0, 700.0, 300.0, 730.0],
        ),
        bv(
            2,
            "Text",
            "Body text about the dataset with enough words to be a paragraph of its own.",
            [72.0, 40.0, 300.0, 100.0],
        ),
    ];
    let c = classify_document(&blocks);
    assert_eq!(
        c.iter().map(|x| x.role).collect::<Vec<_>>(),
        vec!["heading", "caption", "body"]
    );
    assert_eq!(
        c[1].section_path, "2.1 Datasets",
        "a caption keeps its section"
    );
}

#[test]
fn caption_bare_label_takes_its_description() {
    // Al Zaidawi 2022 p7: "Table 8" then the description on the next line, same column
    assert!(is_bare_caption_label("Table 8"));
    assert!(is_bare_caption_label("TABLE IV."));
    assert!(is_bare_caption_label("Fig. 3"));
    assert!(is_bare_caption_label("Figure S2:"));
    assert!(!is_bare_caption_label("Table 1. Sample characteristics"));
    assert!(!is_bare_caption_label("Table"));
    let blocks = vec![
        bv(7, "Caption", "Table 8", [306.6, 171.15, 329.72, 177.14]),
        bv(
            7,
            "Text",
            "Effect of gender and age groups on average user identification accuracy over 50 runs with VT = 22 using 51 features.",
            [306.6, 179.73, 557.69, 194.24],
        ),
        bv(
            7,
            "Text",
            "The results show that the identification accuracy of female participants is higher than that of male participants in every condition we tested.",
            [306.6, 300.0, 557.69, 340.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec!["caption", "caption", "body"],
        "the description joins the caption; the prose far below does not"
    );
}

#[test]
fn caption_label_does_not_take_the_other_column_or_a_full_caption_neighbour() {
    let blocks = vec![
        bv(3, "Caption", "Table 2", [50.0, 100.0, 90.0, 108.0]),
        bv(
            3,
            "Text",
            "Right-hand column text that happens to sit at the same height as the label line.",
            [320.0, 110.0, 560.0, 140.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "body"]);
    let blocks = vec![
        bv(
            3,
            "Caption",
            "Table 1. Characteristics of the sample by condition",
            [50.0, 100.0, 300.0, 108.0],
        ),
        bv(
            3,
            "Text",
            "Participants were recruited online and paid for their time in the two sessions.",
            [50.0, 110.0, 300.0, 140.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec!["caption", "body"],
        "a full caption does not absorb the next paragraph"
    );
}

#[test]
fn caption_two_line_description_is_taken_while_the_sentence_runs_on() {
    let blocks = vec![
        bv(4, "Caption", "Table 3", [50.0, 100.0, 90.0, 108.0]),
        bv(
            4,
            "Text",
            "Correlations between pretest performance and gains in the",
            [50.0, 110.0, 300.0, 118.0],
        ),
        bv(
            4,
            "Text",
            "training group across all executive and visual functions.",
            [50.0, 120.0, 300.0, 128.0],
        ),
        bv(
            4,
            "Text",
            "Body text resumes after the table with a new paragraph of discussion here.",
            [50.0, 130.0, 300.0, 160.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "caption", "caption", "body"]);
}

#[test]
fn caption_description_beside_touching_or_double_spaced_is_taken() {
    // Tseng 2021 p2 (APA): the description starts on the label's line, to its right
    let beside = vec![
        bv(2, "Caption", "Table 1.", [72.0, 100.0, 104.0, 110.0]),
        bv(
            2,
            "Text",
            "Change in mental fatigue scores, task and gaze features for",
            [112.5, 102.6, 540.0, 124.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&beside).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "caption"]);
    // Paradela 2025 p4: the lines touch (gap −2.2 pt)
    let touching = vec![
        bv(4, "Caption", "Table 1", [50.0, 100.0, 80.0, 108.0]),
        bv(
            4,
            "Text",
            "Main characteristics of the identified studies.",
            [50.0, 105.8, 300.0, 116.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&touching)
        .iter()
        .map(|c| c.role)
        .collect();
    assert_eq!(roles, vec!["caption", "caption"]);
    // Serrano-Carot p36: double-spaced manuscript, 26 pt below a 12 pt label line
    let double = vec![
        bv(36, "Caption", "Table 3", [72.0, 100.0, 110.0, 112.0]),
        bv(
            36,
            "Text",
            "Coefficient estimates and 95% credible intervals (in square brackets) for the model.",
            [72.0, 138.0, 540.0, 160.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&double).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "caption"]);
    // but a paragraph 116 pt below stays body
    let far = vec![
        bv(5, "Caption", "Table 1", [72.0, 100.0, 110.0, 112.0]),
        bv(
            5,
            "Text",
            "approximately 10 min per session with the Verbal Span group having slightly longer sessions.",
            [72.0, 228.0, 540.0, 250.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&far).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "body"]);
}

#[test]
fn caption_description_typed_reference_after_the_reference_list_is_taken() {
    // Bediou 2023 p36: an appendix table after the references
    let blocks = vec![
        bv(35, "Text", "References", [50.0, 50.0, 150.0, 62.0]),
        bv(
            35,
            "Text",
            "Adams, A. (2020). A study of things. Journal of Studies, 1, 1-10.",
            [50.0, 70.0, 300.0, 90.0],
        ),
        bv(36, "Caption", "Table 2", [50.0, 100.0, 80.0, 108.0]),
        bv(
            36,
            "Text",
            "Intervention Meta-Analysis Results—Revised",
            [50.0, 110.8, 300.0, 120.0],
        ),
    ];
    let out = classify_document(&blocks);
    assert_eq!(
        out[3].role,
        "caption",
        "{:?}",
        out.iter().map(|c| c.role).collect::<Vec<_>>()
    );
}

#[test]
fn caption_second_block_reach_uses_the_label_line_not_the_description() {
    // Blignaut p10: a 38 pt description, then the section heading "Summary" 72 pt below
    let blocks = vec![
        bv(10, "Caption", "Table 5", [79.44, 357.14, 105.02, 366.51]),
        bv(
            10,
            "Text",
            "Average number of validation points that was included and the average error per",
            [79.44, 367.82, 298.0, 406.35],
        ),
        bv(10, "Text", "Summary", [165.9, 477.98, 211.19, 490.48]),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(&roles[..2], &["caption", "caption"]);
    assert_ne!(
        roles[2], "caption",
        "the heading 72 pt below is not part of the caption"
    );
}

#[test]
fn caption_across_two_columns_above_a_full_width_table() {
    // Kaduk 2023 p12: the caption's left half ends "… explained by", the right half has the same top edge
    let blocks = vec![
        bv(
            12,
            "Caption",
            "Table 2 Accuracy: ANOVA results of the mean distance to target between different subsets division. F: test statistic for hypothesis testing; p-unc: uncorrected p value for determining statistical significance; η2: effect size measure indicating the proportion of variance explained by",
            [51.0, 58.4, 289.2, 101.3],
        ),
        bv(
            12,
            "Text",
            "the independent variable; df: degrees of freedom representing the number of independent observations used to estimate the variance in the data",
            [306.1, 58.4, 544.3, 81.3],
        ),
        bv(
            12,
            "Text",
            "Right column text resumes after the table and continues the discussion of the accuracy results.",
            [306.1, 260.0, 544.3, 290.0],
        ),
    ];
    let mut out = classify_document(&blocks);
    extend_captions_across_columns(&blocks, &[(12, [51.0, 105.0, 544.3, 240.0])], &mut out);
    let roles: Vec<&str> = out.iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "caption", "body"]);
    // a one-column table under the left half: the right column is not joined
    let mut out = classify_document(&blocks);
    extend_captions_across_columns(&blocks, &[(12, [51.0, 105.0, 289.2, 240.0])], &mut out);
    assert_eq!(out[1].role, "body");
}

#[test]
fn an_in_text_reference_with_a_panel_letter_a_comma_or_a_parenthesis_is_no_caption() {
    // v1.2's rows, each a body paragraph a `Text` block carried and this rule stored as a caption
    for t in [
        "Figure 2B shows Model 1's summary SHAP value plot, which explains the relative importance",
        "Figure 3A shows the average distance of the raw eyetracker data and the corrected data",
        "Figure 7a,b show the PoG estimates of one subject (subject 02) when the R-Roll angle is 90",
        "Figure 13, 14, and 15 shows the gaze error of Model 1, true positive rate of Model 2",
        "Figure 2, Panel A shows the overall effectiveness of training on target and transfer",
        "Fig. 8, we show the relative importance of different augmentations for balancing weights.",
        "Fig. 13(a), the iris plane is perpendicular to the gaze ray, with the gaze origin at the iris",
        "Figure 1 (a) shows the setup.",
    ] {
        let wc = t.split_whitespace().count() as u32;
        assert!(!is_caption_text(t, wc), "{t}");
    }
    // a caption's own start after the number, its panel letter or a parenthesis
    for t in [
        "Figure 3f. The excellent levator function group demonstrated a greater Vo",
        "Figure 5a-d. Experiment 2: Correlations",
        "Fig. 1 (A) The deep neural network (MGazeNet) for smartphone gaze tracking.",
        "Figure 1 (color online). Setup of the experiment",
        "Table 1 (continued)",
        "Table 1A Overview of the samples",
        "Table 1Demographic characteristics of the sample",
        "Figure 2a",
        "Fig. 1 8 Mean speed thresholds of the NT 3D-MOT of all athletes",
    ] {
        let wc = t.split_whitespace().count() as u32;
        assert!(is_caption_text(t, wc), "{t}");
    }
    // through the role pass: the paragraph is the body, the caption under the figure a caption
    let blocks = vec![
        bv(4, "Text", "3 Results", [72.0, 20.0, 150.0, 30.0]),
        bv(
            4,
            "Text",
            "Figure 2B shows Model 1's summary SHAP value plot, which explains the relative importance of each feature.",
            [72.0, 40.0, 300.0, 100.0],
        ),
        bv(
            4,
            "Text",
            "Figure 2. (A) The model's SHAP values. (B) The model's precision and recall per class.",
            [72.0, 700.0, 300.0, 730.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["heading", "body", "caption"]);
}
