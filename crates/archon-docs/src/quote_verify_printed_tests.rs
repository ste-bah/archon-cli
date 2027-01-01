//! Tests of the printed page number a fragment carries: what the page prints, or nothing. The
//! pages are laid out as real PDFs lay theirs out and stored the way an ingest stores them.

use archon_ingest_ext::chunk::{Block, BlockType};
use cozo::DbInstance;

use crate::block_chunking::{COORD_NONE, COORD_PDF_NATIVE, persist_block_chunks};
use crate::quote_verify::find_fragment_bboxes;
use crate::quote_verify::quote_verify_tests::test_db;

const HEAD: [f32; 4] = [300.0, 40.0, 310.0, 50.0];
const FOOT: [f32; 4] = [300.0, 740.0, 310.0, 750.0];

fn block(page: u32, bbox: [f32; 4], text: &str) -> Block {
    Block {
        block_type: BlockType::Text,
        text: text.to_string(),
        bbox,
        page,
    }
}

/// The body of `page`: one sentence that names its page, at the top and down to the foot.
fn body(page: u32) -> Block {
    let name = ["zero", "one", "two", "three", "four", "five", "six"][page as usize];
    let text = format!("The sentence on sheet {name} stands here alone.");
    block(page, [70.0, 80.0, 540.0, 700.0], &text)
}

/// `page_printed` of the body sentence of each of `pages` sheets, the body of each sheet
/// followed by the blocks `extra` gives for it.
fn printed_in(
    db: &DbInstance,
    coord_space: &str,
    pages: u32,
    extra: impl Fn(u32) -> Vec<Block>,
) -> Vec<Option<String>> {
    let blocks: Vec<Block> = (1..=pages)
        .flat_map(|p| std::iter::once(body(p)).chain(extra(p)))
        .collect();
    persist_block_chunks(db, "d", "ocr-d", "ocr_text", &blocks, coord_space, false).unwrap();
    (1..=pages)
        .map(|p| {
            let loc = find_fragment_bboxes(db, "d", &body(p).text)
                .unwrap()
                .expect("located");
            assert_eq!((loc.fragments.len(), loc.fragments[0].page), (1, p));
            loc.fragments[0].page_printed.clone()
        })
        .collect()
}

fn printed(pages: u32, extra: impl Fn(u32) -> Vec<Block>) -> Vec<Option<String>> {
    printed_in(&test_db(), COORD_PDF_NATIVE, pages, extra)
}

fn some(values: &[&str]) -> Vec<Option<String>> {
    values
        .iter()
        .map(|v| (!v.is_empty()).then(|| v.to_string()))
        .collect()
}

#[test]
fn the_number_of_a_heading_or_a_piece_of_an_equation_is_no_printed_page() {
    let got = printed(4, |p| match p {
        // '8' beside 'CCS CONCEPTS', between two paragraphs
        3 => vec![
            block(3, [54.0, 328.0, 59.0, 339.0], "8"),
            block(3, [70.0, 328.0, 280.0, 339.0], "CCS CONCEPTS"),
        ],
        4 => vec![block(4, [180.0, 266.0, 183.0, 273.0], "0")],
        _ => vec![],
    });
    assert_eq!(got, some(&["", "", "", ""]));
}

#[test]
fn a_lone_number_at_the_foot_of_one_page_is_no_printed_page() {
    // The year on a title page, the last piece of an equation that closes a page.
    let got = printed(4, |p| match p {
        1 => vec![block(1, FOOT, "13")],
        3 => vec![block(3, FOOT, "1")],
        _ => vec![],
    });
    assert_eq!(got, some(&["", "", "", ""]));
}

#[test]
fn the_number_at_the_foot_counts_and_not_a_line_number_beside_the_text() {
    let got = printed(4, |p| {
        let mut on_page = vec![block(p, FOOT, &(p + 8).to_string())];
        if p == 2 {
            on_page.push(block(p, [40.0, 300.0, 48.0, 306.0], "34"));
        }
        on_page
    });
    assert_eq!(got, some(&["9", "10", "11", "12"]));
}

#[test]
fn roman_numerals_in_front_are_reported_as_printed() {
    let folios = ["", "ii", "iii", "iv", "1", "2", "3"];
    let got = printed(6, |p| match folios[p as usize - 1] {
        "" => vec![],
        // the chapter number of a contents line, beside the text
        "iii" => vec![
            block(p, [500.0, 222.0, 506.0, 232.0], "2"),
            block(p, FOOT, "iii"),
        ],
        // a chapter opens with its number at the foot, the pages after it print it at the head
        "1" => vec![block(p, FOOT, "1")],
        n => vec![block(p, if p > 5 { HEAD } else { FOOT }, n)],
    });
    assert_eq!(got, some(&["", "ii", "iii", "iv", "1", "2"]));
}

#[test]
fn a_four_digit_journal_page_is_reported() {
    let got = printed(3, |p| vec![block(p, HEAD, &(1426 + p).to_string())]);
    assert_eq!(got, some(&["1427", "1428", "1429"]));
}

#[test]
fn numbered_headings_that_open_three_pages_in_a_row_are_no_printed_pages() {
    let got = printed(3, |p| {
        vec![
            block(p, [70.0, 40.0, 76.0, 52.0], &p.to_string()),
            block(p, [88.0, 40.0, 300.0, 52.0], "A Section Title"),
        ]
    });
    assert_eq!(got, some(&["", "", ""]));
}

#[test]
fn a_number_in_the_line_of_a_running_head_counts() {
    let got = printed(3, |p| {
        vec![
            block(p, [70.0, 40.0, 76.0, 50.0], &(p + 1).to_string()),
            block(p, [300.0, 40.0, 500.0, 50.0], "Author and Author"),
        ]
    });
    assert_eq!(got, some(&["2", "3", "4"]));
}

#[test]
fn a_number_with_a_line_under_it_counts_when_three_pages_agree() {
    let under = |p| block(p, [70.0, 760.0, 540.0, 770.0], "Copyright of this page");
    let three = printed(3, |p| vec![block(p, FOOT, &p.to_string()), under(p)]);
    assert_eq!(three, some(&["1", "2", "3"]));
    let two = printed(2, |p| vec![block(p, FOOT, &p.to_string()), under(p)]);
    assert_eq!(two, some(&["", ""]), "two pages are too few");
}

#[test]
fn a_number_at_the_foot_is_not_borne_out_by_one_inside_the_next_page() {
    // A title page ends with "1"; the "2" on the next sheet has a line of text under it.
    let got = printed(2, |p| match p {
        1 => vec![block(1, FOOT, "1")],
        _ => vec![
            block(p, FOOT, "2"),
            block(p, [70.0, 760.0, 540.0, 770.0], "The last line of the sheet"),
        ],
    });
    assert_eq!(got, some(&["", ""]));
}

#[test]
fn the_marks_of_a_ruler_are_no_printed_pages() {
    let got = printed(4, |p| {
        (1..=6)
            .map(|i| {
                let x = 72.0 * i as f32;
                block(p, [x, 9.0, x + 4.0, 17.0], &i.to_string())
            })
            .collect()
    });
    assert_eq!(got, some(&["", "", "", ""]));
}

#[test]
fn without_boxes_a_number_counts_when_three_pages_agree() {
    let zero = [0.0; 4];
    let got = printed_in(&test_db(), COORD_NONE, 4, |p| {
        let mut on_page = vec![block(p, zero, &(p + 10).to_string())];
        if p == 2 {
            on_page.push(block(p, zero, "8"));
        }
        on_page
    });
    assert_eq!(got, some(&["11", "12", "13", "14"]));
    let lone = printed_in(&test_db(), COORD_NONE, 4, |p| match p {
        3 => vec![block(p, zero, "8")],
        4 => vec![block(p, zero, "9")],
        _ => vec![],
    });
    assert_eq!(lone, some(&["", "", "", ""]));
}

#[test]
fn one_sheet_with_two_numbers_that_fit_bears_out_as_one() {
    let zero = [0.0; 4];
    let got = printed_in(&test_db(), COORD_NONE, 3, |p| match p {
        1 => vec![block(p, zero, "1")],
        3 => vec![block(p, zero, "3"), block(p, zero, "3")],
        _ => vec![],
    });
    assert_eq!(got, some(&["", "", ""]));
}
