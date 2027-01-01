//! Tests of the sidecar's block font sizes and figure placements: parsing `native_extras`, writing
//! them to the store, and one ingest through a stand-in sidecar writing them with the chunks.

use super::*;

fn leaf(i: usize, bbox: [f32; 4], size: Value, lines: u64) -> Value {
    serde_json::json!({"block_type": "Text", "id": format!("/page/0/Text/{i}"), "html": "<p>x</p>",
        "bbox": bbox, "children": [], "font_size": size, "size_lines": lines})
}

fn tree(leaves: Vec<Value>, figures: Value) -> Value {
    serde_json::json!({"block_type": "Document", "native_extras": {"version": 1, "figures": figures},
        "children": [{"block_type": "Page", "id": "/page/0/Page/0", "bbox": [0, 0, 612, 792], "children": leaves},
                     {"block_type": "Page", "id": "/page/1/Page/1", "bbox": [0, 0, 612, 792], "children": []}]})
}

const HEAD: [f32; 4] = [72.0, 76.5, 300.25, 95.0];
const BODY: [f32; 4] = [72.0, 120.0, 540.0, 170.0];

#[test]
fn pdf_native_extras_parse_sizes_null_sizes_and_placements() {
    let figs = serde_json::json!([
        {"page": 1, "xref": 7, "bbox": [100, 250, 400, 500], "area_share": 0.1547, "rotation": 0, "skip": null},
        {"page": 1, "xref": 9, "bbox": [500, 40, 530, 70], "area_share": 0.0019, "rotation": 0,
         "skip": "area 0.19% of page < 2%"}]);
    let t = tree(
        vec![leaf(0, HEAD, 18.0.into(), 1), leaf(1, BODY, Value::Null, 0)],
        figs,
    );
    let x = parse_extras(&t).unwrap().expect("extras");
    assert_eq!(x.sizes.len(), 2);
    assert_eq!(
        (x.sizes[0].page, x.sizes[0].bbox),
        (1, HEAD),
        "/page/0/ is page 1"
    );
    assert_eq!((x.sizes[0].font_size, x.sizes[0].lines), (Some(18.0), 1));
    assert_eq!(
        (x.sizes[1].font_size, x.sizes[1].lines),
        (None, 0),
        "null stays unknown"
    );
    assert_eq!(
        x.figures[1].skip.as_deref(),
        Some("area 0.19% of page < 2%")
    );
    assert_eq!(x.figures[0].bbox, [100.0, 250.0, 400.0, 500.0]);
    // the tsv engine writes none: no extras, no error
    let tsv: Value = serde_json::json!({"block_type": "Document", "children": []});
    assert_eq!(parse_extras(&tsv), Ok(None));
}

#[test]
fn pdf_native_extras_a_leaf_without_a_size_or_a_newer_version_is_refused() {
    let mut t = tree(vec![leaf(3, HEAD, 10.0.into(), 2)], serde_json::json!([]));
    t["children"][0]["children"][0]
        .as_object_mut()
        .unwrap()
        .remove("font_size");
    let err = parse_extras(&t).unwrap_err();
    assert_eq!(err, "pdf-native block /page/0/Text/3 has no font_size");
    let mut t = tree(vec![], serde_json::json!([]));
    t["native_extras"]["version"] = 2.into();
    assert!(parse_extras(&t).unwrap_err().contains("version Some(2)"));
}

fn block(chunk: &str, idx: u32, bbox: [f32; 4]) -> crate::models::ChunkBlock {
    crate::models::ChunkBlock {
        chunk_id: chunk.into(),
        block_idx: idx,
        char_start: 0,
        char_end: 1,
        page: 1,
        x0: bbox[0],
        y0: bbox[1],
        x1: bbox[2],
        y1: bbox[3],
        block_type: "Text".into(),
        text_hash: String::new(),
    }
}

fn sizes_rows(db: &DbInstance) -> Vec<Vec<DataValue>> {
    let q = "?[c, b, s, l, src] := *doc_chunk_block_sizes{chunk_id: c, block_idx: b, font_size: s, \
             lines: l, source: src}";
    db.run_script(q, BTreeMap::new(), ScriptMutability::Immutable)
        .unwrap()
        .rows
}

#[test]
fn pdf_native_extras_persist_replaces_the_documents_rows_and_keeps_others() {
    let db = DbInstance::new("mem", "", Default::default()).unwrap();
    crate::schema::ensure_doc_schema(&db).unwrap();
    for (cid, did) in [("chunk-docA-0", "docA"), ("chunk-docB-0", "docB")] {
        let q = "?[chunk_id, document_id, artifact_id, chunk_index, page_start, page_end, content, \
                 content_hash, embedding_status] <- [[$c, $d, 'a', 0, 1, 1, 'x', 'h', 'pending']] \
                 :put doc_chunks {chunk_id => document_id, artifact_id, chunk_index, page_start, \
                 page_end, content, content_hash, embedding_status}";
        let p = BTreeMap::from([("c".into(), cid.into()), ("d".into(), did.into())]);
        db.run_script(q, p, ScriptMutability::Mutable).unwrap();
    }
    let three = [HEAD, BODY, [1.0, 2.0, 3.0, 4.0]];
    let blocks: Vec<_> = (0..3)
        .map(|i| block("chunk-docA-0", i, three[i as usize]))
        .collect();
    crate::store::insert_chunk_blocks(&db, &blocks).unwrap();
    // an earlier ingest's rows: one of docA past today's blocks (stale), one of docB (kept)
    let old = |c: &str, b| (c.to_string(), b, 9.0, 1, "import".to_string());
    crate::store::put_block_sizes(&db, &[old("chunk-docA-0", 7), old("chunk-docB-0", 0)]).unwrap();
    assert_eq!(
        figure_placements_for_doc(&db, "docA").unwrap(),
        None,
        "not recorded yet"
    );
    let t = tree(
        vec![leaf(0, HEAD, 18.0.into(), 1), leaf(1, BODY, Value::Null, 0)],
        serde_json::json!([]),
    );
    let x = parse_extras(&t).unwrap().unwrap();
    let w = persist_native_extras(&db, "docA", &x).unwrap();
    let want = ExtrasWritten {
        sized: 1,
        unsized_blocks: 1,
        unmatched: 1,
        ..Default::default()
    };
    assert_eq!(w, want);
    let rows = sizes_rows(&db);
    let show = |r: &Vec<DataValue>| {
        format!(
            "{} {} {} {} {}",
            r[0].get_str().unwrap(),
            r[1].get_int().unwrap(),
            r[2].get_float().unwrap(),
            r[3].get_int().unwrap(),
            r[4].get_str().unwrap()
        )
    };
    let got: Vec<String> = rows.iter().map(show).collect();
    assert_eq!(
        got,
        [
            "chunk-docA-0 0 18 1 sidecar",
            "chunk-docA-0 1 0 0 sidecar",
            "chunk-docB-0 0 9 1 import"
        ]
    );
    assert_eq!(
        figure_placements_for_doc(&db, "docA").unwrap(),
        Some(vec![]),
        "no figures"
    );
    // a second run of the same document: the same rows, none duplicated
    assert_eq!(persist_native_extras(&db, "docA", &x).unwrap(), want);
    assert_eq!(sizes_rows(&db), rows);
}

/// A valid one-page born-digital PDF (correct xref offsets) holding `line` in Helvetica.
fn one_page_pdf(line: &str) -> Vec<u8> {
    let content = format!("BT /F1 12 Tf 72 700 Td ({line}) Tj ET\n");
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> \
         /Contents 4 0 R >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
    for (i, o) in objs.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let at = out.len();
    out.extend_from_slice(xref.as_bytes());
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n",
        objs.len() + 1
    );
    out.extend_from_slice(trailer.as_bytes());
    out
}

/// One ingest through a stand-in sidecar (it prints a fixed tree) writes every stored block's size
/// and the document's placements with its chunks; a reprocess leaves the same rows.
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn pdf_native_one_ingest_writes_block_sizes_and_placements_with_the_chunks() {
    use crate::ingest::tests::{PdfNeeds, host_has_pdf_tools};
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("sized.pdf");
    std::fs::write(
        &pdf,
        one_page_pdf("Introduction to the method and its body text."),
    )
    .unwrap();
    let mut heading = leaf(0, HEAD, 18.0.into(), 1);
    heading["block_type"] = "SectionHeader".into();
    heading["html"] = "<h2>Introduction</h2>".into();
    let mut body = leaf(1, BODY, 10.0.into(), 3);
    body["html"] = "<p>The method and its body text, set at ten points.</p>".into();
    let mut no_size = leaf(2, [72.0, 600.0, 300.0, 620.0], Value::Null, 0);
    no_size["html"] = "<p>A block no text line was measured in.</p>".into();
    let figs = serde_json::json!([
        {"page": 1, "xref": 7, "bbox": [100, 250, 400, 500], "area_share": 0.1547, "rotation": 0, "skip": null},
        {"page": 1, "xref": 9, "bbox": [500, 40, 530, 70], "area_share": 0.0019, "rotation": 0,
         "skip": "area 0.19% of page < 2%"}]);
    let json = dir.path().join("tree.json");
    std::fs::write(&json, tree(vec![heading, body, no_size], figs).to_string()).unwrap();
    let script = dir.path().join("stand_in.py");
    let body = format!("print(open({:?}).read())\n", json.to_string_lossy());
    std::fs::write(&script, body).unwrap();
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(script.to_string_lossy().into_owned());
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Tsv;
    let db = DbInstance::new("mem", "", Default::default()).unwrap();
    let doc = crate::ingest::ingest_file_with_policy(&db, &pdf, &policy)
        .await
        .unwrap();
    assert_eq!(doc.pdf_coord, Some("pdf-native"), "{:?}", doc.warnings);
    let did = doc.document_id;
    let blocks = crate::store::list_chunk_blocks_for_doc(&db, &did).unwrap();
    let sizes = crate::store::list_block_sizes_for_doc(&db, &did).unwrap();
    let stored: usize = blocks.values().map(Vec::len).sum();
    assert_eq!(stored, 3, "{blocks:?}");
    assert_eq!(
        sizes.len(),
        stored,
        "a row for every stored block: {sizes:?}"
    );
    let mut got: Vec<(f32, u32)> = sizes.values().copied().collect();
    got.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(
        got,
        [(0.0, 0), (10.0, 3), (18.0, 1)],
        "the null size is unknown"
    );
    let rows = sizes_rows(&db);
    assert!(rows.iter().all(|r| r[4].get_str() == Some(SIZE_SOURCE)));
    let placed = figure_placements_for_doc(&db, &did)
        .unwrap()
        .expect("recorded");
    assert_eq!(placed.len(), 2);
    assert_eq!(placed.iter().filter(|f| f.skip.is_none()).count(), 1);
    // a second ingest of the same PDF (reprocess in place): the same rows, none duplicated
    crate::reprocess::reprocess_document_with_policy(&db, &did, &policy)
        .await
        .unwrap();
    assert_eq!(sizes_rows(&db), rows);
    assert_eq!(figure_placements_for_doc(&db, &did).unwrap(), Some(placed));
}
