//! search ignores the soft hyphen and the zero-width characters; the stored text
//! keeps them. Exact searches run with a store size above the bounded scan fallback's cap, as
//! production's 7,857 chunks are, so only the FTS index and the folded pass can find a chunk.

use std::collections::HashMap;

use super::*;
use crate::retrieval::{RetrievalWeights, SearchMode, SearchResult, search_with_mode};
use crate::retrieval_exact::{ExactFallback, exact_search, score_exact_for_candidates};
use crate::retrieval_query::IGNORABLE;

const LARGE_STORE: usize = 5_000;

/// Zhu 2025's reference, as Springer prints its DOIs: a zero-width space after each
/// punctuation mark, so the FTS tokens are the plain DOI's.
const SPRINGER: &str = "Medical & Biological Engineering & Computing, 56(1), 1-10. \
    https://\u{200B}doi.\u{200B}org/\u{200B}10.\u{200B}1007/\u{200B}s11517-\u{200B}017-\u{200B}1685-\u{200B}z";

/// Elkhodiry 2026's reference: zero-width spaces inside the numbers split '1007' and 's10803'.
const INSIDE_NUMBERS: &str = "J Autism Dev Disord. 2021;51(8):2578–99. \
    https:/\u{200B}/doi.or\u{200B}g/10.10\u{200B}07/s\u{200B}10803-020-04731-w.";

/// A DOI broken across two lines at a zero-width space inside 'bbr': the stored text has the
/// line break as a space.
const LINE_BREAK: &str = "Behav Brain Res, 250, 1–8. https://\u{200B}doi.\u{200B}org/\u{200B}\
    10.\u{200B}1016/\u{200B}j.\u{200B}b\u{200B} br.\u{200B}2013.\u{200B}04.\u{200B}004";

/// Chunk ids of an exact search, best first.
fn exact_ids(db: &DbInstance, query: &str) -> Vec<String> {
    exact_search(db, query, 5, LARGE_STORE, ExactFallback::Strict)
        .unwrap()
        .into_iter()
        .map(|r| r.chunk_id)
        .collect()
}

fn stored_content(db: &DbInstance, chunk_id: &str) -> String {
    store::list_chunks_for_doc(db, &format!("doc-{chunk_id}")).unwrap()[0]
        .content
        .clone()
}

fn schema_db() -> DbInstance {
    let db = test_db();
    crate::schema::ensure_doc_schema(&db).unwrap();
    db
}

#[test]
#[serial_test::serial(docs_global_state)]
fn plain_doi_finds_zero_width_spaces_inside_its_numbers() {
    let db = schema_db();
    insert_test_chunk(&db, "chunk-inside", INSIDE_NUMBERS);
    insert_test_chunk(
        &db,
        "chunk-other-doi",
        "J Autism Dev Disord. 2020;50(1):1–9. https://doi.org/10.1007/s10803-019-01234-5.",
    );
    assert_eq!(
        exact_ids(&db, "10.1007/s10803-020-04731-w"),
        vec!["chunk-inside"]
    );
    assert_eq!(stored_content(&db, "chunk-inside"), INSIDE_NUMBERS);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn plain_doi_finds_springer_doi() {
    // the issue's own example; the FTS index already splits at the zero-width spaces here
    let db = schema_db();
    insert_test_chunk(&db, "chunk-springer", SPRINGER);
    assert_eq!(
        exact_ids(&db, "10.1007/s11517-017-1685-z"),
        vec!["chunk-springer"]
    );
    assert_eq!(stored_content(&db, "chunk-springer"), SPRINGER);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn plain_doi_finds_a_doi_split_across_a_line_break() {
    let db = schema_db();
    insert_test_chunk(&db, "chunk-line-break", LINE_BREAK);
    assert_eq!(
        exact_ids(&db, "10.1016/j.bbr.2013.04.004"),
        vec!["chunk-line-break"]
    );
}

#[test]
#[serial_test::serial(docs_global_state)]
fn each_ignorable_character_alone_is_ignored() {
    for c in IGNORABLE {
        let db = schema_db();
        let content = format!("A gaze esti{c}mation benchmark for webcams.");
        insert_test_chunk(&db, "chunk-one-char", &content);
        insert_test_chunk(&db, "chunk-plain", "An unrelated benchmark for webcams.");
        assert_eq!(
            exact_ids(&db, "gaze estimation benchmark"),
            vec!["chunk-one-char"],
            "U+{:04X}",
            c as u32
        );
        assert_eq!(stored_content(&db, "chunk-one-char"), content);
    }
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_query_holding_a_zero_width_space_matches_without_it() {
    let db = schema_db();
    insert_test_chunk(&db, "chunk-springer", SPRINGER);
    let results = search_with_mode(
        &db,
        "10.10\u{200B}07/s11517-017-1685-z",
        5,
        SearchMode::Exact,
        RetrievalWeights::default(),
    )
    .unwrap();
    assert_eq!(results.results.len(), 1);
    assert_eq!(results.results[0].chunk_id, "chunk-springer");
    assert_eq!(
        results.query, "10.10\u{200B}07/s11517-017-1685-z",
        "reported as typed"
    );
}

fn ranked(db: &DbInstance, query: &str) -> Vec<(String, String)> {
    exact_search(db, query, 5, LARGE_STORE, ExactFallback::Strict)
        .unwrap()
        .into_iter()
        .map(|r| (r.chunk_id, format!("{:.6}", r.exact_score)))
        .collect()
}

#[test]
#[serial_test::serial(docs_global_state)]
fn rows_without_ignorable_characters_keep_their_results() {
    let db = schema_db();
    // twice the term frequency, so the two hits never tie
    insert_test_chunk(
        &db,
        "chunk-hit",
        "The blue falcon protocol; again, the blue falcon protocol.",
    );
    insert_test_chunk(&db, "chunk-near", "A blue falcon and a protocol, apart.");
    let before = ranked(&db, "blue falcon protocol");
    assert_eq!(before.len(), 2);
    // a chunk with zero-width spaces that does not hold the query changes nothing
    insert_test_chunk(
        &db,
        "chunk-zw",
        "https://\u{200B}osf.\u{200B}io/\u{200B}ykd25",
    );
    assert_eq!(ranked(&db, "blue falcon protocol"), before);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_zero_width_space_where_the_index_splits_anyway_changes_nothing() {
    // The index reads '8_44' as '8' and '44', with or without a zero-width space after the '_'
    // (found on the production copy: a Springer chapter DOI '…-8_\u{200B}44'), so the two stores
    // rank and score alike.
    let with_plain = |second: &str| {
        let db = schema_db();
        insert_test_chunk(
            &db,
            "chunk-twice",
            "Chapter 8_44 of the book; chapter 8_44 of the book again.",
        );
        insert_test_chunk(&db, "chunk-once", second);
        ranked(&db, "chapter 8_44 book")
    };
    let plain = with_plain("Chapter 8_44 of the book, see the notes.");
    assert_eq!(plain.len(), 2);
    assert_eq!(
        with_plain("Chapter 8_\u{200B}44 of the book, see the notes."),
        plain
    );
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_chunk_the_fts_already_matches_is_not_added_twice() {
    let db = schema_db();
    insert_test_chunk(
        &db,
        "chunk-zw-plain-match",
        "Blue falcon protocol notes at https://\u{200B}osf.\u{200B}io/\u{200B}abc12",
    );
    let ids: Vec<String> = ranked(&db, "blue falcon protocol")
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, vec!["chunk-zw-plain-match"]);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn hybrid_rescoring_reads_the_folded_text() {
    let mut candidates = HashMap::new();
    candidates.insert(
        "chunk-inside".to_string(),
        SearchResult {
            chunk_id: "chunk-inside".into(),
            document_id: "doc-chunk-inside".into(),
            content: INSIDE_NUMBERS.into(),
            page_start: 1,
            page_end: 1,
            distance: 0.5,
            score: 0.0,
            exact_score: 0.0,
            semantic_score: 0.4,
        },
    );
    score_exact_for_candidates("10.1007/s10803-020-04731-w", &mut candidates);
    assert!(candidates["chunk-inside"].exact_score > 0.5);
    assert_eq!(candidates["chunk-inside"].content, INSIDE_NUMBERS);
}
