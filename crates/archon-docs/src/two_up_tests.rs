use super::*;
use archon_ingest_ext::chunk::BlockType;

fn blk(page: u32, bbox: [f32; 4]) -> Block {
    Block {
        block_type: BlockType::Text,
        text: "x".into(),
        bbox,
        page,
    }
}

#[test]
fn detects_a_central_gutter() {
    // Left column x[65,410], right column x[425,778] — a clear seam near the centre.
    let boxes = [
        [65.0, 60.0, 410.0, 120.0],
        [66.0, 130.0, 405.0, 250.0],
        [457.0, 70.0, 778.0, 140.0],
        [458.0, 150.0, 777.0, 400.0],
    ];
    let g = detect_gutter(&boxes).expect("gutter");
    assert!(g > 410.0 && g < 457.0, "gutter between the columns: {g}");
}

#[test]
fn single_column_has_no_gutter() {
    let boxes = [
        [65.0, 60.0, 410.0, 120.0],
        [66.0, 130.0, 405.0, 250.0],
        [64.0, 260.0, 408.0, 400.0],
        [67.0, 410.0, 409.0, 500.0],
    ];
    assert!(detect_gutter(&boxes).is_none());
}

// H-2: a single-column page with ONE isolated far-right block (a page number / marginal note)
// opens a wide central x-gap that the old single-projection detector accepted as a seam. The
// "min blocks on both sides" guard rejects it (only one block sits right of the candidate seam).
#[test]
fn isolated_right_block_is_not_a_gutter() {
    let boxes = [
        [50.0, 60.0, 200.0, 90.0],   // left column
        [50.0, 100.0, 210.0, 130.0], // left column
        [50.0, 140.0, 205.0, 170.0], // left column
        [50.0, 180.0, 208.0, 210.0], // left column
        [600.0, 60.0, 750.0, 90.0],  // one lone right-hand block
    ];
    // Sanity: the raw gap IS central & wide (this is what the old detector keyed on).
    assert!(
        detect_gutter(&boxes).is_none(),
        "one right block must not fabricate a seam"
    );
}

// H-2: a left column spanning the whole page plus a right-hand cluster confined to the TOP
// (e.g. a header note or a top-corner figure) passes the "≥2 blocks each side" check but shows
// two-column structure in only ONE vertical band. The y-band corroboration guard rejects it.
#[test]
fn top_clustered_right_notes_are_not_a_gutter() {
    let boxes = [
        [50.0, 60.0, 300.0, 100.0],   // left, top
        [50.0, 200.0, 300.0, 240.0],  // left, middle
        [50.0, 340.0, 300.0, 380.0],  // left, bottom
        [600.0, 60.0, 750.0, 90.0],   // right, top only
        [600.0, 110.0, 750.0, 140.0], // right, top only
    ];
    assert!(
        detect_gutter(&boxes).is_none(),
        "right content confined to one band must not corroborate a full-height seam"
    );
}

// CR-4: a seeded doc that is actually SINGLE-column must NOT be remapped — the gate skips it so
// the page stride is never silently doubled. `should_remap_two_up` is the pure decision the
// ingest pipeline consults before calling `remap_two_up`.
#[test]
fn seeded_single_column_doc_skips_remap() {
    // Three single-column sheets (no central gutter on any).
    let col = |p: u32| {
        vec![
            blk(p, [60.0, 60.0, 520.0, 110.0]),
            blk(p, [60.0, 130.0, 515.0, 200.0]),
            blk(p, [60.0, 220.0, 518.0, 300.0]),
            blk(p, [60.0, 320.0, 516.0, 400.0]),
        ]
    };
    let mut blocks = Vec::new();
    blocks.extend(col(1));
    blocks.extend(col(2));
    blocks.extend(col(3));
    assert!(two_up_sheet_fraction(&blocks) < MIN_TWO_UP_SHEET_FRACTION);
    assert!(
        !should_remap_two_up(&blocks, false),
        "1-up doc must skip the seeded remap"
    );
    // The escape hatch still forces it when the scholar knows better.
    assert!(
        should_remap_two_up(&blocks, true),
        "ARCHON_FORCE_TWO_UP overrides the gate"
    );
}

// CR-4: a genuinely 2-up doc clears the gate.
#[test]
fn seeded_two_up_doc_passes_gate() {
    let sheet = |p: u32| {
        vec![
            blk(p, [65.0, 60.0, 410.0, 120.0]),   // left
            blk(p, [66.0, 130.0, 405.0, 250.0]),  // left
            blk(p, [457.0, 70.0, 778.0, 140.0]),  // right
            blk(p, [458.0, 150.0, 777.0, 400.0]), // right
        ]
    };
    let mut blocks = Vec::new();
    blocks.extend(sheet(1));
    blocks.extend(sheet(2));
    assert!(two_up_sheet_fraction(&blocks) >= MIN_TWO_UP_SHEET_FRACTION);
    assert!(should_remap_two_up(&blocks, false));
}

// H-1: a genuine 2-up doc with ONE gutter-undetected sheet must mark that sheet unresolved
// (sentinel) rather than fold its recto content onto the verso page.
#[test]
fn gutter_undetected_sheet_is_unresolved_not_verso() {
    let two_up_sheet = |p: u32| {
        vec![
            blk(p, [65.0, 60.0, 410.0, 120.0]),   // left  (verso)
            blk(p, [66.0, 130.0, 405.0, 250.0]),  // left
            blk(p, [457.0, 70.0, 778.0, 140.0]),  // right (recto)
            blk(p, [458.0, 150.0, 777.0, 400.0]), // right
        ]
    };
    let mut blocks = two_up_sheet(1);
    // Sheet 2: a single-column (no gutter) sheet embedded in the 2-up doc — one recto-side and
    // one verso-side block, but no detectable seam.
    blocks.push(blk(2, [60.0, 60.0, 520.0, 110.0]));
    blocks.push(blk(2, [60.0, 130.0, 515.0, 200.0]));
    let (out, diag) = remap_two_up(blocks, 16);
    // Sheet 1 resolves normally: verso 16, recto 17.
    assert_eq!(out[0].page, 16);
    assert_eq!(out[2].page, 17);
    // Sheet 2's blocks are UNRESOLVED (sentinel), NOT folded to verso page 18.
    assert_eq!(out[4].page, FRONT_MATTER_SENTINEL);
    assert_eq!(out[5].page, FRONT_MATTER_SENTINEL);
    assert_eq!(diag.unresolved_sheets, 1);
    assert_eq!(diag.unresolved_blocks, 2);
    assert_eq!(diag.two_up_sheets, 1);
}

#[test]
fn remaps_two_sheets_to_four_book_pages() {
    // sheet 1: 2 left + 1 right; sheet 2: 1 left + 1 right. first_page=16.
    let blocks = vec![
        blk(1, [65.0, 60.0, 410.0, 120.0]),   // s1 left  → 16
        blk(1, [66.0, 130.0, 405.0, 250.0]),  // s1 left  → 16
        blk(1, [457.0, 70.0, 778.0, 140.0]),  // s1 right → 17
        blk(1, [458.0, 150.0, 777.0, 400.0]), // s1 right → 17
        blk(2, [65.0, 60.0, 410.0, 120.0]),   // s2 left  → 18
        blk(2, [66.0, 130.0, 405.0, 250.0]),  // s2 left  → 18
        blk(2, [457.0, 70.0, 778.0, 140.0]),  // s2 right → 19
        blk(2, [458.0, 150.0, 777.0, 400.0]), // s2 right → 19
    ];
    let (out, diag) = remap_two_up(blocks, 16);
    let pages: Vec<u32> = out.iter().map(|b| b.page).collect();
    assert_eq!(pages, vec![16, 16, 17, 17, 18, 18, 19, 19]);
    assert_eq!(diag.two_up_sheets, 2);
    assert_eq!((diag.min_page, diag.max_page), (16, 19));
}

#[test]
fn side_is_per_block_not_reading_order() {
    // Interleaved reading order (L,R,L,R) must still assign correct sides.
    let blocks = vec![
        blk(1, [65.0, 60.0, 410.0, 120.0]),   // left  → 16
        blk(1, [457.0, 70.0, 778.0, 140.0]),  // right → 17
        blk(1, [66.0, 130.0, 405.0, 250.0]),  // left  → 16
        blk(1, [458.0, 150.0, 777.0, 400.0]), // right → 17
    ];
    let (out, _) = remap_two_up(blocks, 16);
    assert_eq!(
        out.iter().map(|b| b.page).collect::<Vec<_>>(),
        vec![16, 17, 16, 17]
    );
}

#[test]
fn seed_lookup_by_basename() {
    let mut map = BTreeMap::new();
    map.insert("Foo (2005) [My Copy].pdf".to_string(), 16i32);
    assert_eq!(
        first_page_for(&map, "/abs/path/Foo (2005) [My Copy].pdf"),
        Some(16)
    );
    assert_eq!(first_page_for(&map, "/abs/path/Other.pdf"), None);
}

#[test]
fn negative_seed_maps_body_and_sentinels_front_matter() {
    // A front-matter book, seed -2: sheet idx0 = [-2|-1] → all sentinel; idx1 = [0|1] → left
    // sentinel, right = body p.1; idx2 = [2|3]. Body is always positive; nothing negative is
    // ever stored. Four blocks per sheet so detect_gutter (needs >=4) finds the seam.
    let sheet = |p: u32| {
        vec![
            blk(p, [65.0, 60.0, 410.0, 120.0]),   // left
            blk(p, [66.0, 130.0, 405.0, 250.0]),  // left
            blk(p, [457.0, 70.0, 778.0, 140.0]),  // right
            blk(p, [458.0, 150.0, 777.0, 400.0]), // right
        ]
    };
    let mut blocks = Vec::new();
    blocks.extend(sheet(1));
    blocks.extend(sheet(2));
    blocks.extend(sheet(3));
    let (out, diag) = remap_two_up(blocks, -2);
    let pages: Vec<u32> = out.iter().map(|b| b.page).collect();
    assert_eq!(pages, vec![0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3]);
    assert_eq!(diag.front_matter_blocks, 6);
    assert_eq!((diag.min_page, diag.max_page), (1, 3));
}

#[test]
fn sheet_book_page_map_matches_remap_verso() {
    let blocks = vec![
        blk(1, [65.0, 60.0, 410.0, 120.0]),
        blk(2, [65.0, 60.0, 410.0, 120.0]),
        blk(3, [65.0, 60.0, 410.0, 120.0]),
    ];
    // Negative seed: sheet 1 → verso -2 → sentinel 0; sheet 2 → 0 → sentinel 0; sheet 3 → 2.
    let m = sheet_book_page_map(&blocks, -2);
    assert_eq!(m.get(&1), Some(&0));
    assert_eq!(m.get(&2), Some(&0));
    assert_eq!(m.get(&3), Some(&2));
    // Positive seed (offprint): verso pages 16, 18, 20.
    let m2 = sheet_book_page_map(&blocks, 16);
    assert_eq!(m2.get(&1), Some(&16));
    assert_eq!(m2.get(&2), Some(&18));
    assert_eq!(m2.get(&3), Some(&20));
}

// Real-data proof against the O'Gorman Marker fixture (13 landscape 2-up sheets). Run with:
//   cargo test -p archon-docs -- --ignored ogorman_fixture
#[test]
#[ignore = "needs the O'Gorman marker fixture at .tmp/ogorman-marker.json"]
fn ogorman_fixture_remaps_to_book_pages_16_41() {
    let path = std::env::var("ARCHON_OGORMAN_MARKER_JSON")
        .unwrap_or_else(|_| ".tmp/ogorman-marker.json".to_string());
    let json = std::fs::read_to_string(&path).expect("read O'Gorman marker fixture");
    let blocks = archon_ingest_ext::marker::parse_marker_str(&json).expect("parse marker json");
    assert!(!blocks.is_empty(), "fixture yields blocks");

    let mut physical: Vec<u32> = blocks.iter().map(|b| b.page).collect();
    physical.sort_unstable();
    physical.dedup();
    assert_eq!(*physical.first().unwrap(), 1, "physical sheets start at 1");
    assert_eq!(*physical.last().unwrap(), 13, "13 physical sheets");

    let (out, diag) = remap_two_up(blocks, 16);
    assert_eq!(diag.sheets, 13);
    assert_eq!(diag.two_up_sheets, 13, "all 13 sheets detected as 2-up");
    assert_eq!(
        (diag.min_page, diag.max_page),
        (16, 41),
        "13 sheets → book pages 16..41"
    );
    assert!(
        out.iter().all(|b| (16..=41).contains(&b.page)),
        "every block maps into 16..=41"
    );
    // verso=even(left), recto=odd(right): a left-column block on sheet 1 → 16, right → 17.
    assert!(
        out.iter()
            .any(|b| b.page == 16 && (b.bbox[0] + b.bbox[2]) / 2.0 < 430.0),
        "a left-column sheet-1 block maps to book p.16"
    );
    assert!(
        out.iter()
            .any(|b| b.page == 17 && (b.bbox[0] + b.bbox[2]) / 2.0 > 430.0),
        "a right-column sheet-1 block maps to book p.17"
    );
}

// End-to-end: ingest the O'Gorman fixture (remap → chunk → persist), then verify a verso quote
// cites book p.16 and a recto quote cites p.17 — even though they share a chunk that spans 16→17.
// Run with: cargo test -p archon-docs -- --ignored ogorman_end_to_end --nocapture
#[test]
#[ignore = "needs the O'Gorman marker fixture at .tmp/ogorman-marker.json"]
fn ogorman_end_to_end_subspan_page_cites() {
    use crate::block_chunking::{COORD_MARKER, persist_block_chunks};
    use crate::quote_verify::find_fragment_bboxes;

    let path = std::env::var("ARCHON_OGORMAN_MARKER_JSON")
        .unwrap_or_else(|_| ".tmp/ogorman-marker.json".to_string());
    let json = std::fs::read_to_string(&path).expect("read fixture");
    let blocks = archon_ingest_ext::marker::parse_marker_str(&json).expect("parse marker json");
    let (out, _diag) = remap_two_up(blocks, 16);

    // A tempdir, not a literal temp root: upstream's no_hardcoded_tmp_path_gate refuses the
    // latter because it resolves against the drive root on Windows.
    let scratch = tempfile::tempdir().expect("scratch dir for the e2e store");
    let dbpath = scratch
        .path()
        .join(format!("test-2up-e2e-{}.db", uuid::Uuid::new_v4()))
        .to_string_lossy()
        .into_owned();
    let db = cozo::DbInstance::new("sqlite", &dbpath, "").unwrap();
    crate::schema::ensure_doc_schema(&db).unwrap();
    let (chunks, _spatials) = persist_block_chunks(
        &db,
        "ogorman",
        "ocr-ogorman",
        "ocr_text",
        &out,
        COORD_MARKER,
        false,
    )
    .unwrap();

    // A real 2-up chunk spans book pages 16→17 (verso+recto merged), so coarse page ranges would
    // report "16-17" for BOTH quotes — the sub-span narrowing is what makes each cite exact.
    assert!(
        chunks
            .iter()
            .any(|c| c.page_start == 16 && c.page_end == 17),
        "a chunk spans book pages 16→17 (so sub-span narrowing is what's under test)"
    );

    let p16 = out
        .iter()
        .find(|b| b.page == 16 && b.text.len() > 200)
        .expect("a substantial p16 block");
    let p17 = out
        .iter()
        .find(|b| b.page == 17 && b.text.len() > 200)
        .expect("a substantial p17 block");
    let needle16: String = p16.text.chars().skip(20).take(50).collect();
    let needle17: String = p17.text.chars().skip(20).take(50).collect();

    let loc16 = find_fragment_bboxes(&db, "ogorman", &needle16)
        .unwrap()
        .expect("verso quote located");
    assert_eq!(
        (loc16.page_start, loc16.page_end),
        (16, 16),
        "verso quote cites book p.16 (not 16-17): {needle16:?}"
    );
    assert!((loc16.similarity - 1.0).abs() < 1e-9, "exact-1.00 match");
    let bb16 = loc16
        .fragments
        .iter()
        .find_map(|f| f.bbox)
        .expect("p16 sentence bbox");
    assert!(bb16[2] <= 435.0, "verso box in the LEFT column: {bb16:?}");

    let loc17 = find_fragment_bboxes(&db, "ogorman", &needle17)
        .unwrap()
        .expect("recto quote located");
    assert_eq!(
        (loc17.page_start, loc17.page_end),
        (17, 17),
        "recto quote cites book p.17 (not 16-17): {needle17:?}"
    );
    let bb17 = loc17
        .fragments
        .iter()
        .find_map(|f| f.bbox)
        .expect("p17 sentence bbox");
    assert!(bb17[0] >= 435.0, "recto box in the RIGHT column: {bb17:?}");

    let _ = std::fs::remove_file(&dbpath);
}
