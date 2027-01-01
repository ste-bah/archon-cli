use super::super::abstract_note;
use super::super::test_support::*;

#[test]
fn a_structured_abstract_s_labels_set_as_headings_keep_it_open() {
    // Young 2015 (Cochrane): 'ABSTRACT', then its labels as headings; BMC: the paper's own 'Background' after it
    let r = run(&[
        row(1, "Heading1", "ABSTRACT"),
        row(1, "Heading2", "Background"),
        row(
            1,
            "Text",
            &words(
                "There is increasing evidence that physical activity supports healthy ageing",
                40,
            ),
        ),
        row(1, "Heading2", "Data collection and analysis"),
        row(
            1,
            "Text",
            &words("Two review authors independently extracted the data", 60),
        ),
        row(1, "Heading2", "Conclusions"),
        row(1, "Text", &words("Working memory training", 30)),
        row(1, "Heading1", "Background"),
        row(1, "Text", &words("Physical activity is", 80)),
    ]);
    assert_eq!(
        r,
        [
            "heading", "heading", "abstract", "heading", "abstract", "heading", "abstract",
            "heading", "body"
        ]
    );
}

#[test]
fn an_abstract_lead_is_the_word_or_the_label_alone() {
    // Attivissimo 2023 (Elsevier): 'A B S T R A C T' as a block, the keywords sidebar, then three short paragraphs
    let r = run(&[
        row(
            1,
            "Text",
            "Performance evaluation of image processing algorithms for eye blinking detection",
        ),
        row(1, "Text", "A B S T R A C T"),
        row(1, "Text", "Keywords:"),
        row(1, "Text", "Image processing Eye blinking"),
        row(
            1,
            "Text",
            &words(
                "The eye is considered a rich source for gathering information",
                51,
            ),
        ),
        row(
            1,
            "Text",
            &words("Nevertheless, accurate, and robust blink estimation", 25),
        ),
        row(1, "Heading1", "1. Introduction"),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "abstract",
            "abstract",
            "heading"
        ]
    );
    // Taeger 2022: a congress volume's 'Abstracts | …' line is no abstract lead
    let r = run(&[
        row(
            1,
            "Text",
            "Abstracts | DGHNOKHC / Otology / Neurootology / Audiology: Neurootology / Vertigo",
        ),
        row(
            1,
            "Text",
            "Taeger, Johannes; Friedrich, Maximilian; Hackenberg, Stephan",
        ),
        row(1, "Heading1", "Introduction"),
    ]);
    assert_eq!(r, ["front-matter", "front-matter", "heading"]);
    assert!(
        abstract_note(
            "Full list of author information is available at the end of the article",
            13
        )
        .is_some()
    );
}

#[test]
fn keywords_after_a_sidebar_s_notes_and_an_abstract_s_split_first_line() {
    // Jung 2015: the unlabelled abstract, the sidebar's dates and correspondence, then 'Keywords'
    let r = run(&[
        row(
            1,
            "Text",
            "Approach to dizziness in the emergency department",
        ),
        sized(
            1,
            &words(
                "Acute dizziness/vertigo is among the most common causes",
                170,
            ),
            1.0,
        ),
        row(
            1,
            "Text",
            "Received: 19 March 2015 Revised: 21 April 2015 Accepted: 21 April 2015",
        ),
        row(1, "Text", "Correspondence to: Ji-Soo Kim"),
        row(1, "Text", "E-mail: jisookim@example.com"),
        row(
            1,
            "Text",
            "Keywords Dizziness; Vertigo; Stroke; Benign paroxysmal positional vertigo",
        ),
        row(2, "Heading1", "INTRODUCTION"),
    ]);
    assert_eq!(r[1], "abstract");
    // Zhang (Han) 2020: 'Summary', the abstract's first line as a block, a sidebar's affiliation, the rest
    let r = run(&[
        row(
            1,
            "Text",
            "Wandering eyes: Eye movements during mind wandering in video lectures",
        ),
        row(1, "Text", "Summary"),
        row(
            1,
            "Text",
            "Video lectures are increasingly prevalent, but they present challenges to learners.",
        ),
        row(
            1,
            "Text",
            "School of Education, University of Michigan, Ann Arbor, Michigan",
        ),
        row(
            1,
            "Text",
            &words("Students' minds often wander, yet we know little", 139),
        ),
        row(1, "Text", "KEYWORDS"),
        row(2, "Heading1", "1 | ATTENTION DURING VIDEO LECTURES"),
    ]);
    assert_eq!(r[2..5], ["abstract", "front-matter", "abstract"]);
    // Bixler 2016: the corresponding author's name at the column's foot, after the abstract
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            &words("Mind wandering is a ubiquitous phenomenon", 220),
        ),
        row(1, "Text", "Robert Bixler"),
        row(2, "Heading1", "1 Introduction"),
    ]);
    assert_eq!(r, ["heading", "abstract", "front-matter", "heading"]);
}

#[test]
fn an_abstract_block_from_the_sidecar_is_the_abstract_and_the_paper_follows() {
    // Babu 2023 (Scientific Reports): the bold abstract, then the introduction without a heading
    let r = run(&[
        row(
            1,
            "Text",
            "Blink rate and facial orientation reveal distinctive patterns of attentional engagement",
        ),
        row(
            1,
            "Text",
            "Pradeep Raj Krishnappa Babu, Vikram Aikat, Geraldine Dawson and Guillermo Sapiro",
        ),
        row(
            1,
            "Abstract",
            &words(
                "Differences in social attention are well-documented in autistic individuals",
                200,
            ),
        ),
        sized(
            1,
            &words("A large body of literature has utilized eye tracking", 122),
            1.0,
        ),
        row(2, "Heading1", "Results"),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "abstract",
            "body",
            "heading"
        ]
    );
}

#[test]
fn a_drop_cap_read_as_margin_text_ends_the_abstract() {
    // Mézière 2023 (Reading Research Quarterly): the abstract, a drop cap 'T' at the page's edge, the introduction
    let r = roles(&[
        (1, "Heading1", "ABSTR ACT".to_string(), 0.0),
        (
            1,
            "Text",
            words("This study examined the potential of eye-tracking", 203),
            0.84,
        ),
        (1, "Text", "T".to_string(), 4.5),
        (
            1,
            "Text",
            "he term reading comprehension is commonly used by reading".to_string(),
            1.0,
        ),
        (
            1,
            "Text",
            "researchers to refer to the sum total of processes that support the".to_string(),
            1.0,
        ),
    ]);
    assert_eq!(r[1], "abstract");
    assert!(matches!(r[2], "margin" | "fragment"), "{r:?}");
    assert_eq!(r[3..], ["body", "body"]);
}

#[test]
fn declarations_under_an_abstract_and_a_study_objectives_lead() {
    // Luchkina 2025 (PMC manuscript): the declarations at the page's foot, each label without a colon
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            &words("Eye-tracking measures, which provide crucial insight", 140),
        ),
        row(1, "Text", "Ethics approval"),
        row(
            1,
            "Text",
            "Research reported in this manuscript included secondary data analyses only and did not require an ethics approval.",
        ),
        row(1, "Text", "Code availability"),
        row(
            1,
            "Text",
            "Analyses code is available on OSF: https://osf.io/xpgkf/files/osfstorage.",
        ),
    ]);
    assert_eq!(
        r[1..],
        [
            "abstract",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter"
        ]
    );
    // Wilkinson 2013 (J Clin Sleep Med): 'Study Objectives:' opens the abstract
    let r = run(&[
        row(
            1,
            "Text",
            "The Accuracy of Eyelid Movement Parameters for Drowsiness Detection",
        ),
        row(
            1,
            "Text",
            &words(
                "Study Objectives: Drowsiness is a major risk factor for motor vehicle",
                90,
            ),
        ),
        row(
            1,
            "Text",
            &words(
                "Results: Ocular variables which measured the average duration",
                120,
            ),
        ),
    ]);
    assert_eq!(r, ["front-matter", "abstract", "abstract"]);
}

#[test]
fn an_abstract_in_a_second_language_is_the_abstract() {
    // Chaves 2020 (Revue européenne de psychologie appliquée): 'A B S T R A C T', then 'R É S U M É'
    let r = run(&[
        row(1, "Heading1", "A B S T R A C T"),
        row(
            1,
            "Text",
            &words("Introduction. One of the most persistent difficulties", 120),
        ),
        row(1, "Heading1", "R É S U M É"),
        row(
            1,
            "Text",
            &words(
                "Introduction. Une des difficultés les plus importantes",
                120,
            ),
        ),
        row(2, "Heading1", "1. Introduction"),
        row(2, "Text", &words("Learning to spell", 80)),
    ]);
    assert_eq!(
        r,
        [
            "heading", "abstract", "heading", "abstract", "heading", "body"
        ]
    );
}

#[test]
fn a_sidebar_note_set_as_a_heading_does_not_close_the_abstract() {
    // D'Mello 2021 (Wiley): the sidebar's 'Funding information' heading read in the middle of the abstract
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            "Of these, mind wandering—when attention shifts away from the current activity to an internal stream of",
        ),
        row(1, "Heading2", "Funding information"),
        row(
            1,
            "Text",
            "NSF, Grant/Award Numbers: DRL 1235958, DRL 1920510",
        ),
        row(
            1,
            "Text",
            &words(
                "thought—is frequent during reading and is negatively related to comprehension",
                60,
            ),
        ),
        row(2, "Heading1", "1 | INTRODUCTION"),
        row(2, "Text", &words("Mind wandering", 60)),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "abstract",
            "heading",
            "front-matter",
            "abstract",
            "heading",
            "body"
        ]
    );
}
