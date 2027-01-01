//! `import-cards` drops a document's `card_relevance` row when it writes a card of other bytes and
//! keeps it for the same bytes; `clear-cards` drops it with the card, so it leaves no orphan. The
//! bundle is `cards_tests.rs`' doc-1 card; the relevance block is the `cards_relevance` fixture
//! moved onto doc-1 and its card.

use super::*;
use crate::cards::tests::{bundle, pa, texts};
use crate::cards::{coverage, dump_document};
use crate::cards_relevance::tests::{CTX, FILE_A, file};
use crate::cards_relevance::{RelevanceFile, import_relevance, relevance_card_shas, relevance_row};

const DOC: &str = "doc-1";

fn card_bundle(card: serde_json::Value) -> Bundle {
    let mut b = bundle(
        vec![pa("results[R1]", "a high error of 1.92 ± 0.20 cm")],
        vec![],
    );
    b.card = card;
    b
}

fn first() -> Bundle {
    card_bundle(serde_json::json!({"schema": "studycard-v1", "document_id": DOC}))
}

/// The same card after a correction pass: one more key, so other bytes.
fn changed() -> Bundle {
    card_bundle(
        serde_json::json!({"schema": "studycard-v1", "document_id": DOC, "note": "corrected"}),
    )
}

/// The `cards_relevance` fixture block, moved onto doc-1 and written on `b`'s card.
fn block_for(b: &Bundle) -> RelevanceFile {
    let mut f = file(FILE_A);
    f.document_id = DOC.to_string();
    for (k, v) in f.row.as_mut().unwrap().0.iter_mut() {
        if k.as_str() == "document_id" {
            *v = serde_json::Value::from(DOC);
        }
    }
    f.card_sha256 = sha256_hex(b.card.to_string().as_bytes());
    f
}

fn imported(db: &DbInstance, b: &Bundle) -> ImportStats {
    let s = import_bundle(db, None, b, &texts()).unwrap();
    assert!(s.refused.is_empty(), "{:?}", s.refused);
    s
}

fn with_relevance(db: &DbInstance, b: &Bundle) {
    let s = import_relevance(db, None, &block_for(b), Some(DOC), CTX).unwrap();
    assert!(s.refused.is_empty(), "{:?}", s.refused);
}

/// (current, stale, orphan, missing) of `card-coverage --doc doc-1`.
fn counts(db: &DbInstance) -> (usize, usize, usize, usize) {
    let c = coverage(db, Some(DOC)).unwrap();
    (
        c.relevance,
        c.relevance_stale,
        c.relevance_orphan,
        c.relevance_missing,
    )
}

/// What an older store's clear-cards did: the card gone, the relevance row kept.
fn rm_card_only(db: &DbInstance) {
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(DOC));
    db.run_script(
        "?[document_id] := *study_cards{document_id}, document_id = $did :rm study_cards {document_id}",
        p,
        ScriptMutability::Mutable,
    )
    .unwrap();
}

#[test]
fn import_cards_drops_the_row_of_a_changed_card_and_keeps_it_for_the_same_bytes() {
    let db = DbInstance::new("mem", "", "").unwrap();
    let b = first();
    assert_eq!(imported(&db, &b).relevance_dropped, 0);
    with_relevance(&db, &b);
    assert_eq!(counts(&db), (1, 0, 0, 0));
    // the same card again: its card_json is byte-identical, so the row stays, current
    let s = imported(&db, &b);
    assert_eq!((s.removed_before, s.relevance_dropped), (1, 0));
    assert!(relevance_row(&db, DOC).unwrap().is_some());
    assert_eq!(counts(&db), (1, 0, 0, 0));
    // a changed card: the row written on the earlier card goes; the card is missing its row, never stale
    let s = imported(&db, &changed());
    assert_eq!((s.removed_before, s.relevance_dropped), (1, 1));
    assert_eq!(relevance_row(&db, DOC).unwrap(), None);
    assert_eq!(counts(&db), (0, 0, 0, 1));
    // a block written on the new card makes it current again
    with_relevance(&db, &changed());
    assert_eq!(counts(&db), (1, 0, 0, 0));
}

#[test]
fn clear_cards_drops_the_row_and_leaves_no_orphan() {
    let db = DbInstance::new("mem", "", "").unwrap();
    let b = first();
    imported(&db, &b);
    with_relevance(&db, &b);
    assert_eq!(
        clear_document(&db, None, DOC).unwrap(),
        Cleared {
            cards: 1,
            relevance: 1
        }
    );
    assert_eq!(counts(&db), (0, 0, 0, 0));
    assert!(relevance_card_shas(&db).unwrap().is_empty());
    let c = coverage(&db, Some(DOC)).unwrap();
    assert_eq!((c.cards, c.missing), (0, 1));
    assert_eq!(clear_document(&db, None, DOC).unwrap(), Cleared::default());
}

#[test]
fn an_orphan_of_an_older_store_is_counted_kept_by_its_sha_or_cleared() {
    let db = DbInstance::new("mem", "", "").unwrap();
    let b = first();
    imported(&db, &b);
    with_relevance(&db, &b);
    rm_card_only(&db);
    assert_eq!(counts(&db), (0, 0, 1, 0));
    // no stored card to compare: the import keeps the row, which names this card, so it is current
    assert_eq!(imported(&db, &b).relevance_dropped, 0);
    assert_eq!(counts(&db), (1, 0, 0, 0));
    // an orphan written on another card than the one imported is kept and reads stale
    rm_card_only(&db);
    assert_eq!(imported(&db, &changed()).relevance_dropped, 0);
    assert_eq!(counts(&db), (0, 1, 0, 0));
    // clear-cards drops an orphan's row on its own
    rm_card_only(&db);
    assert_eq!(
        clear_document(&db, None, DOC).unwrap(),
        Cleared {
            cards: 0,
            relevance: 1
        }
    );
    assert_eq!(counts(&db), (0, 0, 0, 0));
}

#[test]
fn a_store_without_card_relevance_still_dumps_and_clears_its_cards() {
    // a store with cards and no card_relevance (v1.12 and older): once card_relevance was one of
    // the card relations, dump-cards and clear-cards answered "no study card" there
    let db = DbInstance::new("mem", "", "").unwrap();
    imported(&db, &first());
    db.run_script(
        "::remove card_relevance",
        Default::default(),
        ScriptMutability::Mutable,
    )
    .unwrap();
    assert_eq!(missing_card_relations(&db).unwrap(), vec!["card_relevance"]);
    assert!(dump_document(&db, DOC).unwrap().0.is_some());
    assert_eq!(counts(&db), (0, 0, 0, 1));
    assert_eq!(
        clear_document(&db, None, DOC).unwrap(),
        Cleared {
            cards: 1,
            relevance: 0
        }
    );
    assert_eq!(
        missing_card_relations(&db).unwrap(),
        vec!["card_relevance"],
        "clearing created schema"
    );
}
