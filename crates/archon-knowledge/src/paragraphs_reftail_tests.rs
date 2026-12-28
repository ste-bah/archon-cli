use super::*;
use crate::paragraphs_front::test_support::*;

fn entry(page: u32, n: u32) -> (u32, String, String, f32) {
    row(
        page,
        "Text",
        &format!(
            "{n}. Smith J, Jones K. A study of eye movements in reading. Vision Res. (2018) 14:{n}."
        ),
    )
}

#[test]
fn supplementary_figures_between_entries_are_captions_and_the_entries_stay() {
    // Chen 2023 (Frontiers) p10: entries 1–2, the supplementary figures, then entries 3–4 in column order
    let r = run(&[
        row(10, "Heading1", "References"),
        entry(10, 1),
        entry(10, 2),
        row(10, "Text", "SUPPLEMENTARY FIGURE 1"),
        row(
            10,
            "Text",
            "The two distinct tasks are illustrated here: (A) the simple fixation task, and (B) the antisaccade task.",
        ),
        row(10, "Text", "Supplementary Table 2"),
        row(
            10,
            "Text",
            "Overview of our eye tracking CNN. Inputs include right eye, left eye and a face image.",
        ),
        entry(10, 3),
        entry(10, 4),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "reference",
            "reference",
            "caption",
            "caption",
            "caption",
            "caption",
            "reference",
            "reference"
        ]
    );
}

#[test]
fn figure_pages_after_the_list_and_a_legend_running_onto_the_next_page() {
    // Erel 2023 (PMC): 'Fig. 1.' and its legend; Mishra 2014 p24: the legend of Figure 3 runs on to the next page,
    // past the manuscript's margin line
    let r = run(&[
        row(26, "Heading1", "References"),
        entry(26, 1),
        row(26, "Text", "Author Manuscript"),
        row(27, "Text", "Fig. 1."),
        row(
            27,
            "Text",
            "Still frames from the (a) California Black and White, (b) Senegal, and (c) Lookit data sets.",
        ),
        row(27, "Text", "Author Manuscript"),
        row(28, "Text", "Author Manuscript"),
        row(
            28,
            "Text",
            "maps shown in (A). (C) Average tuning bandwidth at 60 dB (SPL) values for the entire neuron population.",
        ),
        entry(28, 2),
    ]);
    assert_eq!(
        r[1..],
        [
            "reference",
            "margin",
            "caption",
            "caption",
            "margin",
            "margin",
            "caption",
            "reference"
        ]
    );
    // a row opening 'Fig. 4 shows' is text, not a label
    assert!(!is_caption_text("Fig. 4 shows the same data", 6));
}

#[test]
fn biographies_notes_and_table_notes_take_their_own_role() {
    let r = run(&[
        row(11, "Heading1", "References"),
        row(
            11,
            "Text",
            "References marked with an asterisk indicate studies included in the meta-analysis.",
        ),
        entry(11, 1),
        entry(11, 2),
        row(
            12,
            "Text",
            "Qiang Ji received his Ph.D. degree in electrical engineering from the University of Washington in 1998. He is currently a professor.",
        ),
        row(
            12,
            "Text",
            "Zhi Liu (Senior Member, IEEE) received the B.E. and M.E. degrees from Tianjin University, Tianjin, China.",
        ),
        row(
            12,
            "Text",
            "Publisher's Note Springer Nature remains neutral with regard to jurisdictional claims in published maps.",
        ),
        row(
            12,
            "Text",
            "Ready to submit your research ? Choose BMC and benefit from: fast, convenient online submission",
        ),
        row(
            12,
            "Text",
            "Note. Raw p-values are presented (uncorrected for multiple comparisons). BASC-3 = Behavior Assessment System.",
        ),
        row(12, "Text", "*** p < .001."),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "front-matter",
            "reference",
            "reference",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "table-note",
            "table-note"
        ]
    );
}

#[test]
fn a_running_head_said_again_on_the_list_s_pages_is_margin_text() {
    // Bott 2020 (Telemedicine and e-Health): the publisher's line on every page
    let head = "MARY ANN LIEBERT, INC. • VOL. 26 NO. 4 • APRIL 2020";
    let mut rows = vec![
        row(1, "Text", head),
        row(1, "Text", &words("Introduction text", 80)),
    ];
    for p in 7..=9 {
        rows.push(row(
            p,
            "Heading1",
            if p == 7 { "References" } else { "Results" },
        ));
        rows.push(row(p, "Text", head));
        rows.push(entry(p, p));
    }
    let r = run(&rows);
    assert_eq!(r[2..5], ["heading", "margin", "reference"]);
}

#[test]
fn a_back_section_title_the_heading_pass_missed_ends_the_list() {
    // Schneegans 2022: 'Appendix A …' after the references; Young 2015 (Cochrane): the letter-spaced section title
    let r = run(&[
        row(60, "Heading1", "References"),
        entry(60, 1),
        row(
            68,
            "Text",
            "Appendix A Instructions for the Eye-Tracking Setup a)",
        ),
        row(
            68,
            "Text",
            &words("Please sit in front of your screen at arm's length", 40),
        ),
        row(
            68,
            "Text",
            "The webcam should be at eye level and the room evenly lit for the calibration.",
        ),
    ]);
    assert_eq!(r, ["heading", "reference", "heading", "body", "body"]);
    let r = run(&[
        row(27, "Heading1", "REFERENCES"),
        entry(27, 1),
        row(
            34,
            "Text",
            "C H A R A C T E R I S T I C S O F S T U D I E S",
        ),
        row(34, "Text", "Methods"),
        row(
            34,
            "Text",
            "Parallel-group RCT: 1 intervention group and 1 control group.",
        ),
    ]);
    assert_eq!(r, ["heading", "reference", "heading", "fragment", "body"]);
    assert!(!ends_reference_list(
        "Appendix tables of a reading study. Psychol Rev. 2019;12:4.",
        9
    ));
}

#[test]
fn entries_that_look_like_other_things_stay_entries() {
    let r = run(&[
        row(9, "Heading1", "References"),
        row(
            9,
            "Text",
            "Smith, J. (2019). Figure 3 in the eye-tracking literature: a review. Journal of Vision, 3, 1–9.",
        ),
        row(
            9,
            "Text",
            "Table Tennis Association (2015). Rules of play. https://doi.org/10.1000/xyz",
        ),
        row(
            9,
            "Text",
            "Haugg, A. , Steryl, D. , Götzendorfer, S. , Lor, C. , Nicholson, A. , Sladky, R. , Skouras, S. (2021). Predictors of real-time fMRI neurofeedback performance.",
        ),
        row(
            9,
            "Text",
            "https://doi.org/10.1016/j.neuroimage.2020.117194",
        ),
        row(
            9,
            "Text",
            "objective measures. Behav Brain Funct. (2018) 14:11. doi: 10.1186/s12993-018-0143-x",
        ),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "reference",
            "reference",
            "reference",
            "reference",
            "reference"
        ]
    );
}

#[test]
fn what_reads_as_an_entry() {
    for t in [
        "[12] B. S. O. Diniz, M. S. Yassuda",
        "12. Hirosawa, K. et al. Diagnostic ability",
        "Smith, J. A study",
        "Blignaut P, & Wium D",
        "Mourits MP, Koornneef L,",
    ] {
        assert!(entry_like(t), "{t}");
    }
    for t in [
        "maps shown in (A). (C) Average tuning bandwidth",
        "Training induced changes in rat A1 frequency representation",
        "Methods",
    ] {
        assert!(!entry_like(t), "{t}");
    }
}

#[test]
fn entries_read_after_a_back_title_on_its_page_stay_entries() {
    // Zhao 2016 p11: 'APPENDIX A' below the left column's entries, then the right column's entries
    let r = run(&[
        row(10, "Heading1", "References"),
        entry(11, 1),
        row(11, "Text", "APPENDIX A"),
        row(11, "Text", "TABLE A1"),
        row(
            11,
            "Text",
            "Thorell, L.B., Lindqvist, S., Bergman Nutley, S., Bohlin, G., & Klingberg, T. (2009). Training and transfer effects.",
        ),
        row(
            11,
            "Text",
            "Verbruggen, F., & Logan, G.D. (2008). Automatic and controlled response inhibition: Associative learning.",
        ),
        row(
            11,
            "Text",
            "Descriptive statistics (mean and SEM) for the groups’ pre- and post-training task performance measures",
        ),
        row(
            12,
            "Text",
            "Smith, J. (2010). On the next page the appendix's own text cites a study.",
        ),
    ]);
    assert_eq!(r[2..6], ["heading", "caption", "reference", "reference"]);
    assert_eq!(r[7], "body", "a page later the appendix's text is its own");
}

#[test]
fn biographies_author_lists_and_table_notes_are_not_entries() {
    let cases = [
        // Blakey 2025: a biography without 'received'
        (
            "Dr. Ramzan is a Fellow of the Royal Society of Edinburgh (FRSE), a Senior Fellow of the Higher Education Academy.",
            Some("front-matter"),
        ),
        // Whitfield 2022: the authors and affiliations after the list
        (
            "Tim Whitfield 1 · Thorsten Barnhofer 2 · Rebecca Acabchuk 3 · Avi Cohen 1 · Michael Lee 1 · Marco Schlosser 4",
            Some("front-matter"),
        ),
        // Kofler 2018: a table note citing a year
        (
            "Note. Raw p-values are presented (uncorrected for multiple comparisons). BASC-3 = Behavior Assessment System for Children (2015).",
            Some("table-note"),
        ),
    ];
    for (t, want) in cases {
        assert_eq!(
            reference_row_role(t, t.split_whitespace().count() as u32),
            want,
            "{t}"
        );
    }
    // Green 2012 p16: box text after the list
    let boxed = "One group comes to the lab from one to two hours a day, several days a week, and plays an action video game. \
        The other group comes to the lab for the same time and plays a control game. Both groups are then tested again. \
        Simply put, there is no way to train a subject without them being aware of the content of their training. \
        Finally, although subjects do know the basic content of their training, this does not mean they know the hypotheses.";
    assert!(reads_as_prose(
        boxed,
        boxed.split_whitespace().count() as u32
    ));
    // an entry with a long title is not prose
    let long_entry = "Smith, J., Jones, K., & Brown, L. (2019). Eye movements in reading: A review of forty years of research. \
        Psychological Bulletin, 145(3), 211–260. Reprinted in Cognitive Science Reviews. Edited by Anna Lee and Mark Park. \
        Oxford University Press, New York.";
    assert!(!reads_as_prose(
        long_entry,
        long_entry.split_whitespace().count() as u32
    ));
    // initials without a stop open an entry (Van Dam 2018: 'Meyer, DE., Kieras, DE. Precis to a practical …')
    let initials = "Meyer, DE., Kieras, DE. Precis to a practical unified theory of cognition and action: Some lessons from EPIC computational models of human multiple-task performance. In: Gopher, D.; Koriat, A., editors. Attention and Performance XVII. Cambridge, MA: MIT Press. Here the editors list the chapters. More text follows.";
    assert!(
        entry_like(initials)
            && !reads_as_prose(initials, initials.split_whitespace().count() as u32)
    );
    for t in [
        "Qinhao Zhang holds MSc in Statistics from Michigan State University.",
        "Robert Bixler is a Ph.D. candidate in Computer Science at the University of Notre Dame.",
    ] {
        assert_eq!(
            reference_row_role(t, t.split_whitespace().count() as u32),
            Some("front-matter"),
            "{t}"
        );
    }
}

#[test]
fn prose_whose_sentences_end_after_a_citation() {
    // Green 2012 p16: sentences closing on '[40].' and 'study).'
    let t = "Although cognitive training studies in some fields have utilized a no-intervention, no contact group as control, \
        the inclusion of an active control is becoming a gold standard in training experiments [40]. Both no-intervention and \
        active control groups ensure that any effects cannot be attributed to test-retest effects (participants typically \
        perform better the second time they take a test). Such effects are well documented. Others are not.";
    assert!(reads_as_prose(t, t.split_whitespace().count() as u32));
    // an APA entry's year in parentheses is not a sentence break
    let e = "Shipstead, Z., Redick, T. S., & Engle, R. W. (2012). Is working memory training effective? Psychological Bulletin, \
        138(4), 628–654. Reprinted (2013). Available online (2014). Cited widely in the training literature since then.";
    assert!(!reads_as_prose(e, e.split_whitespace().count() as u32));
}

#[test]
fn a_supplementary_label_takes_its_whole_description() {
    // Chen 2023 (Frontiers) p10, under 'Supplementary material': labels over descriptions of several rows
    let r = run(&[
        row(10, "Heading1", "Supplementary material"),
        row(
            10,
            "Text",
            "The Supplementary Material for this article can be found online at: https://www.frontiersin.org/articles/10.3389/full",
        ),
        row(10, "Text", "SUPPLEMENTARY FIGURE 1"),
        row(
            10,
            "Text",
            "The two distinct tasks are illustrated here: (A) the simple fixation task, and (B) the antisaccade task.",
        ),
        row(
            10,
            "Text",
            "alongside the lateral target. The differentiation between the tasks lies in the eye movement.",
        ),
        row(
            10,
            "Text",
            "antisaccade task. This is a royalty-free image obtained from",
        ),
        row(
            10,
            "Text",
            "https://www.freeimages.com/photo/handsome-male-traveler- 1637362.",
        ),
        row(10, "Text", "SUPPLEMENTARY FIGURE 2"),
        row(
            10,
            "Text",
            "Overview of our eye tracking CNN. Inputs include right",
        ),
        row(10, "Heading1", "References"),
        entry(10, 1),
    ]);
    assert_eq!(
        r[2..],
        [
            "caption",
            "caption",
            "caption",
            "caption",
            "caption",
            "caption",
            "caption",
            "heading",
            "reference"
        ]
    );
    // an ordinary label does not take the text after its first rows
    let r = run(&[
        row(3, "Heading1", "Results"),
        row(3, "Text", "Figure 2"),
        row(3, "Text", "Mean fixation durations by condition."),
        row(
            3,
            "Text",
            &words("Fixation durations were longer in the second condition", 60),
        ),
    ]);
    assert_eq!(r[3], "body");
}

#[test]
fn licence_notes_as_the_pdfs_open_them() {
    for t in [
        "Disclaimer/Publisher’s Note: The statements, opinions and data contained in all publications are solely those of the authors.",
        "c 2018 by the authors. Licensee MDPI, Basel, Switzerland. This article is an open access article distributed under the terms",
        "Copyright © 2022 Li, Shang, Zhuang, Mai, Cheng and Chen. This is an open-access article distributed under the terms of the Creative Commons",
        "Open Access This chapter is licensed under the terms of the Creative Commons Attribution 4.0 International License",
        "distributed under the terms of the Creative Commons Attribution 4.0 International License (CC-BY 4.0), which permits use",
        "The other author declares that the research was conducted in the absence of any commercial or financial relationships",
    ] {
        assert_eq!(
            reference_row_role(t, t.split_whitespace().count() as u32),
            Some("front-matter"),
            "{t}"
        );
    }
    // an entry for the licence page itself stays an entry
    let e = "Creative Commons. (2017). About the licenses. https : //creativecommons.org/licenses/?lang=en";
    assert_eq!(
        reference_row_role(e, e.split_whitespace().count() as u32),
        None
    );
}

#[test]
fn a_back_sections_title_behind_its_number_ends_the_list_and_an_entry_does_not() {
    for title in ["History", "8 History", "8. History", "12 Appendices"] {
        assert!(ends_reference_list(title, 2), "{title}");
    }
    for entry in [
        "8 History 2019",
        "8. History of science, Vol. 2",
        "8 Kerber KA, Burke JF",
        "8 Results",
        "[8] History",
        "128 History",
    ] {
        assert!(!ends_reference_list(entry, 4), "{entry}");
    }
}
