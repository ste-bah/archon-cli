use super::*;

fn test_db() -> DbInstance {
    DbInstance::new("mem", "", "").unwrap()
}

#[test]
fn ensure_schema_creates_and_is_idempotent() {
    let db = test_db();
    ensure_corpus_schema(&db).unwrap();
    ensure_corpus_schema(&db).unwrap();
    for rel in [
        "corpus_sources",
        "corpus_clauses",
        "corpus_claims",
        "corpus_edges",
        "corpus_tensions",
        "corpus_terms",
        "corpus_groups",
        "corpus_imports",
    ] {
        assert_eq!(count_rows(&db, rel).unwrap(), 0, "{rel} should exist+empty");
    }
}

#[test]
fn claim_row_roundtrip() {
    let db = test_db();
    ensure_corpus_schema(&db).unwrap();
    let obj = serde_json::json!({
        "claim_id": "DISS-01-C0001",
        "entry_id": "dissertation",
        "unit_id": "sec-1-1",
        "claim_text": "Phantasia mediates between perception and thought.",
        "claim_kind": "interpretation",
        "stance": "asserts",
        "support_tier": "T1",
        "provenance": "FAITHFUL:aristotle",
        "locus_json": [{"locator_kind": "bekker", "work": "DA", "bekker_start": "431b1"}],
        "derivation": "agent-read",
        "schema_version": CORPUS_SCHEMA_VERSION,
    });
    let row = row_from_json(&SPEC_CLAIMS, &obj).unwrap();
    assert_eq!(put_rows(&db, None, &SPEC_CLAIMS, vec![row]).unwrap(), 1);
    assert_eq!(count_rows(&db, "corpus_claims").unwrap(), 1);
}

#[test]
fn validator_can_fail() {
    // Missing required field.
    let bad = serde_json::json!({"claim_id": "X", "claim_text": "y"});
    assert!(row_from_json(&SPEC_CLAIMS, &bad).is_err());
    // Unknown field.
    let unk = serde_json::json!({
        "claim_id": "X", "entry_id": "e", "claim_text": "t",
        "provenance": "FE", "derivation": "agent-read", "bogus_field": 1
    });
    assert!(row_from_json(&SPEC_CLAIMS, &unk).is_err());
    // Type mismatch.
    let ty = serde_json::json!({
        "clause_id": "c", "source_id": "s", "offset_semantics": "utf8-byte",
        "rights_tier": "own-work", "span_start": "not-an-int"
    });
    assert!(row_from_json(&SPEC_CLAUSES, &ty).is_err());
    // Invalid embedded JSON string.
    let ij = serde_json::json!({
        "claim_id": "X", "entry_id": "e", "claim_text": "t",
        "provenance": "FE", "derivation": "agent-read",
        "locus_json": "{broken"
    });
    assert!(row_from_json(&SPEC_CLAIMS, &ij).is_err());
}

#[test]
fn clause_stores_exact_span_with_rights_tier() {
    // Decision 1: the span is stored regardless of tier; redaction is display-side.
    let db = test_db();
    ensure_corpus_schema(&db).unwrap();
    let obj = serde_json::json!({
        "clause_id": "EQ-CL00001",
        "source_id": "equiano-1789",
        "span_start": 100, "span_end": 160,
        "offset_semantics": "utf8-byte",
        "quote": "a sixty-byte exact passage stored under third-party copyright",
        "rights_tier": "third-party-copyright",
        "redact_on_render": true,
    });
    let row = row_from_json(&SPEC_CLAUSES, &obj).unwrap();
    assert_eq!(put_rows(&db, None, &SPEC_CLAUSES, vec![row]).unwrap(), 1);
}
