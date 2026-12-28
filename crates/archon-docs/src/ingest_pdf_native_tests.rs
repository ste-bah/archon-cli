//! End-to-end tests for the born-digital native-coordinate ingest path
//! (`pdf_native_source` + the ingest_pdf routing). NO mocks: these run the real
//! pdftotext/pdfimages toolchain, the real scan detector, and the real Python
//! sidecar against a synthesized-but-valid PDF.

use super::test_support::*;
use super::tests::{PdfNeeds, host_has_pdf_tools};
use super::*;

/// Build a small but fully VALID born-digital PDF (correct xref offsets) so the real
/// toolchain — pdftotext, pdfimages, the scan detector, and the native sidecar — all run
/// against it with no mocks. Uncompressed Helvetica text, one content stream per page.
fn minimal_born_digital_pdf(pages: &[&[&str]]) -> Vec<u8> {
    fn content(lines: &[&str]) -> String {
        let mut s = String::new();
        let mut y = 700;
        for l in lines {
            s.push_str(&format!("BT /F1 12 Tf 72 {y} Td ({l}) Tj ET\n"));
            y -= 18;
        }
        s
    }
    let font_obj = 3 + pages.len() * 2; // catalog, pages, then (page, content) pairs
    let kids = (0..pages.len())
        .map(|i| format!("{} 0 R", 3 + i * 2))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()),
    ];
    for (i, lines) in pages.iter().enumerate() {
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 {font_obj} 0 R >> >> /Contents {} 0 R >>",
            4 + i * 2
        ));
        let c = content(lines);
        objs.push(format!("<< /Length {} >>\nstream\n{}endstream", c.len(), c));
    }
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());

    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
    }
    let xref_pos = out.len();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
    for off in &offsets {
        xref.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.extend_from_slice(xref.as_bytes());
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

async fn born_digital_pdf_gets_native_coordinates(policy: &archon_policy::EffectivePolicy) {
    // The policy must route a real born-digital PDF through the native
    // extractor: the document lands with coord_space = "pdf-native", spatial rows
    // AND doc_chunk_blocks rows (the sentence layer's bbox source) for every chunk.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("born-digital.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[
            &[
                "Native extraction test paragraph one, discussing energeia.",
                "It continues on a second line for the same paragraph.",
            ],
            &["Second page body text about phantasma and position."],
        ]),
    )
    .unwrap();
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, policy).await.unwrap();

    assert_eq!(
        result.pdf_coord,
        Some("pdf-native"),
        "born-digital routing must select the native extractor (warnings: {:?})",
        result.warnings
    );
    let chunks = store::list_chunks_for_doc(&db, &result.document_id).unwrap();
    assert!(!chunks.is_empty());
    let document = store::get_doc_source(&db, &result.document_id).unwrap();
    let engine = crate::pdf_engine::engine_of(&db, &document.unwrap()).unwrap();
    assert_eq!(
        engine.unwrap().to_string(),
        policy.docs.pdf.pdf_native_engine.as_str(),
        "the stored document names the engine that read it"
    );
    let joined = chunks
        .iter()
        .map(|c| c.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("energeia"), "page 1 text present");
    assert!(joined.contains("phantasma"), "page 2 text present");

    for chunk in &chunks {
        let sp = store::get_chunk_spatial(&db, &chunk.chunk_id)
            .unwrap()
            .expect("every chunk carries a spatial row on the native path");
        assert_eq!(sp.coord_space, "pdf-native");
        assert_ne!(sp.super_box, "[0.0,0.0,0.0,0.0]", "real, non-sentinel bbox");
    }
    let block_rows = store::list_chunk_blocks_for_doc(&db, &result.document_id).unwrap();
    assert!(
        block_rows.values().any(|rows| !rows.is_empty()),
        "doc_chunk_blocks written (sentence-tight bbox source)"
    );
    // every block row carries the sha256 of the exact bytes its span selects in
    // the chunk content, so a paragraph's content-addressing can be recomputed from the
    // store alone. An empty hash is the defect this test exists to catch.
    let mut checked = 0;
    for chunk in &chunks {
        for row in block_rows
            .get(&chunk.chunk_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let text = chunk
                .content
                .get(row.char_start..row.char_end)
                .expect("block span is a valid byte range on a char boundary");
            assert_eq!(
                row.text_hash,
                crate::hash::sha256_str(text),
                "text_hash must be the sha256 of the block's byte slice"
            );
            checked += 1;
        }
    }
    assert!(
        checked > 0,
        "the hash assertion must have checked at least one block row"
    );
}

async fn reprocess_clears_stale_block_and_page_break_rows(policy: &archon_policy::EffectivePolicy) {
    // block and page-break rows are keyed on (chunk_id, idx/offset). A reprocess
    // whose new chunking yields fewer rows must not leave the previous run's higher keys
    // behind. Plant a stale row of each kind after ingest and reprocess in place.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("stale-rows.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[
            &["Stale row test paragraph one about ordinary matters."],
            &["Second page paragraph of the stale row test."],
        ]),
    )
    .unwrap();
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, policy).await.unwrap();
    let before = store::list_chunk_blocks_for_doc(&db, &result.document_id).unwrap();
    let chunk_id = before
        .iter()
        .find(|(_, rows)| !rows.is_empty())
        .map(|(id, _)| id.clone())
        .expect("a chunk with block rows");
    store::insert_chunk_blocks(
        &db,
        &[crate::models::ChunkBlock {
            chunk_id: chunk_id.clone(),
            block_idx: 999,
            char_start: 0,
            char_end: 1,
            page: 42,
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
            block_type: "Text".into(),
            text_hash: String::new(),
        }],
    )
    .unwrap();
    store::insert_page_breaks(
        &db,
        &[crate::models::PageBreak {
            chunk_id: chunk_id.clone(),
            offset_in_chunk: 999_999,
            page: 42,
        }],
    )
    .unwrap();
    let planted = store::list_chunk_blocks_for_doc(&db, &result.document_id).unwrap();
    assert!(
        planted[&chunk_id].iter().any(|b| b.block_idx == 999),
        "the stale block row must be present before reprocess (else this test checks nothing)"
    );

    let rp = crate::reprocess::reprocess_document_with_policy(&db, &result.document_id, policy)
        .await
        .unwrap();
    assert_eq!(rp.ingest.pdf_coord, Some("pdf-native"));

    let after = store::list_chunk_blocks_for_doc(&db, &result.document_id).unwrap();
    let stale_blocks: Vec<_> = after
        .values()
        .flatten()
        .filter(|b| b.block_idx == 999 || b.page == 42)
        .collect();
    assert!(
        stale_blocks.is_empty(),
        "stale block rows survived reprocess: {stale_blocks:?}"
    );
    let breaks = store::list_page_breaks_for_doc(&db, &result.document_id).unwrap();
    let stale_breaks: Vec<_> = breaks
        .values()
        .flatten()
        .filter(|p| p.offset_in_chunk == 999_999 || p.page == 42)
        .collect();
    assert!(
        stale_breaks.is_empty(),
        "stale page-break rows survived reprocess: {stale_breaks:?}"
    );
    // And every surviving block row still carries a recomputable hash.
    let chunks = store::list_chunks_for_doc(&db, &result.document_id).unwrap();
    for chunk in &chunks {
        for row in after.get(&chunk.chunk_id).map(Vec::as_slice).unwrap_or(&[]) {
            let text = chunk.content.get(row.char_start..row.char_end).unwrap();
            assert_eq!(row.text_hash, crate::hash::sha256_str(text));
        }
    }
}

async fn reprocess_removes_orphan_vectors(policy: &archon_policy::EffectivePolicy) {
    // the RocksDB raw vector store is keyed by chunk id. A reprocess must drop the
    // document's chunk vectors, or the previous chunking's vectors survive every reprocess.
    // no embedding provider. A mock left registered by an earlier test in the same
    // process (retrieval_tests: 'parallel-mock', 'selective-mock') makes ingest and reprocess
    // embed the new chunk inline, and that vector is not the one this test planted.
    reset_multimodal_test_providers();
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("orphan-vectors.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&["Orphan vector test paragraph about ordinary things."]]),
    )
    .unwrap();
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, policy).await.unwrap();
    let chunks = store::list_chunks_for_doc(&db, &result.document_id).unwrap();
    let chunk_id = chunks[0].chunk_id.clone();
    let vs = crate::vector_store::DocVectorStore::acquire_for_db(&db).unwrap();
    let provider = "fastembed-onnx";
    let embedding = [0.25_f32; 8];
    vs.put_vectors(&[crate::vector_store::VectorWrite {
        chunk_id: &chunk_id,
        content_hash: "",
        provider,
        embedding: &embedding,
    }])
    .unwrap();
    assert!(
        vs.has_vector(provider, &chunk_id).unwrap(),
        "the planted vector must exist before reprocess (else this test checks nothing)"
    );

    crate::reprocess::reprocess_document_with_policy(&db, &result.document_id, policy)
        .await
        .unwrap();
    assert!(
        !vs.has_vector(provider, &chunk_id).unwrap(),
        "reprocess must remove the document's chunk vectors from the raw vector store"
    );
    // The removal is scoped: an unrelated chunk id's vector survives.
    vs.put_vectors(&[crate::vector_store::VectorWrite {
        chunk_id: "chunk-doc-other-0",
        content_hash: "",
        provider,
        embedding: &embedding,
    }])
    .unwrap();
    let removed = vs
        .remove_chunk_vectors(std::slice::from_ref(&chunk_id))
        .unwrap();
    assert_eq!(
        removed, 0,
        "nothing left to remove for the reprocessed chunk id"
    );
    assert!(vs.has_vector(provider, "chunk-doc-other-0").unwrap());
    assert_eq!(
        vs.remove_chunk_vectors(&["chunk-doc-other-0".to_string()])
            .unwrap(),
        1
    );
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_native_extractor_disabled_falls_back_to_flat_text() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    // Kill switch: use_pdf_native_extractor = false must reproduce the pre-native
    // behavior exactly — flat text, COORD_NONE, no spatial rows.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("born-digital-off.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&["Flat fallback body text when native is off."]]),
    )
    .unwrap();
    let db = test_db();
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.use_pdf_native_extractor = false;
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();

    assert_eq!(
        result.pdf_coord,
        Some("none"),
        "kill switch restores COORD_NONE"
    );
    let chunks = store::list_chunks_for_doc(&db, &result.document_id).unwrap();
    assert!(!chunks.is_empty());
    assert!(chunks.iter().any(|c| c.content.contains("Flat fallback")));
    for chunk in &chunks {
        assert!(
            store::get_chunk_spatial(&db, &chunk.chunk_id)
                .unwrap()
                .is_none(),
            "flat path writes no spatial rows"
        );
    }
}

async fn native_text_matches_flat_pdftotext(policy: &archon_policy::EffectivePolicy) {
    // Regression gate: the native path must not change WHAT text is
    // ingested — only add coordinates. Ingest the same PDF with native on and off and
    // compare the token SEQUENCE (order-sensitive: a multiset comparison could not
    // catch reading-order regressions). This fixture has no running heads, so the
    // sequences must match exactly; corpus-scale parity (99.5%+ net of intentional
    // header/watermark stripping) is measured against real PDFs at reprocess time.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("parity.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[
            &[
                "Alpha paragraph one has several plain words to compare.",
                "Beta continues the first page with more prose content.",
            ],
            &["Gamma opens the second page before the document ends."],
        ]),
    )
    .unwrap();

    let toks = |joined: &str| {
        joined
            .split_whitespace()
            .map(|t| {
                t.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
                    .to_lowercase()
            })
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
    };

    let db_native = test_db();
    let native = ingest_file_with_policy(&db_native, &pdf, policy)
        .await
        .unwrap();
    assert_eq!(native.pdf_coord, Some("pdf-native"));
    let native_text = store::list_chunks_for_doc(&db_native, &native.document_id)
        .unwrap()
        .iter()
        .map(|c| c.content.clone())
        .collect::<Vec<_>>()
        .join("\n");

    let db_flat = test_db();
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.use_pdf_native_extractor = false;
    let flat = ingest_file_with_policy(&db_flat, &pdf, &policy)
        .await
        .unwrap();
    assert_eq!(flat.pdf_coord, Some("none"));
    let flat_text = store::list_chunks_for_doc(&db_flat, &flat.document_id)
        .unwrap()
        .iter()
        .map(|c| c.content.clone())
        .collect::<Vec<_>>()
        .join("\n");

    assert_eq!(
        toks(&native_text),
        toks(&flat_text),
        "native path changed the ingested token sequence"
    );
}

/// A sidecar stand-in that prints one page with a prose block and a Table block, whatever
/// PDF it is given.
const TABLE_SIDECAR: &str = r#"import json, sys
tree = {"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/0/Page/0",
  "bbox": [0, 0, 612, 792], "children": [
    {"block_type": "Text", "id": "/page/0/Text/0", "bbox": [72, 72, 540, 110],
     "html": "<p>Prose sentence one is here. Prose sentence two follows.</p>", "children": []},
    {"block_type": "Table", "id": "/page/0/Table/1", "bbox": [72, 140, 540, 260],
     "html": "<table><tr><td>Measure</td><td>Webcam</td><td>EyeLink</td></tr><tr><td>Accuracy (deg)</td><td>1.2</td><td>0.5</td></tr><tr><td>Precision (deg)</td><td>0.8</td><td>0.1</td></tr><tr><td>Data loss (%)</td><td>4.4</td><td>3.3</td></tr></table>",
     "children": []}]}]}
print(json.dumps(tree))
"#;

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_table_blocks_yield_no_sentences() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    // a Table block's chunk text is the chunker's rendering of the cells, not PDF
    // prose; the sentence layer must skip it the way it skips Equation blocks, or the locate
    // and sentence gates draw "[TABLE] Page 1, …" as a sentence.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("with-table.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&[
            "Prose sentence one is here.",
            "Prose sentence two follows.",
        ]]),
    )
    .unwrap();
    let fake = dir.path().join("table_sidecar.py");
    fs::write(&fake, TABLE_SIDECAR).unwrap();
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(fake.to_string_lossy().into_owned());
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();
    assert_eq!(
        result.pdf_coord,
        Some("pdf-native"),
        "warnings: {:?}",
        result.warnings
    );

    let blocks = store::list_chunk_blocks_for_doc(&db, &result.document_id).unwrap();
    let table_blocks = blocks
        .values()
        .flatten()
        .filter(|b| b.block_type == "Table")
        .count();
    assert!(
        table_blocks > 0,
        "the fixture must reach the store as a Table block: {blocks:?}"
    );
    let chunks = store::list_chunks_for_doc(&db, &result.document_id).unwrap();
    assert!(
        chunks.iter().any(|c| c.content.contains("[TABLE]")),
        "the table's chunk text is the [TABLE] rendering this test is about"
    );

    let stats = crate::sentence_index::rebuild_document(&db, &result.document_id).unwrap();
    assert_eq!(
        stats.sentences,
        2,
        "prose sentences only, none from the table rendering (chunks: {:?})",
        chunks
            .iter()
            .map(|c| c.content.as_str())
            .collect::<Vec<_>>()
    );
}

// The extractor on with no sidecar script: its own file, as this one is near 500 lines.
#[path = "ingest_pdf_native_script_tests.rs"]
mod missing_script;
// A sidecar tree with a block of a kind this binary does not know: its own file too.
#[path = "ingest_pdf_native_kind_tests.rs"]
mod unknown_kind;
// The tests that run these bodies on the default engine and on the hybrid engine: their own file too.
#[path = "ingest_pdf_native_engine_tests.rs"]
mod engines;
// The sidecar's exit 4 (fatal) and exit 3 (flagged fallback): its own file too.
#[path = "ingest_pdf_native_exit_tests.rs"]
mod sidecar_exit;
