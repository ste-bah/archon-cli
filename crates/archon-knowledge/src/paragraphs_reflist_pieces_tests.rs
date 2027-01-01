//! The list's pieces the run rule left as body. Each case is a page of the 499 as the store held it before the fix.

use super::*;
use crate::paragraphs_front::test_support::*;

fn entry(page: u32, n: u32) -> (u32, String, String, f32) {
    row(
        page,
        "Text",
        &format!(
            "Smith, J., & Jones, K. ({}). A study of eye movements in reading number {n}. Vision Research, 14, 1–9.",
            1990 + n
        ),
    )
}

fn body(page: u32) -> Vec<(u32, String, String, f32)> {
    vec![
        row(page, "Heading1", "Introduction"),
        row(page, "Text", &words("Reading is a complex skill", 80)),
        row(page, "Heading1", "Discussion"),
        row(page, "Text", &words("The results show an effect", 80)),
    ]
}

/// A column of entries set as one block: an entry's tail, then `n` author-year entries with their DOIs (Frontiers).
fn column(n: u32) -> String {
    let mut s = String::from(
        "arithmetic. Trans. N. Y. Acad. Sci. 33, 694–709. doi: 10.1111/j.2164-0947.1971.tb02633.x",
    );
    for k in 0..n {
        s.push_str(&format!(
            " Smallwood{k}, J., and Schooler, J. W. ({}). Distinguishing how from why the mind wanders: a process-occurrence \
             framework for self-generated mental activity. Psychol. Bull. 139, 519–535. doi: 10.1037/a00{k}",
            2000 + k
        ));
    }
    s
}

#[test]
fn a_column_of_entries_set_as_one_block_after_the_list_is_the_list_s() {
    // Benedek 2017 p9 (293 words, nine entries) after the entries the run rule took on p8; the declarations after it
    // stay body
    let mut rows = body(1);
    rows.push(row(8, "Heading1", "Funding"));
    for n in 1..=6 {
        rows.push(entry(8, n));
    }
    rows.push(row(9, "Text", &column(9)));
    rows.push(row(
        9,
        "Text",
        "Conflict of Interest Statement: The authors declare that the research was conducted in the absence of any \
         commercial or financial relationships that could be construed as a potential conflict of interest.",
    ));
    let r = run(&rows);
    assert_eq!(r[11..], ["reference", "body"], "{r:?}");
    assert_eq!(entries_in(&column(9)), 9);
}

#[test]
fn karger_s_blocks_of_an_entry_s_tail_and_the_next_entries_join_the_list() {
    // Bastani 2024 p5–6: the list the run rule took, then a block of an entry's tail with entries 10 and 11, then 7, 8,
    // a cut entry 9 with no year, 13
    let mut rows = body(1);
    rows.push(row(5, "Heading1", "Data Availability Statement"));
    rows.push(row(5, "Text", "The data are not publicly available to protect participant privacy and comply with institutional rules."));
    for n in 1..=6 {
        rows.push(row(
            5,
            "Text",
            &format!("{n} Kim J-S, Zee DS. Benign paroxysmal positional vertigo number {n}. N Engl J Med. {};370(12):1138–47.", 2000 + n),
        ));
    }
    rows.push(row(
        6,
        "Text",
        "BPPV processes in emergency department dizziness presentations: a population-based study. Otolaryngol Head \
         Neck Surg. 2013; 148(3):425–30. https://doi.org/10.1177/0194599812471633 10 Fife D, FitzGerald JE. Do patients \
         with benign paroxysmal positional vertigo receive prompt treatment? Analysis of waiting times and human and \
         financial costs associated with current practice. Int J Audiol. 2005;44(1):50–7. 11 Wang H, Yu D, Song N. \
         Delayed diagnosis and treatment of benign paroxysmal positional vertigo. Eur Arch Otorhinolaryngol. 2014; \
         271(2):261–4.",
    ));
    rows.push(row(6, "Text", "7 Shah MU, Lotterman S, Roberts D, Eisen M. Smartphone telemedical emergency department consults. Laryngoscope. 2019;129(2):466–9."));
    rows.push(row(6, "Text", "8 Melliti A, Van De Berg M, Van De Berg R. Capturing nystagmus during vertigo attacks. J Neurol. 2023;270(1):1–9."));
    rows.push(row(
        6,
        "Text",
        "9 Kerber KA, Burke JF, Skolarus LE, Meurer WJ, Callaghan BC, Brown DL, et al. Use of",
    ));
    rows.push(row(6, "Text", "13 Gordon CR, Gadoth N. Repeated vs single physical maneuver in benign paroxysmal positional vertigo. Acta Neurol Scand. 2004;110(3):166–9."));
    let r = run(&rows);
    assert_eq!(r[5], "body", "{r:?}");
    assert!(r[6..].iter().all(|x| *x == "reference"), "{r:?}");
}

#[test]
fn pnas_s_first_entries_at_a_column_s_foot_join_the_list_their_numbers_go_on() {
    // Jaeggi 2008 p4: entries 1–3 under Materials and Methods, the section's text, then the list from 4
    let mut rows = body(1);
    rows.push(row(4, "Heading1", "Materials and Methods"));
    rows.push(row(
        4,
        "Text",
        &words("Participants and Procedure. For this study", 40),
    ));
    rows.push(row(4, "ListItem", "1. Carpenter PA, Just MA, Shell P (1990) What one intelligence test measures. Psychol Rev 97:404–431."));
    rows.push(row(4, "ListItem", "2. Gray JR, Thompson PM (2004) Neurobiology of intelligence: Science and ethics. Nat Rev Neurosci 5:471–482."));
    rows.push(row(
        4,
        "ListItem",
        "3. Neisser U, et al. (1996) Intelligence: Knowns and unknowns. Am Psychol 51:77–101.",
    ));
    rows.push(row(
        4,
        "Text",
        &words("Materials. Training task. For the training task", 120),
    ));
    for n in 4..=9 {
        rows.push(row(
            5,
            "Text",
            &format!("{n}. Kane MJ, Engle RW ({}) The role of prefrontal cortex in working-memory capacity. Psychon Bull Rev 9:637–671.", 1995 + n),
        ));
    }
    let r = run(&rows);
    assert_eq!(r[6..9], ["reference", "reference", "reference"], "{r:?}");
    assert_eq!(r[9], "body");
    assert!(r[10..].iter().all(|x| *x == "reference"), "{r:?}");

    // Foroughi 2016 p5: entries 1–24 set as one block under the conclusion's text, the list from 25
    let block: Vec<String> = (1..=24)
        .map(|n| format!("{n}. Selk J ({}) Amidst billion-dollar brain fitness industry number {n}. Forbes 3:1–9.", 1990 + n))
        .collect();
    let mut rows = body(1);
    rows.extend(body(2));
    rows.extend(body(3));
    rows.push(row(5, "Heading1", "Conclusion"));
    rows.push(row(
        5,
        "Text",
        &words("Our findings have important implications", 140),
    ));
    rows.push(row(5, "ListItem", &block.join(" ")));
    rows.push(row(
        5,
        "Text",
        &words(
            "We argue that our findings also have broad implications",
            98,
        ),
    ));
    for n in 25..=31 {
        rows.push(row(
            5,
            "Text",
            &format!("{n}. Au J, et al. ({}) Improving fluid intelligence with training on working memory. Psychon Bull Rev 22:366–377.", 1980 + n),
        ));
    }
    let r = run(&rows);
    assert_eq!(r[14..16], ["reference", "body"], "{r:?}");
}

#[test]
fn entries_away_from_a_list_or_numbered_out_of_its_order_stay_as_they_are() {
    // two entries after a heading in a paper with no list; the same in the paper's first half; entries numbered 1–2
    // when the list also starts at 1; a long paragraph citing one author next to the list
    let mut rows = body(1);
    rows.push(row(2, "Heading1", "Supplementary Materials"));
    rows.push(entry(2, 1));
    rows.push(entry(2, 2));
    assert!(run(&rows)[5..].iter().all(|x| *x == "body"));

    let mut rows = vec![
        row(1, "Heading1", "Studies included"),
        row(1, "Text", &column(3)),
    ];
    rows.extend(body(2));
    rows.extend(body(3));
    rows.push(row(4, "Heading1", "References"));
    rows.push(entry(4, 1));
    assert_eq!(run(&rows)[1], "body");

    let mut rows = body(1);
    rows.push(row(4, "Heading1", "Methods"));
    rows.push(row(
        4,
        "ListItem",
        "1. Gray JR, Thompson PM (2004) Neurobiology of intelligence. Nat Rev Neurosci 5:471–482.",
    ));
    rows.push(row(
        4,
        "ListItem",
        "2. Neisser U, et al. (1996) Intelligence: Knowns and unknowns. Am Psychol 51:77–101.",
    ));
    rows.push(row(4, "Text", &words("The training task was", 120)));
    rows.push(row(5, "Heading1", "References"));
    rows.push(row(5, "Text", "1. Carpenter PA, Just MA, Shell P (1990) What one intelligence test measures. Psychol Rev 97:404–431."));
    let r = run(&rows);
    assert_eq!(r[5..7], ["list", "list"], "{r:?}");

    let mut rows = body(1);
    rows.push(row(2, "Heading1", "References"));
    rows.push(entry(2, 1));
    rows.push(row(
        2,
        "Text",
        &format!(
            "As Smith, J. (2019) showed, {}",
            words(
                "the effect holds. It was replicated. Then it was tested again. Then once more",
                60
            )
        ),
    ));
    let r = run(&rows);
    assert_eq!(r[6], "body", "{r:?}");
}
