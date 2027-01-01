use super::*;
use crate::{elements, paragraphs};

const TABLE: &str = "[TABLE] Page 15, 4 rows × 3 columns\n| No. | MAE (px) | MAE (deg) |\n| --- | --- | --- |\n\
                     |  | TL | NT |\n| 500 | 186.36 | 5.32 |\n| a\\|b | 1 | 2 |";

fn para(pid: &str, text: &str, start: usize) -> ParaText {
    ParaText {
        row: paragraphs::ParagraphRow {
            para_id: pid.into(),
            document_id: "doc-1".into(),
            chunk_id: "chunk-1".into(),
            block_idx: 3,
            page: 2,
            page_printed: String::new(),
            ordinal: 1,
            byte_start: start,
            byte_end: start + text.len(),
            text_sha256: sha256_hex(text.as_bytes()),
            bbox_json: "[1.00,2.00,3.00,4.00]".into(),
            role: "body".into(),
            section_path: String::new(),
            word_count: 0,
            derivation_version: String::new(),
        },
        text: text.into(),
    }
}

pub(crate) fn texts() -> DocTexts {
    let mut t = DocTexts {
        document_id: "doc-1".into(),
        doc_sha256: "f".repeat(64),
        ..Default::default()
    };
    t.paragraphs.insert(
        "para-a".into(),
        para(
            "para-a",
            "While the base model has a high error of 1.92 ± 0.20 cm, it improved.",
            100,
        ),
    );
    t.tables.insert(
        "el-t".into(),
        TableText {
            element: elements::ElementRow {
                element_id: "el-t".into(),
                document_id: "doc-1".into(),
                kind: "table".into(),
                page: 15,
                bbox_json: "[10.00,10.00,200.00,100.00]".into(),
                chunk_id: "chunk-2".into(),
                block_idx: 7,
                text_sha256: sha256_hex(TABLE.as_bytes()),
                caption_para_id: "para-cap".into(),
                owner_para_id: "para-cap".into(),
                caption_text: String::new(),
                source: "block".into(),
                derivation_version: String::new(),
            },
            text: TABLE.into(),
            block_start: 1000,
        },
    );
    t
}

pub(crate) fn bundle(anchors: Vec<BundleAnchor>, results: Vec<BundleResult>) -> Bundle {
    Bundle {
        format: BUNDLE_FORMAT.into(),
        document_id: "doc-1".into(),
        schema_version: SCHEMA_VERSION.into(),
        provenance: BundleProvenance {
            model: "m".into(),
            run_id: "r1".into(),
            ..Default::default()
        },
        verdict: BundleVerdict {
            complete: true,
            values: 2,
            rejected: 0,
            folds: 0,
        },
        card: serde_json::json!({"schema": "studycard-v1", "document_id": "doc-1"}),
        anchors,
        results,
    }
}

pub(crate) fn pa(path: &str, quote: &str) -> BundleAnchor {
    BundleAnchor {
        path: path.into(),
        kind: "para".into(),
        para_id: "para-a".into(),
        quote: quote.into(),
        numeric: true,
        ..Default::default()
    }
}

fn ca(path: &str, r: usize, c: usize, cell: &str) -> BundleAnchor {
    BundleAnchor {
        path: path.into(),
        kind: "cell".into(),
        element_id: "el-t".into(),
        row: Some(r),
        col: Some(c),
        cell: cell.into(),
        numeric: true,
        ..Default::default()
    }
}

#[test]
fn grid_cells_carry_byte_ranges_and_unescaped_pipes() {
    let g = parse_table_grid(TABLE).unwrap();
    assert_eq!(g.len(), 4);
    assert_eq!(g[2][2].text, "5.32");
    assert_eq!(&TABLE[g[2][2].start..g[2][2].end], "5.32");
    assert_eq!(g[1][0].text, "");
    assert_eq!(g[3][0].text, "a|b");
    assert_eq!(&TABLE[g[3][0].start..g[3][0].end], "a\\|b");
    assert!(parse_table_grid("plain text").is_err());
}

#[test]
fn paragraph_and_cell_anchors_verify_with_chunk_offsets() {
    let t = texts();
    let (ok, bad) = verify(
        &bundle(
            vec![
                pa("results[R1]", "a high error of 1.92 ± 0.20 cm"),
                ca("results[R2]", 2, 2, "5.32"),
            ],
            vec![],
        ),
        &t,
    );
    assert!(bad.is_empty(), "{bad:?}");
    let p = &ok[0];
    let off = t.paragraphs["para-a"].text.find("a high error").unwrap();
    assert_eq!(p.byte_start as usize, 100 + off);
    assert_eq!(
        (p.byte_end - p.byte_start) as usize,
        "a high error of 1.92 ± 0.20 cm".len()
    );
    assert_eq!(p.bbox_kind, "paragraph");
    let c = &ok[1];
    assert_eq!(
        &TABLE[(c.byte_start - 1000) as usize..(c.byte_end - 1000) as usize],
        "5.32"
    );
    assert_eq!(c.owner_para_id, "para-cap");
    assert_eq!(c.bbox_kind, "table");
}

#[test]
fn failing_anchors_are_refused_with_reasons() {
    let t = texts();
    let (ok, bad) = verify(
        &bundle(
            vec![
                pa("a", "a high error of 1.93 ± 0.20 cm"),
                pa("b", "error of 1.92"),
                ca("c", 2, 1, "5.32"),
                ca("d", 9, 9, "5.32"),
                BundleAnchor {
                    path: "e".into(),
                    kind: "cell".into(),
                    element_id: "el-t".into(),
                    cell: "5.32".into(),
                    ..Default::default()
                },
                BundleAnchor {
                    path: "f".into(),
                    kind: "para".into(),
                    para_id: "para-x".into(),
                    quote: "a b c d".into(),
                    ..Default::default()
                },
                pa("a", "a high error of 1.92 ± 0.20 cm"),
            ],
            vec![],
        ),
        &t,
    );
    assert!(ok.is_empty());
    let joined = bad.join("\n");
    for needle in [
        "byte-exact",
        "under 4 words",
        "holds \"186.36\"",
        "outside the grid",
        "needs its row and col",
        "is not a paragraph of",
        "listed twice",
    ] {
        assert!(joined.contains(needle), "missing {needle:?} in\n{joined}");
    }
}

#[test]
fn a_changed_store_text_is_refused() {
    let mut t = texts();
    t.paragraphs.get_mut("para-a").unwrap().text.push('!');
    let (_ok, bad) = verify(
        &bundle(vec![pa("a", "a high error of 1.92 ± 0.20 cm")], vec![]),
        &t,
    );
    assert!(bad[0].contains("store defect"));
    let mut t = texts();
    t.tables.get_mut("el-t").unwrap().text.push(' ');
    let (_ok, bad) = verify(&bundle(vec![ca("c", 2, 2, "5.32")], vec![]), &t);
    assert!(bad[0].contains("no longer hashes"));
}

#[test]
fn bundle_checks() {
    let mut b = bundle(
        vec![],
        vec![BundleResult {
            result_id: "R1".into(),
            anchor_path: "results[R1]".into(),
            ..Default::default()
        }],
    );
    b.format = "x".into();
    let bad = check_bundle(&b).join("\n");
    assert!(
        bad.contains("format")
            && bad.contains("no anchors")
            && bad.contains("not among the anchors")
    );
}

#[test]
fn import_writes_idempotently_and_statistic_rows_only_with_word_boxes() {
    let db = DbInstance::new("mem", "", "").unwrap();
    let t = texts();
    let mut boxed = ca("results[R2]", 2, 2, "5.32");
    boxed.word_box = Some(BundleBox {
        page: 15,
        bbox: [120.0, 40.0, 140.0, 48.0],
        kind: "word".into(),
    });
    let results = vec![
        BundleResult {
            result_id: "R1".into(),
            study_id: "S1".into(),
            quantity: "gaze-accuracy".into(),
            value_text: "1.92".into(),
            value: Some(1.92),
            unit: "cm".into(),
            aggregate: "mean".into(),
            source: "own".into(),
            anchor_path: "results[R1]".into(),
            ..Default::default()
        },
        BundleResult {
            result_id: "R2".into(),
            study_id: "S1".into(),
            quantity: "gaze-accuracy".into(),
            value_text: "5.32".into(),
            value: Some(5.32),
            unit: "deg".into(),
            aggregate: "mean".into(),
            source: "own".into(),
            anchor_path: "results[R2]".into(),
            ..Default::default()
        },
    ];
    let b = bundle(
        vec![pa("results[R1]", "a high error of 1.92 ± 0.20 cm"), boxed],
        results,
    );
    let s = import_bundle(&db, None, &b, &t).unwrap();
    assert!(s.refused.is_empty(), "{:?}", s.refused);
    assert_eq!(
        (s.anchors, s.results, s.statistics, s.removed_before),
        (2, 2, 1, 0)
    );
    let s2 = import_bundle(&db, None, &b, &t).unwrap();
    assert_eq!(
        (s2.anchors, s2.results, s2.statistics, s2.removed_before),
        (2, 2, 1, 1)
    );
    let n = |q: &str| {
        db.run_script(q, Default::default(), ScriptMutability::Immutable)
            .unwrap()
            .rows
            .len()
    };
    assert_eq!(n("?[a] := *card_anchors{anchor_id: a}"), 2);
    assert_eq!(n("?[r] := *card_results{result_id: r}"), 2);
    assert_eq!(
        n("?[e] := *doc_elements{element_id: e, kind}, kind = 'statistic'"),
        1
    );
    let (head, anchors) = dump_document(&db, "doc-1").unwrap();
    assert_eq!(head.unwrap()["n_results"], 2);
    assert_eq!(anchors.len(), 2);
    // a refused bundle writes nothing and leaves the earlier import in place
    let bad = bundle(
        vec![pa("results[R1]", "not in the paragraph at all")],
        vec![],
    );
    let s3 = import_bundle(&db, None, &bad, &t).unwrap();
    assert!(!s3.refused.is_empty());
    assert_eq!(n("?[a] := *card_anchors{anchor_id: a}"), 2);
    assert_eq!(clear_document(&db, None, "doc-1").unwrap().cards, 1);
    assert_eq!(n("?[a] := *card_anchors{anchor_id: a}"), 0);
    assert_eq!(n("?[e] := *doc_elements{element_id: e}"), 0);
}

#[test]
fn read_commands_never_create_card_relations() {
    let db = DbInstance::new("mem", "", "").unwrap();
    let relations = |db: &DbInstance| {
        db.run_script(
            "::relations",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .unwrap()
        .rows
        .len()
    };
    let before = relations(&db);
    assert_eq!(
        missing_card_relations(&db).unwrap(),
        CARD_RELATIONS.to_vec()
    );
    let c = coverage(&db, Some("doc-x")).unwrap();
    assert_eq!((c.documents, c.cards, c.missing), (1, 0, 1));
    assert!(dump_document(&db, "doc-x").unwrap().0.is_none());
    assert_eq!(
        clear_document(&db, None, "doc-x").unwrap(),
        Cleared::default()
    );
    assert_eq!(relations(&db), before, "a read command created schema");
    // the query export-snapshot runs for a missing relation: no rows, nothing created
    let empty = db
        .run_script(
            "?[a, b] <- [] :order a",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .unwrap();
    assert!(empty.rows.is_empty());
    assert_eq!(relations(&db), before);
    ensure_card_schema(&db).unwrap();
    assert!(missing_card_relations(&db).unwrap().is_empty());
}
