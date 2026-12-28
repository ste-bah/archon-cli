//! Notes outside the first page's flow. Each case is a page of the 499 as the store held it before the fix.

use super::*;
use crate::paragraphs_front::test_support::*;

/// A paper's opening: its abstract, then the introduction's heading and text.
fn opening() -> Vec<(u32, String, String, f32)> {
    vec![
        row(1, "Heading1", "Abstract"),
        row(1, "Text", &words("We measured gaze on phones", 120)),
        row(1, "Heading1", "1 Introduction"),
        row(1, "Text", &words("Eye tracking on phones is", 90)),
    ]
}

#[test]
fn a_dates_line_at_the_article_s_end_is_front_matter_and_the_declaration_stays_body() {
    // Koerner 2026 p11: 'Received: …; Accepted: …;' under 'Code availability', before 'References'
    let mut rows = opening();
    rows.push(row(11, "Heading1", "Code availability"));
    rows.push(row(
        11,
        "Text",
        "The code is not publicly available but may be made available to qualified researchers upon reasonable request.",
    ));
    rows.push(row(
        11,
        "Text",
        "Received: 18 December 2025; Accepted: 4 May 2026;",
    ));
    rows.push(row(11, "Heading1", "References"));
    let r = run(&rows);
    assert_eq!(
        r[4..],
        ["heading", "body", "front-matter", "heading"],
        "{r:?}"
    );
}

#[test]
fn frontiers_sidebar_after_an_unlabelled_abstract_is_front_matter() {
    // Falch 2024 p1: the abstract set in its own face, then the sidebar's dates, the citation under its label and the
    // journal line under that; the introduction after its heading is body
    let rows = vec![
        row(
            1,
            "Abstract",
            &words("This paper presents a novel webcam-based approach", 150),
        ),
        row(1, "Text", "Lucas Falch, lucas.falch@example.org"),
        row(1, "Text", "RECEIVED 12 January 2024"),
        row(1, "Text", "ACCEPTED 26 February 2024"),
        row(1, "Text", "PUBLISHED 26 March 2024"),
        row(1, "Text", "CITATION"),
        row(
            1,
            "Text",
            "Falch L and Lohan KS (2024), Webcam-based gaze estimation for computer screen",
        ),
        row(1, "Text", "interaction."),
        row(1, "Text", "Front. Robot. AI 11:1369566."),
        row(1, "Heading1", "1 Introduction"),
        row(1, "Text", &words("Gaze tracking serves as a prevalent", 90)),
        row(1, "Text", "Front. Robot. AI 11:1369566."),
    ];
    let r = run(&rows);
    assert_eq!(
        r,
        [
            "abstract",
            "fragment",
            "front-matter",
            "front-matter",
            "front-matter",
            "fragment",
            "front-matter",
            "fragment",
            "front-matter",
            "heading",
            "body",
            "body"
        ],
        "{r:?}"
    );
}

#[test]
fn a_keywords_box_on_a_later_page_takes_its_term_list_not_the_box_s_prose() {
    // Scharfen 2021 p3: 'Keywords', a paragraph of the box beside it, then the terms set apart by '·'
    let mut rows = opening();
    rows.push(row(3, "Heading1", "Measures"));
    rows.push(row(3, "Text", &words("Visual tests. The task was", 80)));
    rows.push(row(3, "Text", "Keywords"));
    rows.push(row(
        3,
        "Text",
        &words("The Senaptec Sensory Station was used", 63),
    ));
    rows.push(row(
        3,
        "Text",
        "Perceptual functions · Multiple-object tracking · High-performance athletes · Brain training · Soccer",
    ));
    let r = run(&rows);
    assert_eq!(
        r[4..],
        ["heading", "body", "fragment", "body", "front-matter"],
        "{r:?}"
    );
    // a list of terms with no keywords label before it on its page stays body
    let mut rows = opening();
    rows.push(row(3, "Heading1", "Measures"));
    rows.push(row(
        3,
        "Text",
        "Perceptual functions · Multiple-object tracking · High-performance athletes · Brain training · Soccer",
    ));
    assert_eq!(run(&rows)[5], "body");
}

#[test]
fn a_preprint_footer_and_acm_s_reference_format_are_front_matter() {
    // Gunawardena 2025 p1: Elsevier's footer read after the introduction's first paragraph; Zhang 2021 p1: ACM's
    // reference format cut from its label, read before the introduction
    let mut rows = opening();
    rows.push(row(
        1,
        "Text",
        "Preprint submitted to Knowledge-Based Systems",
    ));
    rows.push(row(
        1,
        "Text",
        "Everitt, and Jeffrey P. Bigham. 2021. Screen Recognition: Creating Accessibility Metadata for Mobile \
         Applications from Pixels. In CHI Conference on Human Factors in Computing Systems (CHI '21), May 8–13, 2021, \
         Yokohama, Japan. ACM, New York, NY, USA, 21 pages.",
    ));
    let r = run(&rows);
    assert_eq!(r[4..], ["front-matter", "front-matter"], "{r:?}");
}

#[test]
fn the_last_page_s_notes_are_front_matter() {
    // Nature and Springer's back matter: correspondence, reprints, the publisher's note, the licence and its line
    let mut rows = opening();
    rows.push(row(12, "Heading1", "Additional information"));
    for t in [
        "Correspondence and requests for materials should be addressed to V.N.",
        "Reprints and permissions information is available at http://www.nature.com/reprints",
        "Publisher’s note Springer Nature remains neutral with regard to jurisdictional claims in published maps and \
         institutional affiliations.",
        "© The Author(s) 2020",
        "Edited by G Eysenbach; submitted 21.04.16; peer-reviewed by C Chambers, M Ninaus; comments to author 08.06.16",
        "DOI: 10.3205/zma001642, URN: urn:nbn:de:0183-zma0016429",
        "Eingereicht: 30.09.2022 Überarbeitet: 06.06.2023 Angenommen: 07.07.2023 Veröffentlicht: 15.09.2023",
        "How to cite this article: Zhang H, Miller KF, Sun X, Cortina KS. Wandering eyes: Eye movements during mind \
         wandering in video lectures. Appl Cognit Psychol. 2020;34:449–464.",
    ] {
        rows.push(row(12, "Text", t));
    }
    rows.push(row(12, "Text", &words("Open Access This article is licensed under a Creative Commons Attribution 4.0 International License, which permits use", 130)));
    let r = run(&rows);
    assert!(r[5..].iter().all(|x| *x == "front-matter"), "{r:?}");
}

#[test]
fn a_citation_box_s_rows_are_its_text_up_to_a_citation_s_length() {
    // Chen 2021 p12 (JMIR): the review history, then 'Please cite as:' and the citation over five rows; a paragraph
    // after it stays body, and so does what runs past a citation's length
    let mut rows = opening();
    rows.push(row(12, "Heading1", "Abbreviations"));
    for t in [
        "Edited by G Eysenbach; submitted 28.07.21; peer-reviewed by X Dong; comments to author 26.08.21",
        "Please cite as:",
        "Chen HC, Tzeng SS, Hsiao YC, Chen RF, Hung EC, Lee OK",
        "Smartphone-Based Artificial Intelligence–Assisted Prediction for Eyelid Measurements: Algorithm Development and \
         Observational Validation Study",
        "JMIR Mhealth Uhealth 2021;9(10):e32444",
        "URL: https://mhealth.jmir.org/2021/10/e32444",
    ] {
        rows.push(row(12, "Text", t));
    }
    rows.push(row(
        12,
        "Text",
        &words("The eyelid measurements were then", 60),
    ));
    let r = run(&rows);
    assert_eq!(
        r[5..],
        [
            "front-matter",
            "fragment",
            "front-matter",
            "front-matter",
            "front-matter",
            "fragment",
            "body"
        ],
        "{r:?}"
    );
    // a citation runs to LABELLED_MAX_WORDS at most: rows of 30 words after its label, the third is the paper's; a
    // citation that ends at a stop takes no row after it (Wilkinson 2013 p1's summary box after its citation)
    let piece = |k: usize| {
        words(&format!("Part{k} of a long row"), 30)
            .trim_end_matches('.')
            .to_string()
    };
    let mut rows = opening();
    rows.push(row(12, "Heading1", "Abbreviations"));
    rows.push(row(12, "Text", "Please cite as:"));
    for k in 0..3 {
        rows.push(row(12, "Text", &piece(k)));
    }
    rows.push(row(
        12,
        "Text",
        "Citation: Wilkinson VE; Jackson ML; Westlake J. The accuracy of eyelid movement parameters for drowsiness \
         detection. J Clin Sleep Med 2013;9(12):1315-1324.",
    ));
    rows.push(row(
        12,
        "Text",
        "Current Knowledge/Study Rationale: Objective indicators of drowsiness have the potential to identify drowsy \
         drivers",
    ));
    let r = run(&rows);
    assert_eq!(
        r[6..],
        [
            "front-matter",
            "front-matter",
            "body",
            "front-matter",
            "body"
        ],
        "{r:?}"
    );
}

#[test]
fn declarations_sentences_and_lower_case_pieces_stay_body() {
    // a paper's own sections and sentences that merely mention a date, a licence or an author
    let mut rows = opening();
    rows.push(row(9, "Heading1", "Funding"));
    for t in [
        "Funding: This research is based upon work supported by the National Science Foundation under Grant No. 2142984.",
        "Conflict of Interest: The authors declare that the research was conducted in the absence of any commercial or \
         financial relationships.",
        "Received 12 sessions of training, the participants then completed the transfer tasks within a week.",
        "corresponding author upon reasonable request.",
        "Published by a small press in 1998, the test has since been normed on three samples of adults and children.",
        "Thank you to the National Institute of Health for providing funding for this project.",
    ] {
        rows.push(row(9, "Text", t));
    }
    let r = run(&rows);
    assert!(r[5..].iter().all(|x| *x == "body"), "{r:?}");
}

/// A case: (page, block type, text) rows after the opening, and the roles they take.
type Case<'a> = (&'a [(u32, &'a str, &'a str)], &'a [&'a str]);

#[test]
fn what_is_under_a_note_ends_at_prose_a_heading_a_new_page_or_a_drop_cap() {
    // a short row under a note on its page is the note's; a paragraph, a row after a heading, a row on the next page,
    // a row after a drop cap are the paper's
    let note = "Received: 11 January 2024; Accepted: 15 April 2024";
    let short = "Tables appear in the order of their mention";
    let cases: [Case<'_>; 5] = [
        (
            &[(5, "Text", note), (5, "Text", short)],
            &["front-matter", "front-matter"],
        ),
        (
            &[(5, "Text", note), (5, "Text", "PARA"), (5, "Text", short)],
            &["front-matter", "body", "body"],
        ),
        (
            &[
                (5, "Text", note),
                (5, "Heading1", "Methods"),
                (5, "Text", short),
            ],
            &["front-matter", "heading", "body"],
        ),
        (
            &[(5, "Text", note), (6, "Text", short)],
            &["front-matter", "body"],
        ),
        (
            &[(5, "Text", note), (5, "Text", "T"), (5, "Text", short)],
            &["front-matter", "fragment", "body"],
        ),
    ];
    for (case, want) in cases {
        let mut rows = opening();
        for &(page, bt, t) in case {
            let t = if t == "PARA" {
                words("The participants then read the passages", 60)
            } else {
                t.to_string()
            };
            rows.push((page, bt.to_string(), t, 0.0));
        }
        let r = run(&rows);
        assert_eq!(r[4..], *want, "{case:?} → {r:?}");
    }
}

#[test]
fn note_forms_read_by_their_label() {
    let cases = [
        (
            "Received: 18 December 2025; Accepted: 4 May 2026;",
            Some(NoteForm::Dates),
        ),
        ("PUBLISHED 26 March 2024", Some(NoteForm::Dates)),
        (
            "Published Online: April 26, 2021. doi:10.1001/jamapediatrics.2021.0530",
            Some(NoteForm::Dates),
        ),
        ("Received 12 sessions of training", None),
        // Rattan 2024 p1: dates with non-breaking hyphens; Li 2017 p1: 'Copyright is held by'; Nature's 'permission'
        (
            "Submitted: 30‑Aug‑2023 Revised: 14‑Nov‑2023 Accepted: 15‑Dec‑2023 Published: 20-Feb-2024",
            Some(NoteForm::Dates),
        ),
        (
            "Copyright is held by the authors. This work is based on an earlier work",
            Some(NoteForm::Licence),
        ),
        (
            "Reprints and permission information is available at http://www.nature.com/reprints",
            Some(NoteForm::Correspondence),
        ),
        (
            "Keywords: eye-tracking, iPad, reading",
            Some(NoteForm::Keywords),
        ),
        (
            "Preprint submitted to Knowledge-Based Systems",
            Some(NoteForm::Preprint),
        ),
        (
            "Copyright © 2022 Bánki, de Eccher, Falschlehner, Hoehl and Markova.",
            Some(NoteForm::Licence),
        ),
        ("Published by Elsevier Ltd.", Some(NoteForm::Licence)),
        (
            "*Corresponding author: Amal Hameed Khaleel, Department of Computer Science",
            Some(NoteForm::Correspondence),
        ),
        (
            "https://doi.org/10.1145/3411764.3445186",
            Some(NoteForm::Doi),
        ),
        (
            "Disclaimer/Publisher’s Note: The statements, opinions and data contained in all publications",
            Some(NoteForm::PublisherNote),
        ),
        (
            "the copyright owner(s) are credited and that the original publication",
            None,
        ),
    ];
    for (t, want) in cases {
        let w = t.split_whitespace().count() as u32;
        assert_eq!(note_form(t, w), want, "{t}");
    }
    assert!(is_note_label("CITATION", 1) && is_note_label("ACM Reference Format:", 3));
    assert!(!is_note_label("Citation counts rose sharply", 4));
}
