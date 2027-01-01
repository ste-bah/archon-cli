//! Tests of the caption rules: a label closed by a bar, a description opening on the label's line or standing
//! elsewhere in the reading order, an algorithm's or a listing's title, and a figure's caption across two columns.

use super::*;
use crate::paragraphs_sections::classify_document;
use crate::paragraphs_sections::test_support::*;

#[test]
fn caption_label_closed_by_a_bar_is_a_bare_label() {
    // Frontiers and Wiley close the label with a bar ('FIGURE 2 |')
    assert!(is_bare_caption_label("FIGURE 2 |"));
    assert!(is_bare_caption_label("Table 3 |"));
    assert!(!is_bare_caption_label(
        "FIGURE 2 | Study design and timeline"
    ));
    assert!(!is_bare_caption_label("|"));
}

#[test]
fn caption_description_opening_on_the_label_line_is_taken() {
    // van Boxtel 2024 p7: 'FIGURE 2' and its description start on one line; the description's box runs from the
    // label's top at the column's edge (both 45.2, 205.2) down under it
    let blocks = vec![
        bv(7, "Caption", "FIGURE 2", [45.2, 205.2, 86.5, 212.9]),
        bv(
            7,
            "Text",
            "Schematic overview of task sequence. Trials began with a 300 ms fixation cross followed by a 700 ms apprehension phase before audio recordings played.",
            [45.2, 205.2, 289.0, 270.1],
        ),
        bv(
            7,
            "Text",
            "On the web, participants' webcams were used to obtain eye movement recordings at whatever rate the browser allowed during the session.",
            [306.0, 205.2, 549.8, 270.1],
        ),
        bv(
            7,
            "Text",
            "In the lab, AOIs were defined in Experiment Builder, surrounding target and distractor pictures on the screen.",
            [45.2, 297.0, 289.0, 328.4],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec!["caption", "caption", "body", "body"],
        "the description on the label's line is the caption's; the other column at the same height and the prose \
         under it are not"
    );
    // a block level with the label that does not run on under it (one line beside it) is left to the beside rule
    let blocks = vec![
        bv(7, "Caption", "FIGURE 2", [45.2, 205.2, 86.5, 212.9]),
        bv(
            7,
            "Text",
            "A running paragraph of the next column, which starts at the very same height as the label does.",
            [86.0, 205.2, 289.0, 212.9],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(
        roles,
        vec!["caption", "caption"],
        "beside the label: its description"
    );
}

#[test]
fn algorithm_and_listing_titles_are_captions() {
    // Medeiros 2021 p7: an algorithm's title is its caption; its first line is not
    assert!(is_caption_text("Algorithm 2: Face-detect miss", 4));
    assert!(is_caption_text("ALGORITHM 1 Gaze mapping on the device", 6));
    assert!(is_caption_text("Listing 3. The R code of the model", 7));
    assert!(!is_caption_text(
        "Algorithm 2 shows how the face is found when the detector misses it.",
        13
    ));
    assert!(!is_caption_text(
        "Algorithmic fairness was not assessed in this study.",
        8
    ));
    assert!(
        !is_bare_caption_label("Algorithm 2"),
        "an algorithm's label takes no description: the line under it is the algorithm's"
    );
    let blocks = vec![
        bv(
            7,
            "Text",
            "Algorithm 2: Face-detect miss",
            [306.6, 203.5, 415.8, 211.0],
        ),
        bv(
            7,
            "Text",
            "Input: last_face_pos and the current frame",
            [312.0, 214.0, 420.0, 222.0],
        ),
        bv(
            7,
            "Text",
            "Sliding window filters were used as auxiliary models to suppress the noise of the face detector between frames.",
            [50.0, 300.0, 290.0, 340.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "body", "body"]);
}

#[test]
fn a_figure_caption_set_across_two_columns_takes_its_second_half() {
    // Dougherty 2015 p4: the caption under the figure runs on in the right column at the same top edge, in
    // the caption's size (8 pt under a 10 pt body); no table under it
    let cap = "Fig. 1 Panel A plots the Bayes factor for the 12 comparisons that used a passive control. The study \
               label includes days of training for studies";
    let rest = "that included between-groups manipulations of length of training (e.g., Jaeggi et al. 2008. 8d \
                corresponds to the condition in which participants trained for 8 days on n-back)";
    let body = "these findings suggest that the transfer reported in earlier studies depends on the kind of control \
                group the studies used, which the present analysis takes up in detail below.";
    let blocks = vec![
        bvs(4, "Caption", cap, [40.0, 300.0, 290.0, 330.0], 0.8),
        bvs(4, "Text", rest, [306.0, 300.0, 556.0, 320.0], 0.8),
    ];
    let mut out = classify_document(&blocks);
    extend_captions_across_columns(&blocks, &[], &mut out);
    assert_eq!(out[1].role, "caption");
    // the other column's paragraph at the same height in the body's size, a capital opening, or beside a bare label,
    // stays body
    for (rel, text, label, x1) in [(1.0, body, cap, 290.0), (0.8, rest, "Table 4", 80.0)] {
        let blocks = vec![
            bvs(4, "Caption", label, [40.0, 300.0, x1, 330.0], 0.8),
            bvs(4, "Text", text, [306.0, 300.0, 556.0, 320.0], rel),
        ];
        let mut out = classify_document(&blocks);
        extend_captions_across_columns(&blocks, &[], &mut out);
        assert_eq!(out[1].role, "body", "{label} | {rel}");
    }
    let capital = "Participants in the control group were asked not to change their lifestyle over the six months \
                   of the study, and none of them reported doing so at the end.";
    let blocks = vec![
        bvs(4, "Caption", cap, [40.0, 300.0, 290.0, 330.0], 0.8),
        bvs(4, "Text", capital, [306.0, 300.0, 556.0, 320.0], 0.8),
    ];
    let mut out = classify_document(&blocks);
    extend_captions_across_columns(&blocks, &[], &mut out);
    assert_eq!(out[1].role, "body");
}

#[test]
fn a_bare_label_takes_its_description_where_it_stands_not_only_next_in_order() {
    // Benedetto 2015 p4: 'Table 1' and its title under it, the right column's text read between them
    let blocks = vec![
        bv(4, "Caption", "Table 1", [42.58, 602.15, 65.06, 608.52]),
        bv(
            4,
            "Text",
            "Regarding the perceived task load, reading with Spritz was perceived to be more demanding than reading in the traditional way.",
            [311.53, 88.45, 562.59, 117.33],
        ),
        bv(
            4,
            "Text",
            "Means and standard deviations (italic) for each of the dependent variables and experimental conditions.",
            [42.52, 610.71, 353.61, 617.08],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "body", "caption"]);
    // Redick 2012 p6: the description beside 'Figure 4.', read before it
    let blocks = vec![
        bv(
            6,
            "Text",
            "Four possible outcomes of current study. RAPM = Raven Advanced Progressive Matrices.",
            [166.51, 343.47, 465.97, 353.87],
        ),
        bv(6, "Caption", "Figure 4.", [128.07, 345.47, 158.51, 352.7]),
        bv(
            6,
            "Text",
            "Dual n-back practice causes specific improvements in fluid intelligence, whereas visual search practice does not.",
            [48.0, 384.71, 288.08, 612.94],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "caption", "body"]);
}

#[test]
fn words_of_a_line_that_read_as_a_label_take_no_paragraph_and_a_described_label_no_heading() {
    // Schwaighofer 2015 p19: 'Supervision. As' | 'Table 4' | 'shows,' cut from one line; the paragraph whose
    // first line that is starts at the column's edge, left of the 'label': no description of it
    let para = "supervision explained variability in transfer effects to verbal and visuospatial WM. Supervision was \
                a significant moderator of transfer effects to verbal WM.";
    let blocks = vec![
        bv(
            19,
            "Text",
            "Supervision. As",
            [59.75, 590.62, 134.41, 599.95],
        ),
        bv(19, "Text", "Table 4", [150.41, 590.86, 181.58, 599.92]),
        bv(19, "Text", "shows,", [197.57, 590.86, 224.85, 599.92]),
        bv(19, "Text", para, [47.85, 590.86, 286.91, 731.44]),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles[3], "body");
    // Dewi 2022 p8: the label's caption follows it on its line; the heading under them stays a heading
    let blocks = vec![
        bv(8, "Caption", "Figure 5.", [167.53, 513.87, 201.31, 522.55]),
        bv(
            8,
            "Caption",
            "Figure 5. Eye blink detection flowchart.",
            [166.39, 513.87, 323.24, 525.73],
        ),
        bv(
            8,
            "SectionHeader",
            "3. Results",
            [166.39, 536.43, 210.69, 546.13],
        ),
        bv(
            8,
            "Text",
            "Table 3 summarizes the statistics for the predictions and test sets of video 1, video 2 and video 3 in this study.",
            [165.9, 548.62, 561.01, 750.12],
        ),
    ];
    let roles: Vec<&str> = classify_document(&blocks).iter().map(|c| c.role).collect();
    assert_eq!(roles, vec!["caption", "caption", "heading", "body"]);
}
