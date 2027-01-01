//! `dump-blocks` on a fixture store: every block row carries `font_size`, `size_lines` and
//! `size_source` from `doc_chunk_block_sizes`.
use cozo::{DbInstance, ScriptMutability};
use serde_json::{Value, json};

use super::block_dump;

fn put(db: &DbInstance, script: &str) {
    db.run_script(script, Default::default(), ScriptMutability::Mutable)
        .unwrap();
}

/// Two documents. `doc-a`: chunk 0 holds blocks 0 (sized, 3 lines) and 1 (a size row with no
/// readable size: `lines = 0`), chunk 1 holds block 0 (no size row). `doc-b`: one sized block.
fn store() -> DbInstance {
    let db = DbInstance::new("mem", "", "").unwrap();
    archon_docs::schema::ensure_doc_schema(&db).unwrap();
    put(
        &db,
        "?[chunk_id, document_id, artifact_id, chunk_index, page_start, page_end, content, content_hash] <- [\
         ['chunk-doc-a-0', 'doc-a', 'art-a', 0, 1, 1, 'Heading One body text', 'h0'], \
         ['chunk-doc-a-1', 'doc-a', 'art-a', 1, 2, 2, 'More text', 'h1'], \
         ['chunk-doc-b-0', 'doc-b', 'art-b', 0, 1, 1, 'Other', 'h2']] \
         :put doc_chunks {chunk_id => document_id, artifact_id, chunk_index, page_start, page_end, content, content_hash}",
    );
    put(
        &db,
        "?[chunk_id, block_idx, char_start, char_end, page, x0, y0, x1, y1, block_type, text_hash] <- [\
         ['chunk-doc-a-0', 0, 0, 11, 1, 72.0, 70.0, 300.0, 90.0, 'SectionHeader', 'a'], \
         ['chunk-doc-a-0', 1, 12, 21, 1, 72.0, 100.0, 300.0, 120.0, 'Text', 'b'], \
         ['chunk-doc-a-1', 0, 0, 9, 2, 72.0, 70.0, 300.0, 90.0, 'Text', 'c'], \
         ['chunk-doc-b-0', 0, 0, 5, 1, 72.0, 70.0, 300.0, 90.0, 'Text', 'd']] \
         :put doc_chunk_blocks {chunk_id, block_idx => char_start, char_end, page, x0, y0, x1, y1, block_type, text_hash}",
    );
    put(
        &db,
        "?[chunk_id, block_idx, font_size, lines, source] <- [\
         ['chunk-doc-a-0', 0, 18.0, 3, 'sidecar'], \
         ['chunk-doc-a-0', 1, 0.0, 0, 'sidecar'], \
         ['chunk-doc-b-0', 0, 9.5, 1, 'import']] \
         :put doc_chunk_block_sizes {chunk_id, block_idx => font_size, lines, source}",
    );
    db
}

fn block<'a>(lines: &'a [Value], chunk: &str, idx: i64) -> &'a Value {
    lines
        .iter()
        .find(|l| l["kind"] == "block" && l["chunk_id"] == chunk && l["block_idx"] == idx)
        .unwrap_or_else(|| panic!("no block {chunk}/{idx} in {lines:?}"))
}

#[test]
fn corpus_index_dump_blocks_shows_a_blocks_size_row() {
    let dump = block_dump(&store(), "doc-a").unwrap();
    let b = block(&dump.lines, "chunk-doc-a-0", 0);
    assert_eq!(b.get("font_size"), Some(&json!(18.0)), "{b}");
    assert_eq!(b.get("size_lines"), Some(&json!(3)), "{b}");
    assert_eq!(b.get("size_source"), Some(&json!("sidecar")), "{b}");
}

#[test]
fn corpus_index_dump_blocks_gives_null_sizes_to_a_block_without_a_size_row() {
    let dump = block_dump(&store(), "doc-a").unwrap();
    let b = block(&dump.lines, "chunk-doc-a-1", 0);
    for key in ["font_size", "size_lines", "size_source"] {
        assert_eq!(b.get(key), Some(&Value::Null), "{key} in {b}");
    }
}

#[test]
fn corpus_index_dump_blocks_gives_a_null_font_size_to_a_row_with_no_measured_line() {
    // `lines = 0` is the sidecar's null size (stored as 0.0); 0.0 is never shown as a size
    let dump = block_dump(&store(), "doc-a").unwrap();
    let b = block(&dump.lines, "chunk-doc-a-0", 1);
    assert_eq!(b.get("font_size"), Some(&Value::Null), "{b}");
    assert_eq!(b.get("size_lines"), Some(&json!(0)), "{b}");
    assert_eq!(b.get("size_source"), Some(&json!("sidecar")), "{b}");
}

#[test]
fn corpus_index_dump_blocks_reads_only_the_documents_own_blocks_and_sizes() {
    let dump = block_dump(&store(), "doc-a").unwrap();
    assert_eq!(dump.blocks, 3);
    assert!(
        dump.lines
            .iter()
            .all(|l| l["chunk_id"].as_str().unwrap().starts_with("chunk-doc-a-")),
        "{:?}",
        dump.lines
    );
    let other = block_dump(&store(), "doc-b").unwrap();
    let b = block(&other.lines, "chunk-doc-b-0", 0);
    assert_eq!(b.get("font_size"), Some(&json!(9.5)), "{b}");
    assert_eq!(b.get("size_source"), Some(&json!("import")), "{b}");
}

#[test]
fn corpus_index_dump_blocks_refuses_a_document_without_blocks() {
    let err = block_dump(&store(), "doc-unknown").err().unwrap();
    assert!(err.to_string().contains("no block rows"), "{err}");
}

#[test]
fn corpus_index_dump_blocks_knows_a_document_without_any_font_size() {
    // `doc-a` has size rows; a document read by an engine that records none has not one.
    let db = store();
    assert!(block_dump(&db, "doc-a").unwrap().sized);
    put(
        &db,
        "?[chunk_id, block_idx] := *doc_chunk_block_sizes{chunk_id, block_idx}, \
         chunk_id = 'chunk-doc-b-0' :rm doc_chunk_block_sizes {chunk_id, block_idx}",
    );
    assert!(!block_dump(&db, "doc-b").unwrap().sized);
}
