//! `card_relevance` keeps the sha256 of the card each row was written on, so the store tells a
//! current row from a stale one and from an orphan; a store with the older relation (v1.13) reads as it is
//! and is upgraded by the first import that writes. The fixtures and helpers come from
//! `cards_relevance_tests.rs`. `cards_tests.rs` holds the tests of `import-cards` and `clear-cards`.

use super::*;
use crate::cards::{CARD_RELEVANCE_SCHEMA, card_json_sha256, coverage, sha256_hex};
use crate::cards_relevance::tests::{
    CARD_A, CARD_B, CTX, DOC_A, DOC_B, FILE_A, FILE_B, file, import, n_rows, put_card, store,
    stored,
};
use cozo::ScriptMutability;

fn run(db: &DbInstance, script: &str, p: BTreeMap<String, DataValue>) -> cozo::NamedRows {
    db.run_script(script, p, ScriptMutability::Mutable).unwrap()
}

/// (current, stale, orphan, missing) of `card-coverage --doc <doc>`.
fn counts(db: &DbInstance, doc: &str) -> (usize, usize, usize, usize) {
    let c = coverage(db, Some(doc)).unwrap();
    (
        c.relevance,
        c.relevance_stale,
        c.relevance_orphan,
        c.relevance_missing,
    )
}

/// The older `card_relevance`: the schema without its last column.
fn ddl_305() -> String {
    let ddl = CARD_RELEVANCE_SCHEMA.replace(",\n    card_sha256: String", "");
    assert_ne!(
        ddl, CARD_RELEVANCE_SCHEMA,
        "the card_sha256 column was not found"
    );
    ddl
}

/// A v1.13-like store: the older relation holding the two fixture blocks' rows, and their cards.
fn store_305() -> DbInstance {
    let db = DbInstance::new("mem", "", "").unwrap();
    run(&db, &ddl_305(), BTreeMap::new());
    put_card(&db, DOC_A, CARD_A); // ensure_card_schema leaves the existing card_relevance alone
    put_card(&db, DOC_B, CARD_B);
    let rows: Vec<DataValue> = [FILE_A, FILE_B]
        .iter()
        .map(|t| {
            let row = file(t).row.unwrap();
            DataValue::List(
                RELEVANCE_ROW_COLUMNS
                    .iter()
                    .map(|c| match row.get(c).unwrap() {
                        Value::Bool(b) => DataValue::from(*b),
                        v => DataValue::from(v.as_str().unwrap()),
                    })
                    .collect(),
            )
        })
        .collect();
    let mut p = BTreeMap::new();
    p.insert("rows".to_string(), DataValue::List(rows));
    run(
        &db,
        &format!(
            "?[{}] <- $rows :put card_relevance {{ document_id => {} }}",
            RELEVANCE_ROW_COLUMNS.join(", "),
            RELEVANCE_ROW_COLUMNS[1..].join(", ")
        ),
        p,
    );
    db
}

/// The row an older relation gives back for a file: its row, then card_sha256 "" (not recorded).
fn unrecorded(text: &str) -> Option<OrderedRow> {
    let mut f = file(text);
    f.card_sha256 = String::new();
    stored(&f)
}

#[test]
fn a_changed_card_leaves_its_row_stale_when_only_the_sha_is_kept() {
    // (1) alone: the card changes under the row without dropping it (what an older import-cards did); the
    // row's card_sha256 shows it was written on the earlier card
    let db = store();
    assert!(import(&db, &file(FILE_A), CTX).refused.is_empty());
    assert_eq!(counts(&db, DOC_A), (1, 0, 0, 0));
    put_card(&db, DOC_A, &CARD_A.replacen("{", "{ ", 1));
    assert_eq!(counts(&db, DOC_A), (0, 1, 0, 0));
    let row = relevance_row(&db, DOC_A).unwrap().unwrap();
    assert_eq!(row.str("card_sha256"), sha256_hex(CARD_A.as_bytes()));
    assert_ne!(
        card_json_sha256(&db, DOC_A).unwrap().unwrap(),
        row.str("card_sha256")
    );
    // and the block cannot be imported again on the new card
    let s = import(&db, &file(FILE_A), CTX);
    assert!(
        s.refused
            .join("\n")
            .contains("the block was written on another card")
    );
    // the other card is missing its row, not stale
    assert_eq!(counts(&db, DOC_B), (0, 0, 0, 1));
}

#[test]
fn a_row_without_a_card_is_an_orphan() {
    let db = store();
    assert!(import(&db, &file(FILE_A), CTX).refused.is_empty());
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(DOC_A));
    // what an older clear-cards left: the card gone, the row kept
    run(
        &db,
        "?[document_id] := *study_cards{document_id}, document_id = $did :rm study_cards {document_id}",
        p,
    );
    let c = coverage(&db, Some(DOC_A)).unwrap();
    assert_eq!((c.cards, c.missing), (0, 1));
    assert_eq!(counts(&db, DOC_A), (0, 0, 1, 0));
    // an orphan is counted for its own document only
    assert_eq!(counts(&db, DOC_B), (0, 0, 0, 1));
}

#[test]
fn a_305_relation_reads_as_stale_and_the_first_import_upgrades_it() {
    let db = store_305();
    assert_eq!(relevance_schema(&db).unwrap(), RelevanceSchema::Before309);
    // the reads take it as it is: card_sha256 "" (not recorded), counted stale
    assert_eq!(relevance_row(&db, DOC_A).unwrap(), unrecorded(FILE_A));
    assert_eq!(counts(&db, DOC_A), (0, 1, 0, 0));
    assert_eq!(counts(&db, DOC_B), (0, 1, 0, 0));
    let shas = relevance_card_shas(&db).unwrap();
    assert_eq!(shas.len(), 2);
    assert!(shas.values().all(String::is_empty));
    // export-snapshot's query on it: every column, card_sha256 ""
    let q = relevance_select(&db, "").unwrap().unwrap();
    let out = db
        .run_script(
            &format!("{q} :order document_id"),
            Default::default(),
            ScriptMutability::Immutable,
        )
        .unwrap();
    assert_eq!(out.headers, RELEVANCE_COLUMNS.to_vec());
    assert_eq!(out.rows.len(), 2);
    assert!(out.rows.iter().all(|r| r[10].get_str() == Some("")));
    // no read changed it, and a refused block does not upgrade it
    assert_eq!(relevance_schema(&db).unwrap(), RelevanceSchema::Before309);
    let refused = import(&db, &file(FILE_A), &"0".repeat(64));
    assert!(!refused.refused.is_empty());
    assert_eq!(refused.upgraded, None);
    assert_eq!(relevance_schema(&db).unwrap(), RelevanceSchema::Before309);
    // the first block written upgrades the relation, every row kept, then writes its own row
    let s = import(&db, &file(FILE_A), CTX);
    assert!(s.refused.is_empty(), "{:?}", s.refused);
    assert_eq!(s.upgraded, Some(2));
    assert_eq!(s.replaced, unrecorded(FILE_A));
    assert_eq!(relevance_schema(&db).unwrap(), RelevanceSchema::Current);
    assert_eq!(n_rows(&db), 2);
    assert_eq!(relevance_row(&db, DOC_A).unwrap(), stored(&file(FILE_A)));
    assert_eq!(relevance_row(&db, DOC_B).unwrap(), unrecorded(FILE_B));
    assert_eq!(counts(&db, DOC_A), (1, 0, 0, 0));
    assert_eq!(counts(&db, DOC_B), (0, 1, 0, 0));
    // the next block finds nothing to upgrade, and its import records its card
    let s = import(&db, &file(FILE_B), CTX);
    assert!(s.refused.is_empty(), "{:?}", s.refused);
    assert_eq!(s.upgraded, None);
    assert_eq!(counts(&db, DOC_B), (1, 0, 0, 0));
    assert_eq!(n_rows(&db), 2);
}

#[test]
fn a_card_relevance_of_other_columns_is_an_error() {
    let db = DbInstance::new("mem", "", "").unwrap();
    run(
        &db,
        ":create card_relevance { document_id: String => note: String }",
        BTreeMap::new(),
    );
    put_card(&db, DOC_A, CARD_A);
    let e = relevance_schema(&db).unwrap_err().to_string();
    assert!(e.contains("neither the current ["), "{e}");
    assert!(e.contains("nor the earlier ["), "{e}");
    assert!(coverage(&db, Some(DOC_A)).is_err());
    assert!(relevance_row(&db, DOC_A).is_err());
}
