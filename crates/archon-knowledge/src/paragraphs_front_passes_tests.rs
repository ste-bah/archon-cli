use super::super::is_section_title;
use super::super::test_support::*;

#[test]
fn an_unlabelled_abstract_set_apart_by_size_or_followed_by_keywords() {
    // Nature style: a summary paragraph set larger than the body, then the introduction without a heading
    let r = run(&[
        row(
            1,
            "Text",
            "Accelerating eye movement research via accurate smartphone gaze",
        ),
        row(
            1,
            "Text",
            "Nachiappan Valliappan, Na Dai and Vidhya Navalpakkam",
        ),
        sized(1, &words("Eye tracking has been widely used", 150), 1.12),
        sized(1, &words("Eye movements are", 200), 1.0),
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
    let r = run(&[
        row(1, "Text", "A title of the paper in four words"),
        sized(1, &words("We tested", 100), 1.0),
        row(1, "Text", "Keywords: attention; reading"),
        sized(1, &words("Reading is", 100), 1.0),
    ]);
    assert_eq!(r, ["front-matter", "abstract", "front-matter", "body"]);
    // ACM: a citation under its label, the permission statement and the authors' addresses stay front matter
    let r = run(&[
        row(
            1,
            "Text",
            "GazeFollower: An open-source system for deep learning-based gaze tracking",
        ),
        sized(
            1,
            &words("Gaze-tracking has a wide range of applications", 150),
            0.9,
        ),
        row(1, "Text", "ACM Reference Format:"),
        row(
            1,
            "Text",
            "Gancheng Zhu, Xiaoting Duan, Zehao Huang, Rong Wang, Shuai Zhang, and Zhiguo Wang. 2025. GazeFollower: An open-source system for deep learning-based gaze tracking with web cameras. Proc. ACM Comput. Graph. Interact. Tech. 8, 2, Article 24 (June 2025), 18 pages.",
        ),
        row(
            1,
            "Text",
            "Zhejiang University, Hangzhou, China, psycho@example.com; Xiaoting Duan, Center for Psychological Sciences, Zhejiang University, Hangzhou, China, duanxt@example.com",
        ),
        row(
            1,
            "Text",
            &words(
                "Permission to make digital or hard copies of all or part of this work",
                95,
            ),
        ),
        row(
            1,
            "Text",
            &words(
                "This work was supported by National Science Foundation Grant",
                198,
            ),
        ),
        row(
            1,
            "Text",
            "PNAS | April 16, 2013 | vol. 110 | no. 16 | 6313–6317",
        ),
        sized(1, &words("Eye movements are", 100), 1.0),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "abstract",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "front-matter",
            "body"
        ]
    );
    // JAMA: the structured abstract's later parts carry it on; a row after one that stopped mid-sentence does too
    let r = run(&[
        row(
            1,
            "Text",
            "Academic Outcomes 2 Years After Working Memory Training",
        ),
        sized(1, &words("IMPORTANCE Working memory training may", 90), 0.9),
        sized(1, &words("RESULTS Of 1723 children screened", 60), 0.92),
        sized(
            1,
            &words("CONCLUSIONS AND RELEVANCE Working memory screening", 40),
            0.92,
        ),
        sized(1, &words("Working memory is", 120), 1.0),
        sized(1, &words("Many children", 60), 1.0),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "abstract",
            "abstract",
            "abstract",
            "body",
            "body"
        ]
    );
    let r = run(&[
        row(
            1,
            "Text",
            "Peripheral targets attenuate the attentional blink",
        ),
        sized(
            1,
            &format!(
                "{} with a pre-cue condition (SOA -",
                words("We varied the cue onset", 90).trim_end_matches('.')
            ),
            0.9,
        ),
        sized(1, &words("200 ms), and post-cue conditions", 60), 1.0),
        sized(1, &words("Attention is", 120), 1.0),
    ]);
    assert_eq!(r, ["front-matter", "abstract", "abstract", "body"]);
    // at body size and without keywords it stays as it was
    let r = run(&[
        row(1, "Text", "A title of the paper in four words"),
        sized(1, &words("We tested", 100), 1.0),
        row(2, "Heading1", "Results"),
    ]);
    assert_eq!(r, ["front-matter", "front-matter", "heading"]);
}

#[test]
fn keywords_read_after_the_introduction_s_heading_and_an_abstract_beside_it() {
    // Lang 2021 (Taylor & Francis): the sidebar's keywords are read after 'Introduction'
    let r = run(&[
        row(1, "Heading1", "ABSTRACT"),
        row(
            1,
            "Text",
            &words("Purpose: To evaluate whether the flashlight feature", 150),
        ),
        row(1, "Heading1", "Introduction"),
        row(
            1,
            "Text",
            &words("The margin reflex distance represents", 120),
        ),
        row(1, "Text", "KEYWORDS"),
        row(1, "Text", "Eyelid; flashlight; margin"),
        row(1, "Text", "reflex distance; palpebral fissure; smartphone"),
        row(1, "Text", &words("Forty consecutive subjects", 40)),
    ]);
    assert_eq!(
        r[4..],
        ["front-matter", "front-matter", "front-matter", "body"]
    );
    // Khamis 2018 (ACM): 'ABSTRACT' and 'INTRODUCTION' read one after the other, then both paragraphs
    let r = run(&[
        row(
            1,
            "Text",
            "Understanding Face and Eye Visibility in Front-Facing Cameras of Smartphones used in the Wild",
        ),
        row(1, "Heading1", "ABSTRACT"),
        row(1, "Heading1", "INTRODUCTION"),
        row(
            1,
            "Text",
            &words("Commodity mobile devices are now equipped", 163),
        ),
        row(
            1,
            "Text",
            &words(
                "The availability of high-resolution front-facing cameras",
                121,
            ),
        ),
        row(1, "Text", "Author Keywords"),
        row(
            1,
            "Text",
            "Mobile Device; In the wild study; Face Detection; Gaze Estimation; Eye Tracking; Front-facing camera",
        ),
    ]);
    assert_eq!(
        r,
        [
            "front-matter",
            "heading",
            "heading",
            "abstract",
            "body",
            "front-matter",
            "front-matter"
        ]
    );
}

#[test]
fn a_section_title_the_heading_pass_missed_ends_the_abstract() {
    // Guglielmo 2023 p3 (after two sheets): 'Index Terms—…', then 'I. INTRODUCTION' as plain text and a
    // drop-capped paragraph
    let r = run(&[
        row(1, "FrontMatter", "Take down policy"),
        row(2, "FrontMatter", "Download date: 11. Oct. 2024"),
        row(
            3,
            "Text",
            "Tracking Early Differences in Tetris Performance using Eye Aspect Ratio Extracted Blinks",
        ),
        row(
            3,
            "Text",
            &words("Abstract— This study aimed to evaluate if eye blinks", 200),
        ),
        row(
            3,
            "Text",
            "Index Terms—Eye blinks, Expertise, Machine learning, Performance, Video games",
        ),
        row(3, "Text", "I. INTRODUCTION"),
        row(3, "Text", "P"),
        row(
            3,
            "Text",
            "LAYING a video game for hours typically leads to",
        ),
        row(
            3,
            "Text",
            "mastery of its mechanics. Unsurprisingly, experienced",
        ),
        row(
            3,
            "Text",
            &words("a video game thus showcasing this mastery", 60),
        ),
    ]);
    assert_eq!(
        r[2..],
        [
            "front-matter",
            "abstract",
            "front-matter",
            "fragment",
            "fragment",
            "body",
            "body",
            "body"
        ]
    );
    // Hagihara 2026: names read after the heading; Ferreira 2023 p13: a flow diagram's lower-case 'abstract'
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(1, "Text", "· Rei Yasuda 6"),
        row(1, "Text", "·"),
        row(1, "Text", &words("We evaluated the performance", 160)),
        row(2, "Heading1", "1 Introduction"),
        row(2, "Text", &words("Developmental scientists", 60)),
        row(9, "Heading1", "abstract"),
        row(9, "Text", "Records excluded (n = 83)"),
    ]);
    assert_eq!(
        r,
        [
            "heading",
            "front-matter",
            "front-matter",
            "abstract",
            "heading",
            "body",
            "heading",
            "body"
        ]
    );
    assert!(
        is_section_title("I. INTRODUCTION")
            && is_section_title("2 Methods")
            && is_section_title("Results")
    );
    // numbered author and affiliation lines are not sections (Mahmmod 2026, Reeves 2019)
    assert!(
        !is_section_title("1 Reem Ahmad Mahmmod")
            && !is_section_title("5 Toyota Research Institute")
    );
    assert!(!is_section_title("Tracking Early Differences in Tetris"));
    // Scharfen 2021 (Ger J Exerc Sport Res): the abstract is printed on page 3, after the paper's sections
    let r = run(&[
        row(1, "Heading1", "Introduction"),
        row(1, "Text", &words("Athletes have", 100)),
        row(3, "Heading1", "Methods"),
        row(3, "Heading1", "Abstract"),
        row(
            3,
            "Text",
            &words("Visual and executive functions have been suggested", 150),
        ),
    ]);
    assert_eq!(r[3..], ["heading", "abstract"]);
}

#[test]
fn a_structured_abstract_read_after_a_sidebar_heading() {
    // Nascimento 2025 (einstein): '❚ ABSTRACT' as text, the sidebar's notes and its 'Conflict of interest:'
    // heading, then 'Objective: …'
    let r = run(&[
        row(
            1,
            "Text",
            "Assessing webcam-based eye-tracking during comic reading in the classroom",
        ),
        row(1, "Text", "❚ ABSTRACT"),
        row(1, "Text", "How to cite this article:"),
        row(1, "Text", "Associate Editor:"),
        row(1, "Text", "Kenneth Gollob"),
        row(1, "Heading1", "Conflict of interest:"),
        row(1, "Text", "none."),
        row(
            1,
            "Text",
            &words(
                "Objective: To evaluate the feasibility and accuracy of webcam-based eye tracking",
                243,
            ),
        ),
        row(
            1,
            "Text",
            "Keywords: Eye-tracking technology; Usability evaluation; Comics",
        ),
        row(1, "Heading1", "❚ INTRODUCTION"),
        row(1, "Text", &words("The recent global health crisis", 113)),
    ]);
    assert_eq!(r[7..], ["abstract", "front-matter", "heading", "body"]);
}

#[test]
fn notes_under_an_abstract_heading_with_no_abstract_text() {
    // Simon 2023 (PMC manuscript): 'Abstract', then only the manuscript's notes; a label without a colon takes
    // the statement under it
    let r = run(&[
        row(1, "Heading1", "Abstract"),
        row(
            1,
            "Text",
            &words(
                "This is an open-access article distributed under the terms of the Creative Commons",
                67,
            ),
        ),
        row(1, "Text", "Author contributions"),
        row(
            1,
            "Text",
            &words(
                "Methods were designed by all authors and the data were analysed by AS and CG",
                40,
            ),
        ),
    ]);
    assert_eq!(
        r,
        ["heading", "front-matter", "front-matter", "front-matter"]
    );
}
