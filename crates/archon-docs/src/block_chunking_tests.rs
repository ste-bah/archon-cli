use super::*;

fn test_db() -> DbInstance {
    // In-memory, matching every other test in this crate. A raw sqlite
    // DbInstance has no entry in the Cozo guard registry, so the first
    // guarded DDL fails with "database has no bound Cozo guard config" —
    // production opens sqlite through `acquire_docs_db`, which registers
    // it. It also leaked a db file into /tmp per test run.
    DbInstance::new("mem", "", Default::default()).unwrap()
}

#[test]
fn blocks_from_text_assigns_pages() {
    // page 1 owns [0, 20), page 2 owns [20, end).
    let text = "First para.\n\nSecond para on page two.";
    let offsets = vec![
        PageOffset {
            page: 1,
            char_start: 0,
            char_end: 13,
        },
        PageOffset {
            page: 2,
            char_start: 13,
            char_end: text.len(),
        },
    ];
    let blocks = blocks_from_text(text, &offsets);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].text, "First para.");
    assert_eq!(blocks[0].page, 1);
    assert_eq!(blocks[1].page, 2);
    assert_eq!(
        blocks[0].bbox,
        [0.0, 0.0, 0.0, 0.0],
        "flat-text path has sentinel bbox"
    );
}

#[test]
fn spatial_is_none_for_flat_text_path() {
    let out = ChunkOut {
        text: "x".into(),
        page_start: 1,
        page_end: 1,
        bboxes: vec![PageBoxes {
            page_num: 1,
            super_box: [1.0, 2.0, 3.0, 4.0],
            blocks: vec![[1.0, 2.0, 3.0, 4.0]],
        }],
        blocks: vec![],
    };
    assert!(chunkout_spatial("chunk-d-0", &out, COORD_NONE).is_none());
    let s = chunkout_spatial("chunk-d-0", &out, COORD_MARKER).expect("marker → spatial");
    assert_eq!(s.page_num, 1);
    assert_eq!(s.coord_space, "marker");
    assert_eq!(s.super_box, "[1.0,2.0,3.0,4.0]");
    assert!(s.blocks.contains("\"page_num\":1"));
    assert_eq!(s.spatial_hash.len(), 64, "sha256 hex");
}

#[test]
fn persist_token_aware_marker_path_writes_chunks_and_spatial() {
    let db = test_db();
    crate::schema::ensure_doc_schema(&db).unwrap();
    // Two big single-page blocks → two chunks (each exceeds max alone), with real bboxes.
    let big = "word ".repeat(1200); // ~6000 chars → ~1500 tok > max
    let blocks = vec![
        Block {
            block_type: BlockType::Text,
            text: big.clone(),
            bbox: [10.0, 20.0, 100.0, 40.0],
            page: 1,
        },
        Block {
            block_type: BlockType::Text,
            text: big,
            bbox: [10.0, 50.0, 100.0, 80.0],
            page: 2,
        },
    ];
    let (chunks, spatials) = persist_block_chunks(
        &db,
        "docA",
        "ocr-docA",
        "ocr_text",
        &blocks,
        COORD_MARKER,
        false,
    )
    .unwrap();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].chunk_id, "chunk-docA-0");
    assert_eq!(chunks[1].chunk_id, "chunk-docA-1");
    assert_eq!(
        spatials.len(),
        2,
        "marker path writes a spatial row per chunk"
    );

    // Roundtrip the spatial row from the DB.
    let got = store::get_chunk_spatial(&db, "chunk-docA-0")
        .unwrap()
        .unwrap();
    assert_eq!(got.coord_space, "marker");
    assert_eq!(got.page_num, 1);
    let listed = store::list_chunks_for_doc(&db, "docA").unwrap();
    assert_eq!(listed.len(), 2);
}

#[test]
fn block_text_hash_is_sha256_of_the_byte_slice() {
    let content = "alpha beta gamma";
    let h = block_text_hash(content, 6, 10, "chunk-x", 0).unwrap();
    assert_eq!(h, crate::hash::sha256_str("beta"));
    assert_eq!(h.len(), 64);
}

#[test]
fn block_text_hash_of_an_empty_span_is_the_empty_string_hash_never_empty() {
    let h = block_text_hash("anything", 3, 3, "chunk-x", 1).unwrap();
    assert_eq!(h, crate::hash::sha256_str(""));
    assert!(!h.is_empty());
}

#[test]
fn block_text_hash_refuses_a_span_off_a_char_boundary_or_out_of_range() {
    // "é" is two bytes: a span ending inside it is not a valid str slice.
    let err = block_text_hash("caf\u{e9} au lait", 0, 4, "chunk-x", 2).unwrap_err();
    assert!(err.to_string().contains("off a char boundary"), "{err}");
    let err = block_text_hash("short", 2, 99, "chunk-x", 3).unwrap_err();
    assert!(
        err.to_string().contains("outside the chunk content"),
        "{err}"
    );
}

#[test]
fn pdf_native_coord_is_not_treated_as_none() {
    // COORD_PDF_NATIVE must behave exactly like COORD_MARKER: spatial row written,
    // per-block doc_chunk_blocks rows written (the sentence layer's bbox source).
    let db = test_db();
    crate::schema::ensure_doc_schema(&db).unwrap();
    let blocks = vec![Block {
        block_type: BlockType::Text,
        text: "Native-coordinate paragraph with a real bbox.".into(),
        bbox: [70.65, 113.47, 496.58, 215.62],
        page: 1,
    }];
    let (chunks, spatials) = persist_block_chunks(
        &db,
        "docN",
        "ocr-docN",
        "ocr_text",
        &blocks,
        COORD_PDF_NATIVE,
        false,
    )
    .unwrap();
    assert_eq!(chunks.len(), 1);
    assert_eq!(spatials.len(), 1, "pdf-native writes a spatial row");
    assert_eq!(spatials[0].coord_space, "pdf-native");
    let got = store::get_chunk_spatial(&db, "chunk-docN-0")
        .unwrap()
        .expect("spatial row persisted");
    assert_eq!(got.coord_space, "pdf-native");
    let block_rows = store::list_chunk_blocks_for_doc(&db, "docN").unwrap();
    let rows = block_rows
        .get("chunk-docN-0")
        .expect("pdf-native writes doc_chunk_blocks (sentence bbox source)");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].x0, 70.65);
}

#[test]
fn persist_flat_text_path_writes_no_spatial() {
    let db = test_db();
    crate::schema::ensure_doc_schema(&db).unwrap();
    let text = "Short one.\n\nShort two.";
    let offsets = vec![PageOffset {
        page: 1,
        char_start: 0,
        char_end: text.len(),
    }];
    let blocks = blocks_from_text(text, &offsets);
    let (chunks, spatials) = persist_block_chunks(
        &db, "docB", "ocr-docB", "ocr_text", &blocks, COORD_NONE, false,
    )
    .unwrap();
    assert_eq!(chunks.len(), 1, "small text → one merged chunk");
    assert!(spatials.is_empty(), "flat-text path writes no spatial rows");
    assert!(
        store::get_chunk_spatial(&db, "chunk-docB-0")
            .unwrap()
            .is_none()
    );
}

#[test]
fn locators_are_captured_and_stripped_from_chunks() {
    let db = test_db();
    crate::schema::ensure_doc_schema(&db).unwrap();
    let blocks = vec![
        Block {
            block_type: BlockType::Text,
            text: "Body about energeia.".into(),
            bbox: [1.0, 2.0, 3.0, 4.0],
            page: 1,
        },
        Block {
            block_type: BlockType::Text,
            text: "1147a".into(),
            bbox: [5.0, 6.0, 7.0, 8.0],
            page: 1,
        },
        Block {
            block_type: BlockType::Text,
            text: "More body.".into(),
            bbox: [1.0, 2.0, 3.0, 4.0],
            page: 2,
        },
    ];
    let (chunks, _spatials) = persist_block_chunks(
        &db,
        "docL",
        "ocr-docL",
        "ocr_text",
        &blocks,
        COORD_MARKER,
        false,
    )
    .unwrap();
    // The Bekker block left the body text...
    assert!(
        !chunks.iter().any(|c| c.content.contains("1147a")),
        "Bekker stripped from body"
    );
    assert!(chunks.iter().any(|c| c.content.contains("energeia")));
    // ...but is captured as a first-class locator with its bbox.
    let locs = store::list_locators_for_doc(&db, "docL").unwrap();
    assert_eq!(locs.len(), 1);
    assert_eq!(locs[0].kind, LocatorKind::Bekker);
    assert_eq!(locs[0].value, "1147a");
    assert_eq!(locs[0].bbox, "[5.0,6.0,7.0,8.0]");
}

#[test]
fn every_kind_the_native_sidecar_writes_is_stored_as_written() {
    // `doc_chunk_blocks.block_type` is what the paragraph builder reads its roles from. Every kind the
    // native sidecar emits is parsed by the marker walk and stored under its own name: `TableText` (the text of a
    // table the extraction did not take, role `table-text`) beside `FigureText` (a figure's text and code lines).
    for kind in [
        "Text",
        "ListItem",
        "Caption",
        "Footnote",
        "FrontMatter",
        "ReferenceCont",
        "Abstract",
        "FigureText",
        "TableText",
        "Heading2",
        "RunIn2:13",
    ] {
        let json = serde_json::json!({"block_type": "Document", "children": [{"block_type": "Page",
            "id": "/page/0/Page/0", "children": [{"block_type": kind,
            "html": "<p>Participants walked three times a week.</p>", "bbox": [10, 20, 300, 40]}]}]});
        let blocks = archon_ingest_ext::marker::parse_marker_json(&json);
        assert_eq!(blocks.len(), 1, "{kind}: the block is kept");
        assert_eq!(block_type_str(blocks[0].block_type), kind);
    }
}
