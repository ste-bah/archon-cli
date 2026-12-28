//! The tests of `cards_relevance.rs`. The fixtures are two invented `card-relevance-v1` files
//! of the shape the relevance pass writes (one as a model run writes it, one as the out-of-scope rule
//! does) and the two `study_cards.card_json` they were written on, byte for byte. The helpers are `pub(crate)`:
//! the tests of `card_sha256` (`cards_relevance_store_tests.rs`, `cards_tests.rs`) use the same fixtures.

use super::*;
use crate::cards::{
    CARD_RELEVANCE_SCHEMA, DERIVATION_VERSION, SCHEMA_VERSION, coverage, ddl_columns,
    ensure_card_schema,
};
use crate::cards_relevance_store::json_of;
use cozo::ScriptMutability;

pub(crate) const DOC_A: &str = "doc-3f2a9c10-6b7e-4d21-9e84-0c5d7a1b2e30";
pub(crate) const DOC_B: &str = "doc-8b41d6e2-2c93-4f07-a5b8-6e1f30c9d417";
pub(crate) const FILE_A: &str =
    include_str!("../tests/fixtures/card_relevance/doc-3f2a9c10-6b7e-4d21-9e84-0c5d7a1b2e30.json");
pub(crate) const CARD_A: &str = include_str!(
    "../tests/fixtures/card_relevance/doc-3f2a9c10-6b7e-4d21-9e84-0c5d7a1b2e30.card_json"
);
pub(crate) const FILE_B: &str =
    include_str!("../tests/fixtures/card_relevance/doc-8b41d6e2-2c93-4f07-a5b8-6e1f30c9d417.json");
pub(crate) const CARD_B: &str = include_str!(
    "../tests/fixtures/card_relevance/doc-8b41d6e2-2c93-4f07-a5b8-6e1f30c9d417.card_json"
);
/// sha256 of the app context the fixtures were written on (an invented one).
pub(crate) const CTX: &str = "5264007d1b74023150556862d36e5d1a3277a43404d38d0c127c0b194736a5ad";

/// Write a `study_cards` row as `import-cards` does, without its checks: what an older binary's import of a
/// changed card leaves.
pub(crate) fn put_card(db: &DbInstance, doc: &str, card_json: &str) {
    ensure_card_schema(db).unwrap();
    let mut p = BTreeMap::new();
    p.insert(
        "rows".to_string(),
        DataValue::List(vec![DataValue::List(vec![
            DataValue::from(doc),
            DataValue::from(SCHEMA_VERSION),
            DataValue::from(card_json),
            DataValue::from(true),
            DataValue::from(1i64),
            DataValue::from(0i64),
            DataValue::from(0i64),
            DataValue::from(0i64),
            DataValue::from(0i64),
            DataValue::from("m"),
            DataValue::from(""),
            DataValue::from(""),
            DataValue::from(""),
            DataValue::from("r1"),
            DataValue::from(DERIVATION_VERSION),
        ])]),
    );
    db.run_script(
        "?[document_id, schema_version, card_json, complete, n_values, n_rejected, folds, n_results, n_anchors, model, \
         prompt_sha256, schema_sha256, vocab_sha256, run_id, derivation_version] <- $rows \
         :put study_cards { document_id => schema_version, card_json, complete, n_values, n_rejected, folds, n_results, \
         n_anchors, model, prompt_sha256, schema_sha256, vocab_sha256, run_id, derivation_version }",
        p,
        ScriptMutability::Mutable,
    )
    .unwrap();
}

/// A store with both fixture cards and no relevance row.
pub(crate) fn store() -> DbInstance {
    let db = DbInstance::new("mem", "", "").unwrap();
    put_card(&db, DOC_A, CARD_A);
    put_card(&db, DOC_B, CARD_B);
    db
}

pub(crate) fn file(text: &str) -> RelevanceFile {
    serde_json::from_str(text).unwrap()
}

/// The row the store keeps for a file: the file's `row`, then its `card_sha256`.
pub(crate) fn stored(f: &RelevanceFile) -> Option<OrderedRow> {
    let mut row = f.row.clone()?;
    row.0.push((
        "card_sha256".to_string(),
        Value::from(f.card_sha256.as_str()),
    ));
    Some(row)
}

pub(crate) fn import(db: &DbInstance, f: &RelevanceFile, ctx: &str) -> RelevanceImport {
    let doc = f.document_id.clone();
    import_relevance(db, None, f, Some(&doc), ctx).unwrap()
}

pub(crate) fn n_rows(db: &DbInstance) -> usize {
    db.run_script(
        "?[d] := *card_relevance{document_id: d}",
        Default::default(),
        ScriptMutability::Immutable,
    )
    .unwrap()
    .rows
    .len()
}

pub(crate) fn refused_alone(db: &DbInstance, f: &RelevanceFile, ctx: &str, needle: &str) {
    let s = import(db, f, ctx);
    let joined = s.refused.join("\n");
    assert!(joined.contains(needle), "missing {needle:?} in\n{joined}");
    assert_eq!(n_rows(db), 0, "a refused block wrote a row");
}

#[test]
fn the_columns_are_the_schema_and_the_fixtures_rows() {
    assert_eq!(
        ddl_columns(CARD_RELEVANCE_SCHEMA),
        RELEVANCE_COLUMNS.to_vec()
    );
    // The store's columns are the file row's, then card_sha256
    assert_eq!(
        RELEVANCE_COLUMNS[..10].to_vec(),
        RELEVANCE_ROW_COLUMNS.to_vec()
    );
    assert_eq!(RELEVANCE_COLUMNS[10], "card_sha256");
    for text in [FILE_A, FILE_B] {
        assert_eq!(
            file(text).row.unwrap().keys(),
            RELEVANCE_ROW_COLUMNS.to_vec()
        );
    }
    // the fixtures' card_sha256 is sha256 of the snapshot's card_json
    assert_eq!(file(FILE_A).card_sha256, sha256_hex(CARD_A.as_bytes()));
    assert_eq!(file(FILE_B).card_sha256, sha256_hex(CARD_B.as_bytes()));
}

#[test]
fn real_blocks_import_and_read_back_as_their_rows() {
    let db = store();
    for text in [FILE_A, FILE_B] {
        let f = file(text);
        let s = import(&db, &f, CTX);
        assert!(s.refused.is_empty(), "{:?}", s.refused);
        assert_eq!(s.replaced, None);
        assert_eq!(s.upgraded, None);
        assert_eq!(relevance_row(&db, &f.document_id).unwrap(), stored(&f));
    }
    assert_eq!(relevance_schema(&db).unwrap(), RelevanceSchema::Current);
    assert_eq!(n_rows(&db), 2);
    // export-snapshot's query for card_relevance, its values as export-snapshot writes them
    let cols = RELEVANCE_COLUMNS.join(", ");
    let out = db
        .run_script(
            &format!("?[{cols}] := *card_relevance{{{cols}}} :order document_id"),
            Default::default(),
            ScriptMutability::Immutable,
        )
        .unwrap();
    let exported: Vec<OrderedRow> = out
        .rows
        .iter()
        .map(|r| {
            OrderedRow(
                RELEVANCE_COLUMNS
                    .iter()
                    .zip(r.iter())
                    .map(|(c, v)| (c.to_string(), json_of(v)))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        exported,
        vec![
            stored(&file(FILE_A)).unwrap(),
            stored(&file(FILE_B)).unwrap()
        ]
    );
}

#[test]
fn a_reimport_replaces_the_row_and_says_so() {
    let db = store();
    let f = file(FILE_A);
    assert_eq!(import(&db, &f, CTX).replaced, None);
    let again = import(&db, &f, CTX);
    assert!(again.refused.is_empty());
    assert_eq!(again.replaced, stored(&f));
    let run = f.row.as_ref().unwrap().str("run_id").to_string();
    let earlier = again.replaced.unwrap();
    assert_eq!(
        (earlier.str("app_context_sha256"), earlier.str("run_id")),
        (CTX, run.as_str())
    );
    assert_eq!(earlier.str("card_sha256"), sha256_hex(CARD_A.as_bytes()));
    assert_eq!(n_rows(&db), 1);
    // a later run's block for the same card replaces the row's values
    let mut later = file(FILE_A);
    for (k, v) in later.row.as_mut().unwrap().0.iter_mut() {
        match k.as_str() {
            "note" => *v = Value::from("a later note"),
            "run_id" => *v = Value::from("relevance:later"),
            _ => {}
        }
    }
    assert!(import(&db, &later, CTX).replaced.is_some());
    assert_eq!(n_rows(&db), 1);
    let row = relevance_row(&db, DOC_A).unwrap().unwrap();
    assert_eq!(
        (row.str("note"), row.str("run_id")),
        ("a later note", "relevance:later")
    );
}

#[test]
fn row_keys_not_exactly_the_columns_are_refused() {
    let edit = |f: fn(&mut Vec<(String, Value)>)| {
        let mut x = file(FILE_A);
        f(&mut x.row.as_mut().unwrap().0);
        x
    };
    let missing = edit(|r| r.retain(|(k, _)| k != "note"));
    let extra = edit(|r| r.push(("card_sha256".into(), Value::from("x"))));
    let reordered = edit(|r| r.swap(2, 3));
    let twice = edit(|r| r.push(("transfer".into(), Value::from("no"))));
    for (f, needle) in [
        (missing, "missing [\"note\"]"),
        (extra, "not columns [\"card_sha256\"]"),
        (reordered, "the columns in another order"),
        (twice, "given twice [\"transfer\"]"),
    ] {
        let db = store();
        refused_alone(&db, &f, CTX, needle);
    }
    // the parser keeps a repeated key and the file's order (serde_json's map would keep one, maybe sorted)
    let r: OrderedRow = serde_json::from_str(r#"{"b":1,"a":2,"b":3}"#).unwrap();
    assert_eq!(r.keys(), vec!["b", "a", "b"]);
    let f: RelevanceFile = serde_json::from_str(&FILE_A.replacen(
        "\"transfer\": ",
        "\"transfer\": \"no\",\n  \"transfer\": ",
        1,
    ))
    .unwrap();
    refused_alone(&store(), &f, CTX, "given twice [\"transfer\"]");
}

#[test]
fn a_block_written_on_another_card_is_refused() {
    let db = DbInstance::new("mem", "", "").unwrap();
    // the store's card differs from the one the block was written on by one byte
    put_card(&db, DOC_A, &CARD_A.replacen("{", "{ ", 1));
    refused_alone(
        &db,
        &file(FILE_A),
        CTX,
        "the block was written on another card",
    );
}

/// A block must name its card; the store keeps the name beside the row.
#[test]
fn a_block_without_card_sha256_is_refused() {
    let db = store();
    let mut f = file(FILE_A);
    f.card_sha256 = String::new();
    refused_alone(&db, &f, CTX, "the file has no card_sha256");
    // the key absent from the file reads as empty and is refused the same way
    let line = format!(" \"card_sha256\": \"{}\",\n", sha256_hex(CARD_A.as_bytes()));
    assert!(FILE_A.contains(&line));
    let f = file(&FILE_A.replacen(&line, "", 1));
    assert_eq!(f.card_sha256, "");
    let s = import(&db, &f, CTX);
    let joined = s.refused.join("\n");
    assert!(joined.contains("the file has no card_sha256"), "{joined}");
    assert!(
        !joined.contains("written on another card"),
        "an absent sha is named once, as absent: {joined}"
    );
    assert_eq!(n_rows(&db), 0);
}

#[test]
fn a_block_of_another_app_context_is_refused() {
    let db = store();
    let other = "0".repeat(64);
    refused_alone(
        &db,
        &file(FILE_A),
        &other,
        "the block was written on another app context",
    );
}

#[test]
fn a_document_without_a_card_is_refused_and_nothing_is_created() {
    // a store with card relations but not this card
    let db = DbInstance::new("mem", "", "").unwrap();
    put_card(&db, DOC_B, CARD_B);
    refused_alone(&db, &file(FILE_A), CTX, "has no study card in this store");
    // a store that never had a card import: refused, and no relation created
    let empty = DbInstance::new("mem", "", "").unwrap();
    let s = import(&empty, &file(FILE_A), CTX);
    assert!(
        s.refused.join("\n").contains("has no study card"),
        "{:?}",
        s.refused
    );
    assert_eq!(
        missing_card_relations(&empty).unwrap(),
        crate::cards::CARD_RELATIONS.to_vec()
    );
}

#[test]
fn format_ids_and_types_are_checked() {
    let db = store();
    let mut f = file(FILE_A);
    f.format = "card-relevance-v0".into();
    refused_alone(&db, &f, CTX, "is not card-relevance-v1");
    let f = file(FILE_A);
    let s = import_relevance(&db, None, &f, Some(DOC_B), CTX).unwrap();
    assert!(s.refused.join("\n").contains("the file name says"));
    let mut f = file(FILE_A);
    for (k, v) in f.row.as_mut().unwrap().0.iter_mut() {
        match k.as_str() {
            "deflationary" => *v = Value::from("false"),
            "model" => *v = Value::Null,
            _ => {}
        }
    }
    let s = import(&db, &f, CTX);
    let joined = s.refused.join("\n");
    assert!(
        joined.contains("row.deflationary is a string, not a boolean"),
        "{joined}"
    );
    assert!(
        joined.contains("row.model is null, not a string"),
        "{joined}"
    );
    let mut f = file(FILE_A);
    for (k, v) in f.row.as_mut().unwrap().0.iter_mut() {
        match k.as_str() {
            "signals_json" => *v = Value::from("{}"),
            "document_id" => *v = Value::from(DOC_B),
            _ => {}
        }
    }
    let joined = import(&db, &f, CTX).refused.join("\n");
    assert!(
        joined.contains("row.signals_json is not a JSON array"),
        "{joined}"
    );
    assert!(joined.contains("is not the file's document_id"), "{joined}");
    let mut f = file(FILE_A);
    f.row = None;
    refused_alone(&db, &f, CTX, "the file has no row");
    assert_eq!(n_rows(&db), 0);
}

#[test]
fn dump_line_and_coverage_show_the_relevance_row() {
    let db = store();
    assert_eq!(relevance_dump_line(None), r#"{"card_relevance":null}"#);
    assert_eq!(relevance_row(&db, DOC_A).unwrap(), None);
    let c = coverage(&db, Some(DOC_A)).unwrap();
    assert_eq!((c.cards, c.relevance, c.relevance_missing), (1, 0, 1));
    // a document without a card is not "relevance missing"
    let c = coverage(&db, Some("doc-none")).unwrap();
    assert_eq!((c.missing, c.relevance, c.relevance_missing), (1, 0, 0));
    let f = file(FILE_A);
    assert!(import(&db, &f, CTX).refused.is_empty());
    let c = coverage(&db, Some(DOC_A)).unwrap();
    assert_eq!((c.cards, c.relevance, c.relevance_missing), (1, 1, 0));
    let c = coverage(&db, Some(DOC_B)).unwrap();
    assert_eq!((c.relevance, c.relevance_missing), (0, 1));
    // the dump line is labelled, holds the file's row (columns in order) and its app-context sha
    let line = relevance_dump_line(relevance_row(&db, DOC_A).unwrap().as_ref());
    assert!(
        line.starts_with(r#"{"card_relevance":{"document_id":"#),
        "{line}"
    );
    #[derive(Deserialize)]
    struct Dumped {
        card_relevance: OrderedRow,
    }
    let d: Dumped = serde_json::from_str(&line).unwrap();
    assert_eq!(Some(d.card_relevance.clone()), stored(&f));
    assert_eq!(d.card_relevance.str("app_context_sha256"), CTX);
    // The line ends with the sha of the card the row was written on
    assert_eq!(d.card_relevance.keys(), RELEVANCE_COLUMNS.to_vec());
    assert_eq!(
        d.card_relevance.str("card_sha256"),
        sha256_hex(CARD_A.as_bytes())
    );
}

#[test]
fn reads_never_create_card_relevance() {
    let db = DbInstance::new("mem", "", "").unwrap();
    assert_eq!(relevance_row(&db, DOC_A).unwrap(), None);
    assert!(relevance_card_shas(&db).unwrap().is_empty());
    assert_eq!(relevance_schema(&db).unwrap(), RelevanceSchema::Absent);
    assert_eq!(relevance_select(&db, "").unwrap(), None);
    assert_eq!(card_json_sha256(&db, DOC_A).unwrap(), None);
    assert_eq!(missing_card_relations(&db).unwrap().len(), 4);
}
