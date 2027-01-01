use super::super::abstract_note;
use super::super::test_support::*;

#[test]
fn keyword_terms_on_rows_of_their_own() {
    // Corbett 2015 (JAMDA): the sidebar's 'Keywords' and one term per row, read inside the abstract
    let r = run(&[
        row(1, "Heading1", "A B S T R A C T"),
        row(1, "Text", "Keywords"),
        row(1, "Text", "Cognitive training"),
        row(1, "Text", "cognition"),
        row(1, "Text", "dementia"),
        row(
            1,
            "Text",
            &words(
                "Introduction: Cognitive training offers a potential approach",
                60,
            ),
        ),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "abstract"
        ]
    );
}

#[test]
fn an_address_a_funding_sentence_and_a_note_heading_s_answer() {
    // Nascimento 2025: the corresponding author's address, then 'Conflict of interest:' as a heading and 'none.'
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            "Of these, mind wandering—when attention shifts away from the current activity to an internal stream of",
        ),
        row(
            1,
            "Text",
            "Estrada dos Crisântemos, 18, Santa Maria Zip code: 06150-540 - Osasco, SP, Brazil Phone: (55 11) 97964-1461",
        ),
        row(1, "Heading2", "Conflict of interest:"),
        row(1, "Text", "none."),
        row(1, "Text", &words("thought—is frequent during reading", 60)),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "abstract",
            "front-matter",
            "heading",
            "front-matter",
            "abstract"
        ]
    );
    // Redick 2013 (APA): the funding note at the column's foot
    assert!(
        abstract_note(
            &words(
                "The research was conducted with support by Office of Naval Research Grant",
                104
            ),
            104
        )
        .is_some()
    );
}

#[test]
fn second_round_cases_from_the_third_sample() {
    // Chaves 2020: the French 'R É S U M É' label after the English abstract
    let r = run(&[
        row(1, "Text", "A B S T R A C T"),
        row(
            1,
            "Text",
            &words(
                "Introduction. – One of the most persistent difficulties",
                120,
            ),
        ),
        row(1, "Text", "R É S U M É"),
        row(
            1,
            "Text",
            &words("Introduction. – Une des difficultés", 120),
        ),
        row(2, "Heading1", "1. Introduction"),
    ]);
    assert_eq!(
        r[..4],
        ["front-matter", "abstract", "front-matter", "abstract"]
    );
    // Akgül 2026: 'Abstract— While …' read after the introduction's heading on the first page
    let r = run(&[
        row(
            1,
            "Text",
            "Investigating Bias and Fairness in Appearance-based Gaze Estimation",
        ),
        row(1, "Heading1", "I. INTRODUCTION"),
        row(1, "Text", &words("Gaze provides a fundamental window", 43)),
        row(
            1,
            "Text",
            &words("Abstract— While appearance-based gaze estimation", 136),
        ),
        row(
            1,
            "Text",
            "(Gap 1). This is concerning because many high-stake ap-",
        ),
        row(2, "Text", &words("Abstract tasks were", 50)),
    ]);
    // the abstract is its block alone: the other column's lines after it are body
    assert_eq!(r[1..], ["heading", "body", "abstract", "body", "body"]);
    // Vartanian 2016 (after a cover): the title read as a heading, then the unlabelled abstract and keywords
    let r = run(&[
        row(
            1,
            "FrontMatter",
            "To link to this article: https://doi.org/10.1037/mil0000125",
        ),
        row(
            2,
            "Heading1",
            "3D Multiple Object Tracking Boosts Working Memory Span: Implications for Cognitive Training",
        ),
        row(2, "Text", "Defence Research and Development Canada,"),
        row(
            2,
            "Text",
            &words(
                "Recently, there has been much theoretical and applied interest",
                135,
            ),
        ),
        row(
            2,
            "Text",
            "Keywords: working memory, cognitive training, attention",
        ),
        row(2, "Text", &words("Defined as a multicomponent system", 80)),
    ]);
    assert_eq!(r[3..], ["abstract", "front-matter", "body"]);
    // Corbett 2015: the Elsevier copyright line with its © read as 'Ó'
    assert!(
        abstract_note(
            "Ó 2015 AMDA e The Society for Post-Acute and Long-Term Care Medicine.",
            12
        )
        .is_some()
    );
}

#[test]
fn a_rotated_spaced_label_and_a_footer_domain_are_not_the_abstract() {
    // Wilkinson 2013: the rotated 'SCIENTIFIC INVESTIGATIONS' read between the abstract's columns, at a large size
    let r = run(&[
        row(
            1,
            "Text",
            "The Accuracy of Eyelid Movement Parameters for Drowsiness Detection",
        ),
        sized(
            1,
            &words(
                "Study Objectives: Drowsiness is a major risk factor for motor vehicle",
                62,
            ),
            0.9,
        ),
        sized(1, "S C I E N T I F I C I N V E S T I G AT I O N S", 1.4),
        sized(
            1,
            &words(
                "Methods: In this study, eye movement parameters were measured",
                102,
            ),
            0.9,
        ),
        sized(
            1,
            &words(
                "Results: Ocular variables which measured the average duration",
                120,
            ),
            0.9,
        ),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "abstract",
            "front-matter",
            "abstract",
            "abstract"
        ]
    );
    // D'Mello 2021: the journal's address at the page's foot
    assert!(abstract_note("wileyonlinelibrary.com/journal/lnc3", 1).is_some());
}

#[test]
fn the_fourth_sample_s_declaration_notes() {
    for t in [
        "Informed Consent: Informed consent was obtained from all individual participants included in the study.",
        "Authors’ contributions; Peter Finn designed the study, wrote the manuscript, and conducted the data analysis.",
        "Ethical Approval: All procedures performed in studies involving human participants were in accordance with the ethical standards.",
        "Preregistration Link: https://osf.io/abwms",
    ] {
        assert!(
            abstract_note(t, t.split_whitespace().count() as u32).is_some(),
            "{t}"
        );
    }
}

#[test]
fn the_fourth_sample_s_other_failures() {
    // Bott 2017 (Frontiers): the article type 'METHODS' as the page's first row, then the structured abstract
    let r = run(&[
        row(1, "Heading1", "METHODS"),
        row(
            1,
            "Text",
            "published: 28 June 2017 doi: 10.3389/fnins.2017.00370",
        ),
        row(
            1,
            "Text",
            "Web Camera Based Eye Tracking to Assess Visual Memory on a Visual Paired Comparison Task",
        ),
        row(
            1,
            "Text",
            &words(
                "Background: Web cameras are increasingly part of the standard hardware",
                40,
            ),
        ),
        row(
            1,
            "Text",
            "Edited by: O’Dhaniel A. Mullette-Gillman, National University of Singapore, Singapore",
        ),
        row(
            1,
            "Text",
            &words("Objective: This study investigated a novel methodology", 60),
        ),
        row(
            1,
            "Text",
            "Keywords: web-camera, eye tracking, visual paired comparison",
        ),
        row(2, "Heading1", "INTRODUCTION"),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "front-matter",
            "abstract",
            "front-matter",
            "abstract",
            "front-matter",
            "heading"
        ]
    );
    // Foroughi 2016 (PNAS): a summary set smaller than the body, keywords without a label, an epigraph at its size
    let r = run(&[
        row(1, "Text", "Placebo effects in cognitive training"),
        sized(
            1,
            &words(
                "Although a large body of research shows that general cognitive ability",
                155,
            ),
            0.89,
        ),
        row(
            1,
            "Text",
            "| cognitive training | brain training | fluid intelligence",
        ),
        sized(
            1,
            &words(
                "What’s more, working memory is directly related to intelligence",
                17,
            ),
            0.89,
        ),
        sized(
            1,
            &words(
                "brain-training industry suggests that cognitive training",
                181,
            ),
            1.0,
        ),
    ]);
    assert_eq!(r[1..4], ["abstract", "front-matter", "body"]);
    // Owen 2010 (PMC copy of a Nature letter): the letter under 'Abstract', its second paragraph running on to page 2;
    // the contributions under their label
    let mut para2 = words(
        "To investigate whether regular brain training leads to any improvement",
        97,
    );
    para2.push_str(" and logged on to the");
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            &words(
                "Brain training, or the quest for improved cognitive function",
                179,
            ),
        ),
        row(1, "Text", &para2),
        row(1, "Text", "Author Contributions"),
        row(
            1,
            "Text",
            &words(
                "A.M.O. co-designed the study, co-designed the training tasks",
                284,
            ),
        ),
        row(
            2,
            "Text",
            &words("BBC website to practise six training tasks", 170),
        ),
        row(
            2,
            "Text",
            &words("Of 52,617 participants aged 18 to 60", 300),
        ),
        row(
            2,
            "Text",
            &words("Numerically, Experimental group 1 improved", 320),
        ),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "abstract",
            "body",
            "front-matter",
            "front-matter",
            "body",
            "body",
            "body"
        ]
    );
    assert!(abstract_note("To cite: García-Baos A, D’Amelio T, Oliveira I, et al. Novel interactive eye-tracking game", 14).is_some());
}

#[test]
fn the_fifth_sample_s_disclaimer_and_keywords_heading() {
    // Van Vleet 2016 (PMC): the publisher's disclaimer at the page's foot
    let t = words(
        "Publisher's Disclaimer: This is a PDF file of an unedited manuscript that has been accepted",
        70,
    );
    assert!(abstract_note(&t, 70).is_some());
    // Novack 2025 (PMC): 'Keywords' set as a heading on the next page, its terms under it
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            &words(
                "The NIH Baby Toolbox is a comprehensive battery of assessments",
                160,
            ),
        ),
        row(2, "Heading2", "Keywords"),
        row(
            2,
            "Text",
            "Infancy; early childhood; cognitive development; developmental assessment; Baby Toolbox; eye-tracking",
        ),
        row(2, "Heading1", "1.1 Introduction"),
    ]);
    assert_eq!(r[1..4], ["abstract", "heading", "front-matter"]);
}
