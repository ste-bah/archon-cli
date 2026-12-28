//! Tests of the Marker JSON walk: page tracking, HTML stripping and character references,
//! the block types admitted, figure regions, tables and the chunk-parity golden gates.

use super::*;
use crate::chunk::{BlockType, chunk_blocks_default};

/// A two-page Marker tree exercising: page increment (0→1, 1→2), HTML strip,
/// nested-tag text, document order, and skipping a non-text (Figure) block.
fn fixture() -> Value {
    serde_json::json!({
        "block_type": "Document",
        "children": [
            {
                "block_type": "Page",
                "id": "/page/0/Page/0",
                "children": [
                    {"block_type": "SectionHeader", "html": "<h1>Intro</h1>", "bbox": [10, 20, 100, 40]},
                    {"block_type": "Text", "html": "<p>Hello <i>world</i>.</p>", "bbox": [10, 50, 200, 80]}
                ]
            },
            {
                "block_type": "Page",
                "id": "/page/1/Page/1",
                "children": [
                    {"block_type": "Text", "html": "<p>Second page.</p>", "bbox": [10, 20, 200, 50]},
                    {"block_type": "Figure", "html": "<img/>", "bbox": [10, 60, 200, 200]},
                    {"block_type": "Caption", "html": "Fig 1.", "bbox": [10, 210, 200, 230]}
                ]
            }
        ]
    })
}

#[test]
fn strip_html_removes_tags_and_trims() {
    assert_eq!(strip_html("<p>Hello <i>world</i>.</p>"), "Hello world.");
    assert_eq!(strip_html("  plain  "), "plain");
    // `<[^>]+>` needs ≥1 char between brackets → a literal `<>` is preserved.
    assert_eq!(strip_html("a<>b"), "a<>b");
}

#[test]
fn strip_html_decodes_character_references_once() {
    // What the sidecar emits for `Higgins, J. P., & Rothstein, H. R. (2017)` and
    // `"Fine-tuned"` / `participant's`:
    assert_eq!(
        strip_html("<p>Higgins, J. P., &amp; Rothstein, H. R. (2017).</p>"),
        "Higgins, J. P., & Rothstein, H. R. (2017)."
    );
    assert_eq!(
        strip_html("<p>under &quot;Fine-tuned&quot; for the participant&#x27;s gaze</p>"),
        "under \"Fine-tuned\" for the participant's gaze"
    );
    assert_eq!(
        strip_html("<p>p &lt; .05 and n &gt; 40</p>"),
        "p < .05 and n > 40"
    );
    assert_eq!(
        decode_entities("&#8217;s &#x2013; x"),
        "\u{2019}s \u{2013} x"
    );
    // A literal `&amp;` printed on the page (an HTML snippet quoted in a paper) is
    // escaped by the sidecar to `&amp;amp;` and must come back as printed.
    assert_eq!(
        strip_html("<p>write &amp;amp; for an ampersand</p>"),
        "write &amp; for an ampersand"
    );
    // Unknown names and bare ampersands are left alone; a stray `<` inside text that
    // the escaper missed still strips like a tag, as before.
    assert_eq!(
        decode_entities("Tom &Jerry; &foo; R&D"),
        "Tom &Jerry; &foo; R&D"
    );
    // Table cells go through the same path.
    let g = crate::table::parse_table_html(
        "<table><tr><td>Smith &amp; Jones</td><td>&lt;0.001</td></tr></table>",
    );
    assert_eq!(
        g,
        vec![vec!["Smith & Jones".to_string(), "<0.001".to_string()]]
    );
}

#[test]
fn walks_blocks_in_document_order_with_pages() {
    let blocks = parse_marker_json(&fixture());
    // SectionHeader p1, Text p1, Text p2, Caption p2 — the Figure is skipped.
    assert_eq!(blocks.len(), 4, "Figure (non-text) skipped");

    assert_eq!(blocks[0].block_type, BlockType::SectionHeader);
    assert_eq!(blocks[0].text, "Intro");
    assert_eq!(blocks[0].page, 1);
    assert_eq!(blocks[0].bbox, [10.0, 20.0, 100.0, 40.0]);

    assert_eq!(blocks[1].block_type, BlockType::Text);
    assert_eq!(blocks[1].text, "Hello world.");
    assert_eq!(blocks[1].page, 1);

    assert_eq!(blocks[2].text, "Second page.");
    assert_eq!(blocks[2].page, 2, "page id /page/1/ → 1-indexed page 2");

    assert_eq!(blocks[3].block_type, BlockType::Caption);
    assert_eq!(blocks[3].text, "Fig 1.");
    assert_eq!(blocks[3].page, 2);
}

#[test]
fn footnotes_and_front_matter_are_kept() {
    // Marker's `Footnote` blocks were dropped here (26 of 29 on the head-to-head sets);
    // the native sidecar's `Footnote` and `FrontMatter` blocks arrive the same way. A running
    // footer (`PageFooter`) is still not text.
    let root = serde_json::json!({"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/2/Page/2", "children": [
        {"block_type": "Text", "html": "<p>Body text.</p>", "bbox": [10, 20, 200, 50]},
        {"block_type": "Footnote", "html": "<p>1 The data was provided by Oleg Komogortsev.</p>", "bbox": [10, 700, 200, 710]},
        {"block_type": "FrontMatter", "html": "<p>https://doi.org/10.1016/j.image.2022.116804</p>", "bbox": [10, 720, 200, 728]},
        {"block_type": "ReferenceCont", "html": "<p>Neuroscience, 9(1), 16–27.</p>", "bbox": [310, 60, 500, 70]},
        {"block_type": "Abstract", "html": "<p>Eye tracking has been widely used for decades.</p>", "bbox": [40, 300, 560, 420]},
        {"block_type": "FigureText", "html": "<p>Participant setting position</p>", "bbox": [69, 449, 118, 463]},
        {"block_type": "PageFooter", "html": "<p>Journal 12</p>", "bbox": [10, 760, 200, 770]}
    ]}]});
    let blocks = parse_marker_json(&root);
    let got: Vec<(BlockType, &str)> = blocks
        .iter()
        .map(|b| (b.block_type, b.text.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            (BlockType::Text, "Body text."),
            (
                BlockType::Footnote,
                "1 The data was provided by Oleg Komogortsev."
            ),
            (
                BlockType::FrontMatter,
                "https://doi.org/10.1016/j.image.2022.116804"
            ),
            (BlockType::ReferenceCont, "Neuroscience, 9(1), 16–27."),
            (
                BlockType::Abstract,
                "Eye tracking has been widely used for decades."
            ),
            (BlockType::FigureText, "Participant setting position"),
        ]
    );
    assert!(blocks.iter().all(|b| b.page == 3));
}

#[test]
fn table_text_is_kept_with_its_own_type_text_and_box() {
    // The native sidecar's text of a table the extraction did not take (Young 2015 p48's Cochrane table set
    // as text) arrives as `TableText`; an unknown type would be dropped here with its words, so the type must be
    // known. Its text and box are the block's, as for `FigureText` beside it.
    let root = serde_json::json!({"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/47/Page/47", "children": [
        {"block_type": "TableText", "html": "<p>Parallel-group RCT: 2 intervention groups and 1 control group.</p>", "bbox": [160, 245, 552, 267]},
        {"block_type": "FigureText", "html": "<p>dat_colnames_L2 &lt;- dat_L2 %&gt;%</p>", "bbox": [60, 100, 300, 110]}
    ]}]});
    let blocks = parse_marker_json(&root);
    let got: Vec<(BlockType, &str, [f32; 4], u32)> = blocks
        .iter()
        .map(|b| (b.block_type, b.text.as_str(), b.bbox, b.page))
        .collect();
    assert_eq!(
        got,
        vec![
            (
                BlockType::TableText,
                "Parallel-group RCT: 2 intervention groups and 1 control group.",
                [160.0, 245.0, 552.0, 267.0],
                48
            ),
            (
                BlockType::FigureText,
                "dat_colnames_L2 <- dat_L2 %>%",
                [60.0, 100.0, 300.0, 110.0],
                48
            ),
        ]
    );
    assert!(!BlockType::TableText.opens_section());
}

#[test]
fn figures_walk_collects_figure_regions_with_page_and_bbox() {
    // The fixture has one Figure on page 2 (bbox [10,60,200,200]); the text walk skips it, the
    // figure walk collects it. Text/Caption/Header blocks are NOT figures.
    let figures = parse_marker_figures(&fixture());
    assert_eq!(figures.len(), 1);
    assert_eq!(figures[0].page, 2);
    assert_eq!(figures[0].bbox, [10.0, 60.0, 200.0, 200.0]);
    // The text walk is unchanged (parity): it still yields 4 text blocks and drops the figure.
    assert_eq!(parse_marker_json(&fixture()).len(), 4);
}

#[test]
fn figures_walk_handles_picture_and_image_types_and_skips_bboxless() {
    let tree = serde_json::json!({
        "block_type": "Page", "id": "/page/4/Page/0",
        "children": [
            {"block_type": "Picture", "bbox": [1, 2, 3, 4]},
            {"block_type": "Image", "bbox": [5, 6, 7, 8]},
            {"block_type": "Figure"},                          // no bbox → skipped
            {"block_type": "Text", "html": "<p>x</p>", "bbox": [0, 0, 1, 1]}
        ]
    });
    let figures = parse_marker_figures(&tree);
    assert_eq!(
        figures.len(),
        2,
        "Picture + Image kept, bbox-less Figure and Text skipped"
    );
    assert!(figures.iter().all(|f| f.page == 5));
}

#[test]
fn skips_blocks_missing_text_or_bbox() {
    let tree = serde_json::json!({
        "block_type": "Page",
        "id": "/page/0/Page/0",
        "children": [
            {"block_type": "Text", "html": "<p></p>", "bbox": [0, 0, 1, 1]},   // empty text
            {"block_type": "Text", "html": "<p>kept</p>"},                       // no bbox
            {"block_type": "Text", "html": "<p>good</p>", "bbox": [1, 2, 3, 4]} // emitted
        ]
    });
    let blocks = parse_marker_json(&tree);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].text, "good");
}

#[test]
fn parse_str_then_chunk_preserves_page_span() {
    // S-0 → S-1 handshake: parsed blocks feed the chunker and keep page lineage.
    let json = fixture().to_string();
    let blocks = parse_marker_str(&json).expect("valid json");
    let chunks = chunk_blocks_default(&blocks);
    assert_eq!(chunks.len(), 1, "small doc → one chunk");
    assert_eq!(chunks[0].page_start, 1);
    assert_eq!(chunks[0].page_end, 2);
    assert_eq!(chunks[0].bboxes.len(), 2, "one PageBoxes per page");
}

#[test]
fn table_block_becomes_table_chunk() {
    let tree = serde_json::json!({
        "block_type": "Page",
        "id": "/page/2/Page/0",
        "children": [{
            "block_type": "Table",
            "html": "<table><tr><th>Year</th><th>N</th></tr><tr><td>2019</td><td>12</td></tr>\
                     <tr><td>2020</td><td>8</td></tr><tr><td>2021</td><td>15</td></tr></table>",
            "bbox": [0.0, 0.0, 100.0, 50.0]
        }]
    });
    let blocks = parse_marker_json(&tree);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].block_type, BlockType::Table);
    assert_eq!(blocks[0].page, 3, "page id /page/2/ → 1-indexed page 3");
    assert!(
        blocks[0]
            .text
            .starts_with("[TABLE] Page 3, 4 rows × 2 columns"),
        "got: {}",
        blocks[0].text
    );
    assert!(
        blocks[0].text.contains("| Year | N |"),
        "markdown header present"
    );
}

#[test]
fn chunk_parity_matches_python_reference() {
    // Golden gate (S-1): these exact chunks were produced by the Python reference
    // `chunk_marker_json` on this fixture (verified via scripts/chunk_parity_check.py).
    // The Rust port must reproduce them — same text, same page_start/page_end, same
    // bbox pages. Clean case: no cross-page max-flush, so the documented page_end
    // correction does not diverge here.
    let big1 = "a".repeat(3600); // ~900 tokens > TARGET_MIN → heading boundary splits
    let tree = serde_json::json!({
        "block_type": "Document",
        "children": [
            {"block_type": "Page", "id": "/page/0/Page/0", "children": [
                {"block_type": "Text", "html": format!("<p>{big1}</p>"), "bbox": [10, 20, 500, 400]},
                {"block_type": "SectionHeader", "html": "<h2>Section Two</h2>", "bbox": [10, 410, 500, 440]}
            ]},
            {"block_type": "Page", "id": "/page/1/Page/1", "children": [
                {"block_type": "Text", "html": "<p>short tail body</p>", "bbox": [10, 20, 500, 60]}
            ]}
        ]
    });
    let chunks = chunk_blocks_default(&parse_marker_json(&tree));
    assert_eq!(chunks.len(), 2, "reference produced 2 chunks");
    assert_eq!(chunks[0].page_start, 1);
    assert_eq!(chunks[0].page_end, 1);
    assert_eq!(chunks[0].text.len(), 3600);
    assert_eq!(
        chunks[0]
            .bboxes
            .iter()
            .map(|b| b.page_num)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(chunks[1].page_start, 1);
    assert_eq!(chunks[1].page_end, 2);
    assert_eq!(chunks[1].text, "Section Two\n\nshort tail body");
    assert_eq!(
        chunks[1]
            .bboxes
            .iter()
            .map(|b| b.page_num)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[test]
fn parses_sidecar_selftest_fixture() {
    // Golden gate for the Marker sidecar contract: the script's `--selftest` output
    // (checked-in fixture) must parse to the expected blocks. Regenerate the fixture with
    // `python3 scripts/archon_marker_sidecar.py --selftest --output <this file>`.
    let json = include_str!("../tests/fixtures/marker_selftest.json");
    let blocks = parse_marker_str(json).expect("fixture parses");
    // SectionHeader, Text, Table→[TABLE] (p1), Text, Text("1147a") (p2).
    assert_eq!(blocks.len(), 5);
    assert_eq!(blocks[0].block_type, BlockType::SectionHeader);
    assert_eq!(blocks[0].text, "On the Soul");
    assert_eq!(blocks[0].page, 1);
    assert_eq!(blocks[1].text, "The energeia of a living body.");
    assert_eq!(blocks[2].block_type, BlockType::Table);
    assert!(
        blocks[2].text.starts_with("[TABLE] Page 1"),
        "got: {}",
        blocks[2].text
    );
    assert_eq!(blocks[4].text, "1147a");
    assert_eq!(blocks[4].page, 2);
}

#[test]
fn prose_false_positive_table_falls_back_to_text() {
    // A 2-row "table" fails is_real_table (rows < 3) → kept as prose text, not dropped.
    let tree = serde_json::json!({
        "block_type": "Page",
        "id": "/page/0/Page/0",
        "children": [{
            "block_type": "Table",
            "html": "<table><tr><td>just</td><td>prose</td></tr></table>",
            "bbox": [0.0, 0.0, 10.0, 10.0]
        }]
    });
    let blocks = parse_marker_json(&tree);
    assert_eq!(blocks.len(), 1);
    assert_eq!(
        blocks[0].block_type,
        BlockType::Text,
        "rejected table → text"
    );
    assert!(!blocks[0].text.starts_with("[TABLE]"));
}

#[test]
fn gated_native_table_skips_the_prose_rules_and_rejects_keep_cell_boundaries() {
    // Roy 2023 Table 2 — long cells (characteristics of studies), already guarded by the sidecar
    let long =
        "For six weeks, the experimental group practised a body scan, relaxation and breathing";
    let html = format!(
        "<table><tr><td>Author(s) and year</td><td>Intervention</td></tr><tr><td>Lusnig (2023)</td><td>{long}</td></tr><tr><td>Jha (2014)</td><td>{long}</td></tr></table>"
    );
    let doc = |gated: bool| {
        format!(
            r#"{{"block_type":"Document","children":[{{"block_type":"Page","id":"/page/0/Page/0","bbox":[0,0,612,792],"children":[{{"block_type":"Table","id":"/page/0/Table/0","html":"{}","bbox":[50,50,550,300],"gated":{gated},"children":[]}}]}}]}}"#,
            html.replace('"', "\\\"")
        )
    };
    let gated = parse_marker_str(&doc(true)).unwrap();
    assert_eq!(
        gated[0].block_type,
        BlockType::Table,
        "a guarded native table is kept"
    );
    let plain = parse_marker_str(&doc(false)).unwrap();
    assert_eq!(
        plain[0].block_type,
        BlockType::Text,
        "the old gate still rejects it on the Marker path"
    );
    assert!(
        plain[0]
            .text
            .contains("Author(s) and year Intervention\nLusnig (2023) For six weeks"),
        "{}",
        plain[0].text
    );
    assert!(!plain[0].text.contains("yearIntervention"));
}

#[test]
fn sidecar_headings_and_run_in_paragraphs_are_kept_with_their_levels() {
    // The native sidecar's `Heading<n>` blocks and `RunIn<n>:<chars>` paragraphs
    let root = serde_json::json!({"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/0/Page/0", "children": [
        {"block_type": "Heading2", "html": "<h2>2.1 Participants</h2>", "bbox": [10, 20, 200, 30]},
        {"block_type": "RunIn3:13", "html": "<p>Participants. Twenty students took part.</p>", "bbox": [10, 40, 200, 60]},
        {"block_type": "Heading9", "html": "<h2>too deep</h2>", "bbox": [10, 70, 200, 80]},
        {"block_type": "RunIn2", "html": "<p>no length</p>", "bbox": [10, 90, 200, 100]},
        {"block_type": "RunIn2:0", "html": "<p>empty title</p>", "bbox": [10, 110, 200, 120]}
    ]}]});
    let got: Vec<(BlockType, String)> = parse_marker_json(&root)
        .into_iter()
        .map(|b| (b.block_type, b.text))
        .collect();
    assert_eq!(
        got,
        vec![
            (BlockType::Heading(2), "2.1 Participants".to_string()),
            (
                BlockType::RunIn(3, 13),
                "Participants. Twenty students took part.".to_string()
            ),
        ]
    );
}
