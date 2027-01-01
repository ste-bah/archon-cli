//! Tests of a match's fragments: chunk-local byte offsets, the page from the
//! page-break map or the fuzzy alignment, the sentence-tight box and the printed page.

use super::*;
use crate::models::{ChunkBlock, Locator, LocatorKind, PageBreak};
use crate::quote_verify::find_fragment_bboxes;
use crate::quote_verify::quote_verify_tests::{chunk, insert, test_db};

// ---- sub-span offsets, page from the page-break map, sentence-tight bbox ----------

fn insert_sentence(
    db: &DbInstance,
    chunk_id: &str,
    idx: u32,
    s: usize,
    e: usize,
    page: u32,
    bbox: &str,
) {
    let mut params = std::collections::BTreeMap::new();
    params.insert("cid".to_string(), cozo::DataValue::from(chunk_id));
    params.insert("idx".to_string(), cozo::DataValue::from(idx as i64));
    params.insert("s".to_string(), cozo::DataValue::from(s as i64));
    params.insert("e".to_string(), cozo::DataValue::from(e as i64));
    params.insert("p".to_string(), cozo::DataValue::from(page as i64));
    params.insert("b".to_string(), cozo::DataValue::from(bbox));
    db.run_script(
        "?[chunk_id, sentence_idx, byte_start, byte_end, text_sha256, page, bbox, derivation_version] <- \
         [[$cid, $idx, $s, $e, 'h', $p, $b, 'test']] \
         :put doc_chunk_sentences {chunk_id, sentence_idx => byte_start, byte_end, text_sha256, page, bbox, derivation_version}",
        params,
        cozo::ScriptMutability::Mutable,
    )
    .unwrap();
}

#[test]
fn page_at_follows_the_break_map() {
    let breaks = vec![
        PageBreak {
            chunk_id: "c".into(),
            offset_in_chunk: 0,
            page: 4,
        },
        PageBreak {
            chunk_id: "c".into(),
            offset_in_chunk: 120,
            page: 5,
        },
    ];
    assert_eq!(page_at(&breaks, 0), Some(4));
    assert_eq!(page_at(&breaks, 119), Some(4));
    assert_eq!(page_at(&breaks, 120), Some(5));
    assert_eq!(page_at(&breaks, 9_999), Some(5));
    assert_eq!(page_at(&[], 3), None, "no map → no page claim");
}

#[test]
fn exact_match_reports_chunk_local_byte_offsets_per_fragment() {
    let db = test_db();
    let c0 = chunk("d", 0, 4, "the actualization of a living");
    let c1 = chunk("d", 1, 5, "body is its energeia and end");
    insert(&db, &c0, Some("[10,20,300,40]"));
    insert(&db, &c1, Some("[10,50,300,70]"));
    let loc = find_fragment_bboxes(&db, "d", "a living  body is its energeia and")
        .unwrap()
        .expect("located");
    assert_eq!(loc.fragments.len(), 2);
    let f0 = &loc.fragments[0];
    let f1 = &loc.fragments[1];
    // Each fragment's span slices ITS chunk to exactly the matched part.
    assert_eq!(
        &c0.content[f0.byte_start.unwrap()..f0.byte_end.unwrap()],
        "a living"
    );
    assert_eq!(
        &c1.content[f1.byte_start.unwrap()..f1.byte_end.unwrap()],
        "body is its energeia and"
    );
    assert_eq!(
        f0.byte_end,
        Some(c0.content.len()),
        "runs to the end of the first chunk"
    );
    assert_eq!(
        f1.byte_start,
        Some(0),
        "starts at the top of the second chunk"
    );
    // No page-break rows and no sentence/block rows: page falls back to the spatial page,
    // tight bbox is absent rather than invented.
    assert_eq!((f0.page, f1.page), (4, 5));
    assert_eq!(f0.tight_bbox, None);
}

#[test]
fn offsets_survive_multibyte_text_before_the_match() {
    let db = test_db();
    let c = chunk(
        "d",
        0,
        2,
        "Über die Bewegung — φαντασία is a movement of the soul",
    );
    insert(&db, &c, None);
    let loc = find_fragment_bboxes(&db, "d", "is a movement of the soul")
        .unwrap()
        .expect("located");
    let f = &loc.fragments[0];
    assert_eq!(
        &c.content[f.byte_start.unwrap()..f.byte_end.unwrap()],
        "is a movement of the soul"
    );
}

#[test]
fn page_comes_from_the_break_map_not_the_chunk_start() {
    let db = test_db();
    let text = "first page text ends here.\n\nSecond page sentence about gaze error begins.";
    let c = chunk("d", 0, 4, text);
    insert(&db, &c, Some("[0,0,500,700]"));
    let second = text.find("Second").unwrap();
    store::insert_page_breaks(
        &db,
        &[
            PageBreak {
                chunk_id: c.chunk_id.clone(),
                offset_in_chunk: 0,
                page: 4,
            },
            PageBreak {
                chunk_id: c.chunk_id.clone(),
                offset_in_chunk: second,
                page: 5,
            },
        ],
    )
    .unwrap();
    // A number is taken for the printed page number when the sheets after it go on counting.
    for (page, value) in [(5, "1427"), (6, "1428"), (7, "1429")] {
        store::insert_locator(
            &db,
            &Locator {
                locator_id: format!("loc-d-{page}"),
                document_id: "d".into(),
                page_num: page,
                kind: LocatorKind::PageNumber,
                value: value.into(),
                bbox: "".into(),
            },
        )
        .unwrap();
    }
    let on_p5 = find_fragment_bboxes(&db, "d", "sentence about gaze error")
        .unwrap()
        .expect("located");
    assert_eq!(
        on_p5.fragments[0].page, 5,
        "second page of a two-page chunk"
    );
    assert_eq!(on_p5.page_start, 5);
    assert_eq!(on_p5.page_end, 5);
    assert_eq!(on_p5.fragments[0].page_printed.as_deref(), Some("1427"));
    let on_p4 = find_fragment_bboxes(&db, "d", "first page text ends")
        .unwrap()
        .expect("located");
    assert_eq!(on_p4.fragments[0].page, 4);
    assert_eq!(
        on_p4.fragments[0].page_printed, None,
        "no locator on page 4"
    );
}

#[test]
fn tight_bbox_is_the_union_of_overlapping_sentence_boxes_on_the_page() {
    let db = test_db();
    let text = "Alpha sentence one. Beta sentence two here. Gamma sentence three.";
    let c = chunk("d", 0, 3, text);
    insert(&db, &c, Some("[0,0,500,700]"));
    let (a0, a1) = (0, text.find(" Beta").unwrap());
    let (b0, b1) = (a1 + 1, text.find(" Gamma").unwrap());
    let (g0, g1) = (b1 + 1, text.len());
    insert_sentence(&db, &c.chunk_id, 0, a0, a1, 3, "[10,10,200,20]");
    insert_sentence(&db, &c.chunk_id, 1, b0, b1, 3, "[10,30,220,40]");
    insert_sentence(&db, &c.chunk_id, 2, g0, g1, 3, "[10,50,240,60]");
    let loc = find_fragment_bboxes(&db, "d", "Beta sentence two here")
        .unwrap()
        .expect("located");
    assert_eq!(loc.fragments[0].tight_bbox, Some([10.0, 30.0, 220.0, 40.0]));
    // A quote crossing two sentences takes their union; the chunk box is untouched.
    let two = find_fragment_bboxes(&db, "d", "two here. Gamma sentence")
        .unwrap()
        .expect("located");
    assert_eq!(two.fragments[0].tight_bbox, Some([10.0, 30.0, 240.0, 60.0]));
    assert_eq!(two.fragments[0].bbox, Some([0.0, 0.0, 500.0, 700.0]));
}

#[test]
fn tight_bbox_falls_back_to_blocks_when_no_sentence_rows() {
    let db = test_db();
    let text = "Block one text here. Block two text there.";
    let c = chunk("d", 0, 2, text);
    insert(&db, &c, Some("[0,0,500,700]"));
    let split = text.find(" Block two").unwrap() + 1;
    store::insert_chunk_blocks(
        &db,
        &[
            ChunkBlock {
                chunk_id: c.chunk_id.clone(),
                block_idx: 0,
                char_start: 0,
                char_end: split,
                page: 2,
                x0: 5.0,
                y0: 5.0,
                x1: 100.0,
                y1: 15.0,
                block_type: "Text".into(),
                text_hash: "".into(),
            },
            ChunkBlock {
                chunk_id: c.chunk_id.clone(),
                block_idx: 1,
                char_start: split,
                char_end: text.len(),
                page: 2,
                x0: 5.0,
                y0: 25.0,
                x1: 120.0,
                y1: 35.0,
                block_type: "Text".into(),
                text_hash: "".into(),
            },
        ],
    )
    .unwrap();
    let loc = find_fragment_bboxes(&db, "d", "Block two text there")
        .unwrap()
        .expect("located");
    assert_eq!(loc.fragments[0].tight_bbox, Some([5.0, 25.0, 120.0, 35.0]));
}

#[test]
fn fuzzy_match_carries_no_offsets_and_no_tight_bbox() {
    let db = test_db();
    let c = chunk("d", 0, 7, "imagination or phantasia is a movement");
    insert(&db, &c, Some("[0,0,100,20]"));
    insert_sentence(&db, &c.chunk_id, 0, 0, c.content.len(), 7, "[1,1,90,19]");
    let loc = find_fragment_bboxes(&db, "d", "phantasa is a motion")
        .unwrap()
        .expect("fuzzy located");
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    let f = &loc.fragments[0];
    assert_eq!((f.byte_start, f.byte_end), (None, None), "never fabricated");
    assert_eq!(f.tight_bbox, None);
    assert_eq!(f.page, 7, "page falls back to the chunk's spatial page");
    assert_eq!(f.page_basis, "chunk");
}

#[test]
fn fuzzy_match_page_follows_the_alignment_inside_a_two_page_chunk() {
    let db = test_db();
    let text = "Page four opens with a paragraph about calibration targets and drift.\n\n\
                Page five states that microsaccades made to the target location resulted in higher memory performance.";
    let c = chunk("d", 0, 4, text);
    insert(&db, &c, Some("[0,0,500,700]"));
    let second = text.find("Page five").unwrap();
    store::insert_page_breaks(
        &db,
        &[
            PageBreak {
                chunk_id: c.chunk_id.clone(),
                offset_in_chunk: 0,
                page: 4,
            },
            PageBreak {
                chunk_id: c.chunk_id.clone(),
                offset_in_chunk: second,
                page: 5,
            },
        ],
    )
    .unwrap();
    // Drifted quote of the page-5 sentence (two word changes): fuzzy, no offsets, but the
    // alignment sits on page 5 and says so.
    let loc = find_fragment_bboxes(
        &db,
        "d",
        "microsaccades made to target location resulted in higher memory performances",
    )
    .unwrap()
    .expect("fuzzy located");
    assert_eq!(loc.match_kind, MatchKind::Fuzzy);
    let f = &loc.fragments[0];
    assert_eq!((f.byte_start, f.byte_end), (None, None));
    assert_eq!(f.page, 5);
    assert_eq!(f.page_basis, "alignment");
    assert_eq!((loc.page_start, loc.page_end), (5, 5));
    // The same drifted quote of the page-4 sentence stays on page 4.
    let p4 = find_fragment_bboxes(
        &db,
        "d",
        "opens with a paragraph on calibration targets and drift",
    )
    .unwrap()
    .expect("fuzzy located");
    assert_eq!(p4.fragments[0].page, 4);
    assert_eq!(p4.fragments[0].page_basis, "alignment");
}
