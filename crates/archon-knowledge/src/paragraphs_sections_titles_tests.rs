//! Tests of the heading text patterns and the heading levels they lead to.

use super::*;
use crate::paragraphs_sections::test_support::*;
use crate::paragraphs_sections::{
    classify_document, heading_levels, is_folio, is_margin, is_reference_label,
};

#[test]
fn heading_patterns() {
    assert_eq!(numbered_depth("2.4 Datasets"), Some(2));
    assert_eq!(numbered_depth("3 Method"), Some(1));
    assert_eq!(numbered_depth("1.1.2. Deep title"), Some(3));
    assert_eq!(
        numbered_depth("2024 was a year"),
        None,
        "a number followed by prose is not a heading"
    );
    assert_eq!(numbered_depth("[12] Smith"), None);
    assert_eq!(numbered_depth("0 T"), None, "an axis tick is not a heading");
    assert_eq!(
        numbered_depth("5 Yes 3 No"),
        None,
        "a table row is not a heading"
    );
    assert_eq!(
        numbered_depth("13 No mTBI symptoms 10 Healthy controls"),
        None
    );
    assert_eq!(
        numbered_depth("3.2 Study 2"),
        Some(2),
        "a trailing integer is fine"
    );
    assert_eq!(
        text_heading_level(
            "9 Electrical and Computer Engineering, Princeton University,",
            8
        ),
        None,
        "a numbered affiliation footnote is not a heading"
    );
    assert!(!looks_like_title(
        "AND ANOOPUM S. GUPTA 6 , (Member, IEEE)",
        7
    ));
    // A single-integer candidate must open a section; a dotted one is trusted.
    let single = vec![
        bv(
            4,
            "SectionHeader",
            "4 Errors (cm)",
            [72.0, 10.0, 150.0, 20.0],
        ),
        bv(4, "Text", "1.2", [72.0, 30.0, 90.0, 40.0]),
        bv(4, "Text", "0.8", [72.0, 42.0, 90.0, 52.0]),
        bv(4, "Text", "2.1", [72.0, 54.0, 90.0, 64.0]),
        bv(
            5,
            "SectionHeader",
            "4 Experiments and results",
            [72.0, 10.0, 200.0, 20.0],
        ),
        bv(5, "SectionHeader", "4.1 Setup", [72.0, 30.0, 150.0, 40.0]),
        bv(
            5,
            "Text",
            "All experiments ran on the same workstation with the settings listed in the table.",
            [72.0, 50.0, 300.0, 80.0],
        ),
    ];
    assert_eq!(
        heading_levels(&single),
        vec![None, None, None, None, Some(1), Some(2), None]
    );
    assert_eq!(
        numbered_depth("2 A"),
        None,
        "a panel label is not a heading"
    );
    assert!(!looks_like_title("*CORRESPONDENCE", 1));
    assert!(!looks_like_title("†Equal contribution", 2));
    assert!(is_spaced_small_caps("I NTRODUCTION"));
    assert!(is_spaced_small_caps("R EFERENCES"));
    assert!(!is_spaced_small_caps("A classic result"));
    assert_eq!(normalize_heading("I NTRODUCTION"), "INTRODUCTION");
    assert_eq!(normalize_heading("R ELATED W ORK"), "RELATED WORK");
    assert_eq!(normalize_heading("A B S T R A C T"), "ABSTRACT");
    assert!(is_abstract_heading("A B S T R A C T"));
    assert!(is_structured_abstract_lead(
        "Objective: To explore the potential of AI-based eye tracking"
    ));
    assert!(is_structured_abstract_lead(
        "Purpose: The anticipation of upcoming linguistic information"
    ));
    assert!(!is_structured_abstract_lead(
        "Objectives were measured at baseline and after training."
    ));
    assert_eq!(
        numbered_depth("3 mm of travel"),
        None,
        "lower-case title is prose"
    );
    assert_eq!(text_heading_level("M ETHOD", 2), Some(1));
    assert_eq!(
        text_heading_level("RMSE", 1),
        None,
        "a short caps label is not a heading"
    );
    assert!(
        !looks_like_title("13.25 (5.09)", 2),
        "statistics in a big font are not a title"
    );
    assert!(!looks_like_title("20 1242 (332) 20 1285 (304)", 6));
    assert!(
        !looks_like_title("R W W R G", 5),
        "single letters are not words"
    );
    assert!(
        !looks_like_title("China", 1),
        "a short single word is a label"
    );
    assert!(
        !looks_like_title("AUC ROC = 0.733", 4),
        "an equation is not a title"
    );
    assert!(
        !looks_like_title("www.nature.com/scientificreports", 1),
        "a URL is a running head"
    );
    assert!(
        !looks_like_title("0.539 virtual", 2),
        "a digit-led unnumbered line is a cell"
    );
    assert!(
        !looks_like_title("Lymeus, Lundgren, and Hartig (2017)", 5),
        "a citation is not a title"
    );
    assert!(looks_like_title("Discussion", 1));
    assert!(looks_like_title("1.3. State of the Art", 5));
    assert!(looks_like_title("III. R ESULTS & D ISCUSSION", 5));
    assert!(looks_like_title(
        "4.2 Comparison of gaze tracking software",
        6
    ));
    let big = vec![
        bv(
            2,
            "SectionHeader",
            "13.25 (5.09)",
            [72.0, 10.0, 150.0, 20.0],
        ),
        bv(
            2,
            "Text",
            "Body text after a numeric cell set in a large font, many words.",
            [72.0, 50.0, 300.0, 80.0],
        ),
    ];
    assert_eq!(
        heading_levels(&big),
        vec![None, None],
        "a SectionHeader block must still look like a title"
    );
    assert_eq!(
        text_heading_level("INTRODUCTION", 1),
        Some(1),
        "one long caps word is"
    );
    assert_eq!(text_heading_level("GAZE ERROR", 2), Some(1));
    // Two caps labels in a row followed by body text: a heading and its sub-heading
    // look exactly like this, so both are kept (the chain ends on a paragraph); the
    // same two labels followed by a cell are both demoted.
    let seq = vec![
        bv(2, "Text", "GAZE ERROR", [72.0, 10.0, 150.0, 20.0]),
        bv(2, "Text", "HEAD POSE", [72.0, 30.0, 150.0, 40.0]),
        bv(
            2,
            "Text",
            "Body text follows the second label with enough words to count as a paragraph here.",
            [72.0, 50.0, 300.0, 80.0],
        ),
    ];
    let lv = heading_levels(&seq);
    assert_eq!(lv, vec![Some(1), Some(1), None]);
    let c = classify_document(&seq);
    assert_eq!(
        c.iter().map(|x| x.role).collect::<Vec<_>>(),
        vec!["heading", "heading", "body"]
    );
    assert_eq!(c[2].section_path, "HEAD POSE");
    let labels = vec![
        bv(2, "Text", "GAZE ERROR", [72.0, 10.0, 150.0, 20.0]),
        bv(2, "Text", "HEAD POSE", [72.0, 30.0, 150.0, 40.0]),
        bv(2, "Text", "3.61 (0.4)", [72.0, 50.0, 120.0, 60.0]),
    ];
    assert_eq!(heading_levels(&labels), vec![None, None, None]);
    // Canonical section titles are headings in any case and numbering, even in a
    // manuscript whose extractor found no SectionHeader blocks at all.
    assert!(looks_like_title("Method", 1));
    assert!(looks_like_title("Results", 1));
    assert!(is_canonical_section_title("Materials and Methods"));
    assert!(is_canonical_section_title("2. MATERIALS AND METHODS"));
    assert!(!is_canonical_section_title("Not specified"));
    assert_eq!(text_heading_level("Introduction", 1), Some(1));
    assert_eq!(text_heading_level("General Discussion", 2), Some(1));
    let manuscript = vec![
        bv(2, "Text", "Abstract", [287.0, 72.0, 325.0, 87.0]),
        bv(
            2,
            "Text",
            "Webcam eye tracking was validated against a research-grade tracker in forty adults.",
            [72.0, 100.0, 500.0, 130.0],
        ),
        bv(3, "Text", "Introduction", [72.0, 72.0, 140.0, 87.0]),
        bv(
            3,
            "Text",
            "Eye tracking has become a standard tool in the behavioural sciences over the last decade.",
            [72.0, 100.0, 500.0, 130.0],
        ),
        bv(4, "Text", "Method", [72.0, 72.0, 110.0, 87.0]),
        bv(4, "Text", "Participants", [72.0, 92.0, 130.0, 105.0]),
        bv(
            4,
            "Text",
            "Forty adults with normal or corrected vision took part after giving informed consent.",
            [72.0, 110.0, 500.0, 140.0],
        ),
    ];
    let c = classify_document(&manuscript);
    assert_eq!(
        c.iter().map(|x| x.role).collect::<Vec<_>>(),
        vec![
            "heading", "abstract", "heading", "body", "heading", "heading", "body"
        ]
    );
    assert_eq!(c[6].section_path, "Participants");
    // Badges, licence lines, affiliations and bracketed citations title nothing.
    assert!(!looks_like_title("OPEN ACCESS", 2));
    assert!(!looks_like_title("RESEARCH ARTICLE", 2));
    assert!(!looks_like_title(
        "This is an open access article under the CC BY-NC license",
        11
    ));
    assert!(!looks_like_title("EYEDIAP [12]", 2));
    assert!(!looks_like_title(
        "1 Department of Electronic Technology, China Maritime Police Academy",
        9
    ));
    assert!(!looks_like_title("Uppsala University", 2));
    // A label followed by its column of cells opens no section; a heading followed by
    // a folio and then a paragraph does.
    let cell = vec![
        bv(
            3,
            "SectionHeader",
            "Cognitive status",
            [72.0, 10.0, 150.0, 20.0],
        ),
        bv(3, "Text", "healthy adults", [72.0, 30.0, 150.0, 40.0]),
        bv(
            3,
            "Text",
            "heart failure patients",
            [72.0, 42.0, 150.0, 52.0],
        ),
        bv(
            3,
            "Text",
            "mixed clinical sample",
            [72.0, 54.0, 150.0, 64.0],
        ),
        bv(
            3,
            "SectionHeader",
            "Model Performance",
            [72.0, 80.0, 150.0, 90.0],
        ),
        bv(3, "Text", "312", [300.0, 760.0, 310.0, 770.0]),
        bv(
            4,
            "Text",
            "The model reached its best score on the held-out set after twelve epochs of training.",
            [72.0, 50.0, 300.0, 80.0],
        ),
    ];
    assert_eq!(
        heading_levels(&cell),
        vec![None, None, None, None, Some(2), None, None]
    );
    // A heading followed by its sub-heading and then body: both open sections. Three
    // labels in a row followed by a cell: none does.
    let nested = vec![
        bv(
            5,
            "SectionHeader",
            "Proposed method",
            [72.0, 10.0, 150.0, 20.0],
        ),
        bv(
            5,
            "SectionHeader",
            "Feature extraction",
            [72.0, 30.0, 150.0, 40.0],
        ),
        bv(5, "Text", "Eye", [72.0, 50.0, 90.0, 60.0]),
        bv(
            5,
            "Text",
            "regions are cropped from every frame and normalised before the network sees them.",
            [72.0, 50.0, 300.0, 80.0],
        ),
        bv(6, "SectionHeader", "Exposure", [72.0, 10.0, 150.0, 20.0]),
        bv(
            6,
            "SectionHeader",
            "Exercise Duration",
            [72.0, 30.0, 150.0, 40.0],
        ),
        bv(
            6,
            "SectionHeader",
            "Cognitive status",
            [72.0, 50.0, 150.0, 60.0],
        ),
        bv(6, "Text", "healthy adults", [72.0, 70.0, 150.0, 80.0]),
    ];
    assert_eq!(
        heading_levels(&nested),
        vec![Some(2), Some(2), None, None, None, None, None, None]
    );
    // An abstract without a surviving closing heading ends after the next page.
    let abs = vec![
        bv(1, "SectionHeader", "Abstract", [72.0, 10.0, 150.0, 20.0]),
        bv(
            1,
            "Text",
            "We measured gaze in forty adults with a webcam and report the error.",
            [72.0, 50.0, 300.0, 80.0],
        ),
        bv(
            2,
            "Text",
            "Second-page continuation of the abstract text is still abstract material here.",
            [72.0, 50.0, 300.0, 80.0],
        ),
        bv(
            3,
            "Text",
            "Third-page prose can no longer be the abstract and is body text of the paper.",
            [72.0, 50.0, 300.0, 80.0],
        ),
    ];
    let roles: Vec<&str> = classify_document(&abs).iter().map(|x| x.role).collect();
    assert_eq!(roles, vec!["heading", "abstract", "abstract", "body"]);
    // A text that recurs on three pages is a running head, wherever it sits.
    let stamp = vec![
        bv(
            1,
            "SectionHeader",
            "Author Manuscript",
            [72.0, 10.0, 200.0, 20.0],
        ),
        bv(
            1,
            "Text",
            "Enough words here to look like the body of a section opened by the stamp above it.",
            [72.0, 50.0, 300.0, 80.0],
        ),
        bv(
            2,
            "SectionHeader",
            "Author Manuscript",
            [72.0, 10.0, 200.0, 20.0],
        ),
        bv(
            2,
            "Text",
            "Enough words here to look like the body of a section opened by the stamp above it.",
            [72.0, 50.0, 300.0, 80.0],
        ),
        bv(
            3,
            "SectionHeader",
            "Author Manuscript",
            [72.0, 10.0, 200.0, 20.0],
        ),
        bv(
            3,
            "Text",
            "Enough words here to look like the body of a section opened by the stamp above it.",
            [72.0, 50.0, 300.0, 80.0],
        ),
    ];
    assert!(heading_levels(&stamp).iter().all(|l| l.is_none()));
    assert!(!looks_like_title(
        "virtual virtual virtual virtual virtual",
        5
    ));
    assert!(!looks_like_title("none participant participant", 3));
    assert_eq!(
        text_heading_level("R = (X T · X) -1 · X T · C", 10),
        None,
        "a caps equation is not a heading"
    );
    assert!(looks_like_title("Results and Discussion", 3));
    assert_eq!(text_heading_level("RESULTS AND DISCUSSION", 3), Some(1));
    assert_eq!(
        text_heading_level("We found that the effect held.", 6),
        None,
        "a sentence is not a heading"
    );
    assert_eq!(
        text_heading_level("Participants", 1),
        Some(1),
        "a canonical section title is a candidate whatever its case"
    );
    assert_eq!(
        text_heading_level("Density", 1),
        None,
        "a capitalised word is not a heading"
    );
    assert!(is_reference_heading("R EFERENCES"));
    assert!(is_reference_heading("5. Bibliography"));
    assert!(is_reference_heading("Works Cited"));
    assert!(is_reference_heading("Literature Cited"));
    assert!(is_reference_heading("Literatur"));
    assert!(is_reference_heading("REFERENCES AND NOTES"));
    assert!(!is_reference_heading("Reference System"));
    assert!(is_abstract_heading("Abstract"));
    assert!(is_reference_label("[17]"));
    assert!(!is_reference_label("[17] Smith et al."));
    assert!(is_folio("1426"));
    assert!(!is_folio("14265"));
    assert!(is_margin([8.4, -1.4, 42.5, 9.1], 1));
    assert!(
        is_margin([26.0, 500.0, 30.0, 610.0], 3),
        "narrow tall stamp"
    );
    assert!(!is_margin([72.0, 100.0, 300.0, 140.0], 40));
}

#[test]
fn a_line_of_authors_names_is_no_title() {
    // Chang 2012's corrigendum, its marks joined (8 words) and set apart (v1, 13 words); a letter mark
    // ('Etniern', Elsevier's corresponding-author mark read as 'n'); a running head's names after its page number
    for t in [
        "Y.K. Chang1, J.D. Labban, J.I. Gapin2, J.L. Etniern",
        "Y.K. Chang 1 , J.D. Labban, J.I. Gapin 2 , J.L. Etnier n",
        "2 C.-S. Chen and G. A. Brat",
        "Chi-Sheng Chen1 and Gabriel A. Brat1,2",
        "Y.K. CHANG AND J.D. LABBAN",
        "A. Smitha, B. van der Berg & C. Jones*",
    ] {
        assert!(is_byline(t), "{t}");
        assert!(
            !looks_like_title(t, t.split_whitespace().count() as u32),
            "{t}"
        );
    }
    // titles that list things, a single name, names with neither initials nor marks (not told apart from a title)
    for t in [
        "Results and Discussion",
        "Visual Search, Visual Attention",
        "Study 1, Study 2",
        "2 Methods and Results",
        "COVID-19 and Eye Tracking",
        "Phase I, Phase II",
        "A. Participants",
        "Zeynep Gunes Ozkan, Rei Yasuda",
    ] {
        assert!(!is_byline(t), "{t}");
    }
    assert!(looks_like_title("Visual Search, Visual Attention", 4));
}
