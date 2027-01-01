//! Tests of a quote that runs over a page break inside one chunk: one fragment per page, each
//! with the bytes and the boxes of its own page. The documents are stored the way an ingest
//! stores them (chunks, block rows, page breaks, boxes, sentences).

use archon_ingest_ext::chunk::{Block, BlockType};
use cozo::DbInstance;

use crate::block_chunking::{COORD_NONE, COORD_PDF_NATIVE, persist_block_chunks};
use crate::models::{ChunkArtifact, Locator, LocatorKind, PageBreak};
use crate::quote_verify::quote_verify_tests::{chunk, insert, test_db};
use crate::quote_verify::{MatchKind, QuoteLocation, Verdict, find_fragment_bboxes};
use crate::store;

const B1: [f32; 4] = [50.0, 600.0, 300.0, 640.0];
const B2: [f32; 4] = [50.0, 80.0, 300.0, 120.0];
const B3: [f32; 4] = [60.0, 90.0, 310.0, 130.0];

fn block(block_type: BlockType, page: u32, bbox: [f32; 4], text: &str) -> Block {
    Block {
        block_type,
        text: text.to_string(),
        bbox,
        page,
    }
}

fn text(page: u32, bbox: [f32; 4], text: &str) -> Block {
    block(BlockType::Text, page, bbox, text)
}

fn ingest(db: &DbInstance, blocks: &[Block], coord_space: &str) -> Vec<ChunkArtifact> {
    let (chunks, _) =
        persist_block_chunks(db, "d", "ocr-d", "ocr_text", blocks, coord_space, false).unwrap();
    crate::sentence_index::rebuild_document(db, "d").unwrap();
    assert_eq!(chunks.len(), 1, "the pages share one chunk");
    chunks
}

fn locate(db: &DbInstance, quote: &str) -> QuoteLocation {
    find_fragment_bboxes(db, "d", quote)
        .unwrap()
        .expect("located")
}

/// Each fragment as (page, the stored text its bytes select).
fn parts<'a>(chunks: &'a [ChunkArtifact], loc: &QuoteLocation) -> Vec<(u32, &'a str)> {
    loc.fragments
        .iter()
        .map(|f| {
            let span = f.byte_start.expect("offsets")..f.byte_end.expect("offsets");
            (f.page, &chunks[0].content[span])
        })
        .collect()
}

fn two_pages() -> [Block; 3] {
    [
        text(
            1,
            B1,
            "The guide opens here. New authors read this sentence first.",
        ),
        text(2, B2, "Older authors read that sentence next."),
        text(2, [50.0, 400.0, 300.0, 440.0], "The rest of page two."),
    ]
}

#[test]
fn a_quote_over_a_page_break_gives_one_fragment_per_page() {
    let db = test_db();
    let chunks = ingest(&db, &two_pages(), COORD_PDF_NATIVE);
    let loc = locate(
        &db,
        "New authors read this sentence first. Older authors read that sentence next.",
    );
    assert_eq!(
        parts(&chunks, &loc),
        [
            (1, "New authors read this sentence first."),
            (2, "Older authors read that sentence next."),
        ]
    );
    assert_eq!((loc.page_start, loc.page_end), (1, 2));
    let (f1, f2) = (&loc.fragments[0], &loc.fragments[1]);
    assert_eq!((f1.tight_bbox, f2.tight_bbox), (Some(B1), Some(B2)));
    assert_eq!((f1.page_basis, f2.page_basis), ("offsets", "offsets"));
    // Between the two parts lies the break itself and nothing else.
    let gap = f1.byte_end.unwrap()..f2.byte_start.unwrap();
    assert_eq!(chunks[0].content[gap].trim(), "");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!(
        loc.source_span,
        "New authors read this sentence first.\n\nOlder authors read that sentence next."
    );
}

#[test]
fn a_fragment_on_the_second_page_has_the_chunks_box_on_that_page() {
    let db = test_db();
    ingest(&db, &two_pages(), COORD_PDF_NATIVE);
    let loc = locate(
        &db,
        "read this sentence first. Older authors read that sentence",
    );
    assert_eq!(loc.fragments[0].bbox, Some(B1));
    assert_eq!(
        loc.fragments.last().unwrap().bbox,
        Some([50.0, 80.0, 300.0, 440.0]),
        "the chunk's two blocks on page 2"
    );
    let second = locate(&db, "Older authors read that sentence next.");
    assert_eq!(second.fragments[0].page, 2);
    assert_eq!(second.fragments[0].bbox, Some([50.0, 80.0, 300.0, 440.0]));
}

#[test]
fn a_quote_that_ends_or_begins_at_the_page_break_is_one_fragment() {
    let db = test_db();
    let chunks = ingest(&db, &two_pages(), COORD_PDF_NATIVE);
    let before = locate(&db, "New authors read this sentence first.");
    assert_eq!(
        parts(&chunks, &before),
        [(1, "New authors read this sentence first.")]
    );
    assert_eq!((before.page_start, before.page_end), (1, 1));
    let after = locate(&db, "Older authors read that sentence next.");
    assert_eq!(
        parts(&chunks, &after),
        [(2, "Older authors read that sentence next.")]
    );
    assert_eq!((after.page_start, after.page_end), (2, 2));
}

#[test]
fn a_quote_over_two_page_breaks_gives_three_fragments() {
    let db = test_db();
    let blocks = [
        text(4, B1, "The first page ends with these words."),
        text(5, B2, "One line fills the page between."),
        text(6, B3, "The third page begins with these words."),
    ];
    let chunks = ingest(&db, &blocks, COORD_PDF_NATIVE);
    let loc = locate(
        &db,
        "ends with these words. One line fills the page between. The third page begins",
    );
    assert_eq!(
        parts(&chunks, &loc),
        [
            (4, "ends with these words."),
            (5, "One line fills the page between."),
            (6, "The third page begins"),
        ]
    );
    let boxes: Vec<_> = loc.fragments.iter().map(|f| f.tight_bbox).collect();
    assert_eq!(boxes, [Some(B1), Some(B2), Some(B3)]);
    assert_eq!((loc.page_start, loc.page_end), (4, 6));
}

#[test]
fn a_quote_over_a_page_break_and_an_equation_keeps_every_page() {
    // The equation closes page 1 in the first document and lies inside page 2 in the second.
    let eq = [60.0, 660.0, 290.0, 690.0];
    let db = test_db();
    let chunks = ingest(
        &db,
        &[
            text(1, B1, "The kernel follows as"),
            block(BlockType::Equation, 1, eq, r"K = W^{\top} W \tag{7}"),
            text(2, B2, "where the weights are known."),
        ],
        COORD_PDF_NATIVE,
    );
    let loc = locate(&db, "The kernel follows as where the weights are known.");
    assert_eq!(loc.verdict(), Verdict::Stepped);
    assert_eq!(
        parts(&chunks, &loc),
        [
            (1, "The kernel follows as"),
            (2, "where the weights are known.")
        ]
    );
    assert_eq!((loc.page_start, loc.page_end), (1, 2));

    let db = test_db();
    let chunks = ingest(
        &db,
        &[
            text(1, B1, "We begin on this page."),
            text(2, B2, "The kernel follows as"),
            block(BlockType::Equation, 2, eq, r"K = W^{\top} W \tag{7}"),
            text(
                2,
                [50.0, 700.0, 300.0, 720.0],
                "where the weights are known.",
            ),
        ],
        COORD_PDF_NATIVE,
    );
    let loc = locate(
        &db,
        "We begin on this page. The kernel follows as where the weights are known.",
    );
    assert_eq!(loc.steps_over.len(), 1);
    assert_eq!(
        parts(&chunks, &loc),
        [
            (1, "We begin on this page."),
            (2, "The kernel follows as"),
            (2, "where the weights are known."),
        ]
    );
    assert_eq!(loc.fragments[0].tight_bbox, Some(B1));
    assert_eq!(loc.fragments[1].tight_bbox, Some(B2));
}

#[test]
fn a_document_read_without_boxes_has_the_pages_and_no_boxes() {
    let db = test_db();
    let chunks = ingest(&db, &two_pages(), COORD_NONE);
    let loc = locate(
        &db,
        "New authors read this sentence first. Older authors read that sentence next.",
    );
    assert_eq!(
        parts(&chunks, &loc),
        [
            (1, "New authors read this sentence first."),
            (2, "Older authors read that sentence next."),
        ]
    );
    assert_eq!((loc.page_start, loc.page_end), (1, 2));
    for f in &loc.fragments {
        assert_eq!((f.bbox, f.tight_bbox), (None, None));
    }
}

#[test]
fn a_fuzzy_match_over_a_page_break_stays_one_fragment() {
    let db = test_db();
    ingest(&db, &two_pages(), COORD_PDF_NATIVE);
    let loc = locate(
        &db,
        "New authors read this sentence once. Older authors read that sentence later.",
    );
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    assert_eq!(loc.fragments.len(), 1);
    let f = &loc.fragments[0];
    assert_eq!((f.page, f.page_basis), (1, "alignment"));
    assert_eq!((f.byte_start, f.tight_bbox), (None, None));
    assert_eq!((loc.page_start, loc.page_end), (1, 1));
}

#[test]
fn a_fuzzy_match_on_the_first_page_keeps_the_chunks_box() {
    let db = test_db();
    ingest(&db, &two_pages(), COORD_PDF_NATIVE);
    let loc = locate(&db, "New authors read this sentence earlier.");
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    let f = &loc.fragments[0];
    // The alignment sits on the chunk's first page, the page the chunk box belongs to.
    assert_eq!((f.page, f.page_basis), (1, "alignment"));
    assert_eq!(f.bbox, Some(B1));
}

#[test]
fn a_fuzzy_match_over_both_pages_has_the_box_of_the_page_it_starts_on() {
    let db = test_db();
    ingest(&db, &two_pages(), COORD_PDF_NATIVE);
    // "first" -> "once" and "next" -> "later": the alignment starts on page 1 and ends on page 2.
    let loc = locate(
        &db,
        "New authors read this sentence once. Older authors read that sentence later.",
    );
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    let f = &loc.fragments[0];
    assert_eq!((f.page, f.page_basis), (1, "alignment"));
    assert_eq!(f.bbox, Some(B1), "the page the alignment starts on");
}

#[test]
fn a_fuzzy_match_on_the_second_page_has_the_chunks_box_on_that_page() {
    let db = test_db();
    ingest(&db, &two_pages(), COORD_PDF_NATIVE);
    // "read" dropped from the page-2 sentence, so the alignment runs to the end of the chunk.
    let loc = locate(
        &db,
        "Older authors that sentence next. The rest of page two.",
    );
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    let f = &loc.fragments[0];
    assert_eq!((f.page, f.page_basis), (2, "alignment"));
    assert_eq!(
        f.bbox,
        Some([50.0, 80.0, 300.0, 440.0]),
        "the chunk's two blocks on page 2"
    );
}

#[test]
fn a_fuzzy_match_on_a_page_the_spatial_row_does_not_list_has_no_box() {
    let db = test_db();
    let mut c = chunk(
        "d",
        0,
        3,
        "End.\n\nThe moss kept more water than the grass did.",
    );
    c.page_end = 4;
    // A spatial row whose per-page list is empty: it has the box of page 3 and nothing else.
    insert(&db, &c, Some("[10,20,300,40]"));
    store::insert_page_breaks(
        &db,
        &[
            PageBreak {
                chunk_id: c.chunk_id.clone(),
                offset_in_chunk: 0,
                page: 3,
            },
            PageBreak {
                chunk_id: c.chunk_id.clone(),
                offset_in_chunk: 6,
                page: 4,
            },
        ],
    )
    .unwrap();
    // "more" dropped, so the alignment starts past the break, on page 4.
    let loc = locate(&db, "The moss kept water than the grass did.");
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    let f = &loc.fragments[0];
    assert_eq!((f.page, f.page_basis), (4, "alignment"));
    assert_eq!(f.bbox, None, "no box for page 4, never the box of page 3");
}

// ---- chunks without page-break rows, as older versions stored them ----------------------------

/// A chunk over pages 3 and 4 with no page-break rows and no boxes; three sheets in a row print
/// their number.
fn chunk_without_breaks(db: &DbInstance) {
    let mut c = chunk(
        "d",
        0,
        3,
        "Grass grows on the third page.\n\nMoss kept more water than grass at the same depth.",
    );
    c.page_end = 4;
    insert(db, &c, None);
    for page in 3..=5 {
        let locator = Locator {
            locator_id: format!("loc-d-{page}"),
            document_id: "d".into(),
            page_num: page,
            kind: LocatorKind::PageNumber,
            value: (page + 10).to_string(),
            bbox: String::new(),
        };
        crate::store::insert_locator(db, &locator).unwrap();
    }
}

#[test]
fn without_page_breaks_an_exact_match_has_the_pages_of_its_chunk() {
    let db = test_db();
    chunk_without_breaks(&db);
    let loc = locate(&db, "Moss kept more water than grass at the same depth");
    assert_eq!(loc.match_kind, MatchKind::Exact);
    assert_eq!((loc.page_start, loc.page_end), (3, 4));
    let f = &loc.fragments[0];
    assert_eq!((f.page, f.page_basis), (3, "chunk"));
    assert!(f.byte_start.is_some());
}

#[test]
fn without_page_breaks_a_fuzzy_match_has_the_pages_of_its_chunk() {
    let db = test_db();
    chunk_without_breaks(&db);
    let loc = locate(
        &db,
        "Moss kept far more water than grass at that same depth",
    );
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    assert_eq!((loc.page_start, loc.page_end), (3, 4));
    assert_eq!(loc.fragments[0].page_basis, "chunk");
}

#[test]
fn without_page_breaks_the_printed_number_of_a_chunk_over_two_pages_is_not_known() {
    let db = test_db();
    chunk_without_breaks(&db);
    let loc = locate(&db, "Moss kept more water than grass at the same depth");
    assert_eq!(loc.fragments[0].page_printed, None);
    // A chunk on one page leaves no doubt.
    insert(
        &db,
        &chunk("d", 1, 5, "Ferns stand on the fifth page."),
        None,
    );
    let one = locate(&db, "Ferns stand on the fifth page.");
    assert_eq!((one.page_start, one.page_end), (5, 5));
    assert_eq!(one.fragments[0].page_printed.as_deref(), Some("15"));
}

#[test]
fn a_match_into_a_chunk_without_page_breaks_ends_on_that_chunks_last_page() {
    let db = test_db();
    chunk_without_breaks(&db);
    let mut next = chunk("d", 1, 5, "Ferns stand there too.\n\nThey need shade.");
    next.page_end = 6;
    insert(&db, &next, None);
    let loc = locate(&db, "grass at the same depth. Ferns stand there too.");
    assert_eq!(loc.fragments.len(), 2);
    assert_eq!((loc.page_start, loc.page_end), (3, 6));
}
