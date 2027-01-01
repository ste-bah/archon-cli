//! Tests of the clause quote gate (`corpus_index_verify.rs`). A quote found only with a
//! display-equation row left out passes, counted and named apart from the plain exact ones.

use super::*;
use archon_docs::models::{ChunkArtifact, ChunkBlock};

fn db_with_doc_chunk() -> DbInstance {
    let db = DbInstance::new("mem", "", "").unwrap();
    archon_docs::schema::ensure_doc_schema(&db).unwrap();
    archon_docs::store::insert_chunk(
        &db,
        &ChunkArtifact {
            chunk_id: "chunk-doc-aaaa-0".into(),
            document_id: "doc-aaaa".into(),
            artifact_id: "ocr-aaaa".into(),
            chunk_index: 0,
            page_start: 1,
            page_end: 1,
            content: "The discriminating power and the time of its exercise \
                      must be one and undivided."
                .into(),
            content_hash: "h".into(),
            embedding_status: "pending".into(),
        },
    )
    .unwrap();
    db
}

fn rec(text_layer: &str, quote: &str) -> (usize, serde_json::Value) {
    (
        1,
        serde_json::json!({
            "clause_id": "cl-test-001",
            "text_layer_id": text_layer,
            "normalized_quote": quote,
        }),
    )
}

#[test]
fn exact_quote_passes_the_gate() {
    let db = db_with_doc_chunk();
    let (pass, reject, stats) = gate_clause_records(
        &db,
        vec![rec(
            "archon:doc-aaaa",
            "the time of its exercise must be one and undivided",
        )],
    );
    assert_eq!(pass.len(), 1, "reject: {reject:?}");
    assert_eq!((stats.exact, stats.stepped, stats.fuzzy), (1, 0, 0));
    // The stepped count is printed when it is 0 too, and no stepped line follows
    assert_eq!(
        stats.summary(),
        "quote gate: 1 exact, 0 exact stepping over display equations, 0 fuzzy>=0.9, \
         0 unanchored (skipped), 0 rejected"
    );
}

// A document whose page holds prose, a display equation (a row of its own, its LaTeX as
// stored) and prose again, stored as ingest stores the rows (`doc_chunk_blocks`).
const EQ_BEFORE: &str = "Substituting the calibration into the model, we obtain";
const EQ_LATEX: &str = r"\mathcal{K}_{\mathrm{dec}}=\mathbf{W}_{t}^{\top}\mathbf{W}_{c} \tag{43}";
const EQ_AFTER: &str = "The equivalence between the two lines follows from the matrix identity.";

fn db_with_equation_row() -> DbInstance {
    let db = DbInstance::new("mem", "", "").unwrap();
    archon_docs::schema::ensure_doc_schema(&db).unwrap();
    let content = format!("{EQ_BEFORE}\n{EQ_LATEX}\n{EQ_AFTER}");
    archon_docs::store::insert_chunk(
        &db,
        &ChunkArtifact {
            chunk_id: "chunk-doc-eq-0".into(),
            document_id: "doc-eq".into(),
            artifact_id: "ocr-eq".into(),
            chunk_index: 0,
            page_start: 19,
            page_end: 19,
            content: content.clone(),
            content_hash: "h".into(),
            embedding_status: "pending".into(),
        },
    )
    .unwrap();
    let mut at = 0;
    let rows: Vec<ChunkBlock> = [
        ("Text", EQ_BEFORE),
        ("Equation", EQ_LATEX),
        ("Text", EQ_AFTER),
    ]
    .iter()
    .enumerate()
    .map(|(i, &(kind, text))| {
        let start = content[at..].find(text).unwrap() + at;
        at = start + text.len();
        ChunkBlock {
            chunk_id: "chunk-doc-eq-0".into(),
            block_idx: i as u32,
            char_start: start,
            char_end: at,
            page: 19,
            x0: 47.88,
            y0: 100.0 + 30.0 * i as f32,
            x1: 300.0,
            y1: 125.0 + 30.0 * i as f32,
            block_type: kind.into(),
            text_hash: format!("h{i}"),
        }
    })
    .collect();
    archon_docs::store::insert_chunk_blocks(&db, &rows).unwrap();
    db
}

fn clause(n: usize, quote: &str) -> (usize, serde_json::Value) {
    (
        n,
        serde_json::json!({
            "clause_id": format!("cl-eq-{n:03}"),
            "text_layer_id": "archon:doc-eq",
            "normalized_quote": quote,
        }),
    )
}

#[test]
fn a_quote_stepping_over_a_display_equation_passes_counted_and_named_apart() {
    let db = db_with_equation_row();
    let stepped = format!("{EQ_BEFORE} {EQ_AFTER}");
    let (pass, reject, stats) = gate_clause_records(&db, vec![clause(3, &stepped)]);
    // verified: it passes, as before the stepped count
    assert_eq!(pass.len(), 1, "reject: {reject:?}");
    assert!(reject.is_empty());
    // but never counted as plain exact (before the stepped count: exact 1, nothing named)
    assert_eq!((stats.exact, stats.stepped, stats.fuzzy), (0, 1, 0));
    let summary = stats.summary();
    let lines: Vec<&str> = summary.lines().collect();
    assert_eq!(
        lines,
        [
            "quote gate: 0 exact, 1 exact stepping over display equations, 0 fuzzy>=0.9, \
             0 unanchored (skipped), 0 rejected",
            "quote gate: stepped: line 3, clause cl-eq-003, doc-eq: exact, stepping over (43) on \
             p19 — \"Substituting the calibration into the model, we obtain The e…\"",
        ]
    );
}

#[test]
fn each_verdict_has_its_own_count_and_only_stepped_records_are_named() {
    let db = db_with_equation_row();
    let records = vec![
        clause(1, EQ_AFTER),                           // exact as the text reads
        clause(2, &format!("{EQ_BEFORE} {EQ_AFTER}")), // stepping over (43)
        clause(
            3,
            "The equivalence between the two lines follows from the matrix identities.",
        ), // fuzzy
        clause(
            4,
            "phlogiston chambers definitely orbit the crystalline moon tonight",
        ), // rejected
        clause(5, &format!("we obtain {EQ_AFTER}")),   // stepping over (43), shorter
    ];
    let (pass, reject, stats) = gate_clause_records(&db, records);
    let passed: Vec<usize> = pass.iter().map(|(n, _)| *n).collect();
    assert_eq!(passed, [1, 2, 3, 5], "reject: {reject:?}");
    assert_eq!(
        (stats.exact, stats.stepped, stats.fuzzy, stats.rejected),
        (1, 2, 1, 1)
    );
    let summary = stats.summary();
    let named: Vec<&str> = summary
        .lines()
        .filter(|l| l.starts_with("quote gate: stepped: "))
        .collect();
    assert_eq!(named.len(), 2, "{summary}");
    assert!(named[0].starts_with("quote gate: stepped: line 2, clause cl-eq-002"));
    assert!(named[1].starts_with("quote gate: stepped: line 5, clause cl-eq-005"));
    assert!(
        named[1].ends_with("— \"we obtain The equivalence between the two lines follows from…\"")
    );
}

#[test]
fn an_ellipsis_marking_the_left_out_equation_is_still_rejected() {
    // The gate counts the unmarked step as verified and leaves the ellipsis rule as it was:
    // the marked omission verifies only fuzzy, below the floor, and is quarantined.
    let db = db_with_equation_row();
    let marked = format!("{EQ_BEFORE} … {EQ_AFTER}");
    let (pass, reject, stats) = gate_clause_records(&db, vec![clause(1, &marked)]);
    assert!(pass.is_empty());
    assert_eq!((stats.stepped, stats.rejected), (0, 1));
    assert!(stats.stepped_records.is_empty());
    assert_eq!(reject.len(), 1);
}

#[test]
fn fabricated_quote_is_quarantined() {
    let db = db_with_doc_chunk();
    let (pass, reject, stats) = gate_clause_records(
        &db,
        vec![rec(
            "archon:doc-aaaa",
            "phlogiston chambers definitely orbit the crystalline moon tonight",
        )],
    );
    assert!(pass.is_empty());
    assert_eq!(reject.len(), 1);
    assert_eq!(stats.rejected, 1);
    assert!(reject[0].2.contains("doc-aaaa"), "reason: {}", reject[0].2);
}

#[test]
fn unanchored_row_skips_the_gate() {
    let db = db_with_doc_chunk();
    let (pass, reject, stats) =
        gate_clause_records(&db, vec![rec("", "any quote about anything at all here")]);
    assert_eq!(pass.len(), 1);
    assert!(reject.is_empty());
    assert_eq!(stats.skipped_unanchored, 1);
}

#[test]
fn anchored_row_with_tiny_quote_is_quarantined() {
    let db = db_with_doc_chunk();
    let (pass, reject, _stats) =
        gate_clause_records(&db, vec![rec("archon:doc-aaaa", "one two three")]);
    assert!(pass.is_empty());
    assert!(reject[0].2.contains("<4-word"));
}

fn insert_source(db: &DbInstance, source_id: &str, doc: &str, title: &str) {
    archon_knowledge::corpus::ensure_corpus_schema(db).unwrap();
    let spec = archon_knowledge::corpus::spec_for_kind("sources").unwrap();
    let row = archon_knowledge::corpus::row_from_json(
        spec,
        &serde_json::json!({
            "source_id": source_id, "doc_id": source_id,
            "archon_document_id": doc, "sha256": "shaA",
            "bibliography_json": {"title": title},
            "rights_tier": "third-party-copyright",
        }),
    )
    .unwrap();
    archon_knowledge::corpus::put_rows(db, None, spec, vec![row]).unwrap();
}

#[test]
fn unanchored_row_with_ingested_source_is_quarantined() {
    // Gate-dodge-by-omission: the source IS ingested, so an unanchored row is
    // an unverified quote wearing cited-only camouflage — rejected.
    let db = db_with_doc_chunk();
    insert_source(&db, "src-test", "doc-aaaa", "A Title");
    let (line, mut obj) = rec("", "the time of its exercise must be one and undivided");
    obj["source_id"] = serde_json::json!("src-test");
    let (pass, reject, _s) = gate_clause_records(&db, vec![(line, obj)]);
    assert!(pass.is_empty());
    assert!(
        reject[0].2.contains("is ingested as doc-aaaa"),
        "{}",
        reject[0].2
    );
}

#[test]
fn foreign_text_layer_scheme_is_quarantined() {
    // Non-archon schemes used to bypass the gate silently; now rejected.
    let db = db_with_doc_chunk();
    let (pass, reject, _s) = gate_clause_records(
        &db,
        vec![rec(
            "sandbox-chunk:x1",
            "any quote of sufficient length here",
        )],
    );
    assert!(pass.is_empty());
    assert!(reject[0].2.contains("unrecognized text_layer_id scheme"));
}

fn src_rec(source_id: &str, doc: &str, sha: &str, title: &str) -> (usize, serde_json::Value) {
    (
        1,
        serde_json::json!({
            "source_id": source_id, "doc_id": source_id,
            "archon_document_id": doc, "sha256": sha,
            "bibliography_json": {"title": title},
            "rights_tier": "third-party-copyright",
        }),
    )
}

#[test]
fn source_identity_collision_is_quarantined_unless_replace() {
    let db = db_with_doc_chunk();
    insert_source(&db, "src:elpidorou-2018", "doc-aaaa", "The Good of Boredom");
    // Same id, different work → rejected without --replace-sources…
    let (pass, reject, n) = gate_source_records(
        &db,
        vec![src_rec("src:elpidorou-2018", "", "shaB", "The Bored Mind")],
        false,
    );
    assert!(pass.is_empty() && n == 1);
    assert!(
        reject[0].2.contains("different identity"),
        "{}",
        reject[0].2
    );
    // …allowed with it.
    let (pass, _r, n) = gate_source_records(
        &db,
        vec![src_rec("src:elpidorou-2018", "", "shaB", "The Bored Mind")],
        true,
    );
    assert_eq!((pass.len(), n), (1, 0));
}

#[test]
fn duplicate_work_under_second_source_id_is_quarantined() {
    let db = db_with_doc_chunk();
    insert_source(&db, "src:fahlman-msbs-2013", "doc-aaaa", "MSBS");
    let (pass, reject, n) = gate_source_records(
        &db,
        vec![src_rec("src:fahlman-boredom-2013", "doc-aaaa", "", "MSBS")],
        false,
    );
    assert!(pass.is_empty() && n == 1);
    assert!(
        reject[0].2.contains("already registered under source"),
        "{}",
        reject[0].2
    );
}
