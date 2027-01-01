use super::test_support::*;
use super::*;

#[test]
fn a_cover_sheet_moves_the_first_page_rules_to_the_paper_s_first_page() {
    // Taylor & Francis's sheet is FrontMatter from the sidecar; the paper's title and authors on page 2
    // are front matter, and its abstract lead there opens the abstract (Stevenson 2018)
    let r = run(&[
        row(
            1,
            "FrontMatter",
            "Attention Restoration Theory II: a systematic review",
        ),
        row(
            1,
            "FrontMatter",
            "To link to this article: https://doi.org/10.1080/10937404.2018.1505571",
        ),
        row(
            2,
            "Text",
            "Attention Restoration Theory II: a systematic review to clarify attention processes",
        ),
        row(
            2,
            "Text",
            "Matt P. Stevenson, Theresa Schilhab and Peter Bentsen",
        ),
        row(
            2,
            "Text",
            &words("ABSTRACT Attention Restoration Theory predicts", 60),
        ),
        row(2, "Heading1", "Introduction"),
        row(2, "Text", &words("Exposure to natural environments", 40)),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "abstract",
            "heading",
            "body"
        ]
    );
    assert_eq!(
        content_pages_of(&[(1, "FrontMatter"), (2, "Text"), (3, "Text")]),
        (2, 3)
    );
    assert_eq!(content_pages_of(&[(1, "Text"), (3, "Text")]), (1, 3));
}

fn content_pages_of(pages: &[(u32, &'static str)]) -> (u32, u32) {
    let views: Vec<BlockView<'_>> = pages
        .iter()
        .map(|(page, bt)| BlockView {
            page: *page,
            block_type: bt,
            text: "some words here",
            bbox: [0.0; 4],
            word_count: 3,
            rel_size: 0.0,
        })
        .collect();
    content_pages(&views)
}

#[test]
fn an_abstract_on_a_title_page_s_next_page_is_found() {
    // Astor 2025: a manuscript's title page, then 'Abstract: …' on page 2 with no heading read
    let r = run(&[
        row(
            1,
            "Text",
            "Toward Scalable Eye-Tracking: Validating the Nexus Webcam-Based System",
        ),
        row(
            1,
            "Text",
            "Kim Astor, Department of Psychology, Uppsala University, Sweden",
        ),
        row(
            2,
            "Text",
            &words("Abstract: Webcam eye tracking promises", 50),
        ),
        row(3, "Text", &words("Eye tracking has long been", 50)),
    ]);
    assert_eq!(r, ["front-matter", "front-matter", "abstract", "abstract"]);
}

#[test]
fn notes_in_the_abstract_are_front_matter_and_the_abstract_ends_at_them() {
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(1, "Text", &words("Eye tracking is widely used", 80)),
        row(
            1,
            "Text",
            "Keywords Eye-tracking · Smartphone · Data quality",
        ),
        row(
            1,
            "Text",
            "Computer vision · Depressive symptoms · Mass-Spring- Damper · machine learning · intelligent user interfaces",
        ),
        row(1, "Text", "© The Psychonomic Society, Inc. 2025"),
        row(
            1,
            "Text",
            "Accepted: 16 May 2025 / Published online: 18 June 2025",
        ),
        row(
            1,
            "Text",
            "1 School of Public Health, Lanzhou University, Lanzhou, China",
        ),
        row(1, "Text", "Keywords"),
        row(
            1,
            "Text",
            "interventions; impulsivity; self-control; impulse control; discounting; review",
        ),
        row(
            1,
            "Text",
            &words("Human eyes rotate three to five times", 60),
        ),
        row(1, "Text", "zhiguo.wang@example.com"),
        row(1, "Text", "B Zeynep Gunes Ozkan"),
        row(2, "Text", &words("Sampling rates differ", 40)),
        row(2, "Text", "and so on"),
        row(2, "Heading1", "Methods"),
        row(2, "Text", &words("Participants read", 40)),
    ]);
    // after the end, a name on the first page is front matter (Angele 2025) and a short row later a fragment
    assert_eq!(
        r,
        [
            "heading",
            "abstract",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "body",
            "front-matter",
            "front-matter",
            "body",
            "fragment",
            "heading",
            "body"
        ]
    );
}

#[test]
fn keywords_printed_beside_the_abstract_come_after_it_and_are_front_matter() {
    // Stevenson 2018 (Taylor & Francis): 'ABSTRACT' and 'KEYWORDS' side by side; the terms follow the abstract
    let r = run(&[
        row(2, "Heading1", "ABSTRACT"),
        row(2, "Text", "KEYWORDS"),
        row(
            2,
            "Text",
            &words("Attention Restoration Theory (ART) predicts", 265),
        ),
        row(2, "Text", "Executive functions;"),
        row(
            2,
            "Text",
            "greenspace; mental fatigue; restorative environments",
        ),
        row(2, "Heading1", "Introduction"),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "front-matter",
            "abstract",
            "front-matter",
            "front-matter",
            "heading"
        ]
    );
}

#[test]
fn a_note_at_a_column_s_foot_does_not_end_an_abstract_that_carries_on() {
    // Bastani 2025: the licence block at the foot of the left column, the abstract's sentence goes on in the right
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            "Introduction: Benign paroxysmal positional vertigo is common. Results: All participants performed the tests and",
        ),
        row(
            1,
            "Text",
            "© 2025 The Author(s). Published by S. Karger AG, Basel",
        ),
        row(
            1,
            "Text",
            "recorded their eye movements. On average, after watching the video, each recording took six minutes.",
        ),
        row(1, "Text", "karger@example.com"),
        row(
            1,
            "Text",
            "Conclusions: Self-recording is feasible and the recordings were of good quality for the experts.",
        ),
        row(1, "Text", "Methods: the label alone"),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "abstract",
            "front-matter",
            "abstract",
            "front-matter",
            "abstract",
            "abstract"
        ]
    );
}

#[test]
fn a_structured_abstract_after_a_cover_ends_at_its_keywords_and_a_drop_cap() {
    // Bastani 2024 (JAHA, after an eScholarship sheet): no 'Abstract' heading; 'Key Words:' then a drop-capped
    // first paragraph read line by line
    let r = run(&[
        row(1, "FrontMatter", "UC Berkeley Previously Published Works"),
        row(2, "Text", "Journal of the American Heart Association"),
        row(
            2,
            "Text",
            "Quantifying Induced Nystagmus Using a Smartphone Eye Tracking Application (EyePhone)",
        ),
        row(
            2,
            "Text",
            &words(
                "BACKGROUND: There are about five million annual dizziness visits",
                85,
            ),
        ),
        row(
            2,
            "Text",
            &words(
                "METHODS AND RESULTS: We prospectively enrolled healthy volunteers",
                164,
            ),
        ),
        row(
            2,
            "Text",
            &words(
                "CONCLUSIONS: We demonstrated that EyePhone could accurately detect",
                17,
            ),
        ),
        row(
            2,
            "Text",
            "Key Words: eye movements ■ health technology ■ HINTS ■ nystagmus ■ vestibular strokes",
        ),
        row(2, "Text", "C"),
        row(
            2,
            "Text",
            "erebrovascular accidents are the underlying cause",
        ),
        row(
            2,
            "Text",
            "of ≈3% to 5% of >5 million annual dizziness visits",
        ),
        row(
            2,
            "Text",
            &words(
                "in emergency departments while comprising only 20% to 25% of all ischemic strokes",
                40,
            ),
        ),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "front-matter",
            "front-matter",
            "abstract",
            "abstract",
            "abstract",
            "front-matter",
            "fragment",
            "body",
            "body",
            "body"
        ]
    );
}

#[test]
fn an_abstract_set_smaller_than_the_body_ends_at_the_first_paragraph_at_body_size() {
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        sized(1, &words("We tested", 120), 0.88),
        sized(1, &words("Results show", 40), 0.89),
        sized(1, &words("Reading is a complex skill", 90), 1.0),
        sized(1, &words("Many studies", 70), 1.0),
        row(2, "Heading1", "Method"),
    ]);
    assert_eq!(
        r,
        ["heading", "abstract", "abstract", "body", "body", "heading"]
    );
    // the same size throughout: the size says nothing
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        sized(1, &words("We tested", 120), 1.0),
        sized(1, &words("Reading", 90), 1.0),
    ]);
    assert_eq!(r, ["heading", "abstract", "abstract"]);
}

#[test]
fn summary_opens_the_abstract_only_on_the_first_two_content_pages() {
    let mut rows = vec![
        row(1, "Heading1", "Summary"),
        row(1, "Text", &words("We tested", 60)),
    ];
    for p in 2..=4 {
        rows.push(row(p, "Heading1", "Results"));
        rows.push(row(p, "Text", &words("The effect", 60)));
    }
    rows.push(row(5, "Heading1", "Summary"));
    rows.push(row(5, "Text", &words("In sum", 60)));
    let r = run(&rows);
    assert_eq!(r[..2], ["heading", "abstract"]);
    assert_eq!(
        r[r.len() - 2..],
        ["heading", "body"],
        "Vidal 2013 p5: the paper's own summary"
    );
}

#[test]
fn what_is_a_note() {
    for t in [
        "Keywords: web-based eye tracking; neuromarketing",
        "INDEX TERMS Eye tracking, gaze estimation",
        "CR Categories: H.5.2 [Information Interfaces and Presentation]: User Interfaces",
        "Received 12 October 2016 Accepted 6 October 2017",
        "https://doi.org/10.1016/j.erap.2019.100520",
        "© 2024 The Author(s).",
        "Attribution (CC BY) license.",
        "huangyuqi1999@example.com",
        "ClinicalTrials.gov NCT07078552.",
        "Conflicts of interest/Competing interests",
        "ACM Reference Format:",
        "2 Creighton University School of Medicine, Omaha, Nebraska, USA.",
        "check for updates",
        "Accepted: 5 May 2025 / Published online: 9 June 2025",
        "This article is a PNAS Direct Submission. S.K. is a guest editor invited by the Editorial Board.",
        "Conceptualization and writing—original draft preparation: AS, CG, DZ, JA, and AG. Methodology and formal analysis: AS.",
        "Accepted for publication August 15, 2023.",
        "Published Online",
        "Published with license by Taylor & Francis Group, LLC © 2016 Heather Ohly, Mathew P. White, Benedict W. Wheeler, Alison Bethel, Obioha C. Ukoumunne, Vasilis Nikolaou, and Ruth Garside. This is an Open Access article distributed under the terms of the Creative Commons Attribution License, which permits unrestricted use, distribution, and reproduction in any medium, provided the original work is properly cited.",
    ] {
        assert!(
            abstract_note(t, t.split_whitespace().count() as u32).is_some(),
            "{t}"
        );
    }
    for t in [
        "Methods: We prospectively enrolled ten participants.",
        "Results",
        "We recruited forty university students from the department, who read short texts.",
        "as opposed to generalized approaches that are trained on",
        "Published studies of webcam eye tracking report accuracies between one and four degrees of visual angle.",
        "Received wisdom holds that sampling rate limits what reading studies can measure.",
        "Objectives Despite being an ancient tradition, meditation has only become a popular inquiry of research.",
        "CONCLUSIONS AND RELEVANCE Working memory screening of children is feasible.",
        "Practitioner Summary: Sustained attention can be trained by means of knowledge of results.",
        &words("The data are open access and were analysed", 70),
    ] {
        assert!(
            abstract_note(t, t.split_whitespace().count() as u32).is_none(),
            "{t}"
        );
    }
}
