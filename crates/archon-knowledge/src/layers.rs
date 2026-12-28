//! Remove one document's derived layers: its `doc_paragraphs`, `doc_elements`, `doc_element_parts`,
//! `doc_chunk_block_sizes` and `doc_figure_placements` rows (`corpus-index clear-layers`).
//!
//! Retiring an ingested document (for example a page proof superseded by the published chapter) takes four commands:
//! `clear-cards` and `clear-annotations` (the card relations, the annotation rows and their concept edges), this one,
//! then `docs delete` (the source, chunks, pages, vectors, block sizes, and the placements row). `docs delete` does not
//! reach the first three relations, and once it has run `build-paragraphs` / `build-elements` refuse the id ("document not found"), so the
//! rows would stay behind and `export-snapshot` would fail on them ("does not re-slice its chunk").
//!
//! `doc_chunk_block_sizes` has no `document_id`; its rows are the ones whose `chunk_id` starts with
//! `chunk-<document_id>-`, the chunk ids every ingest writes, so they are found whether or not the chunks still exist.
use std::collections::BTreeMap;
use std::path::Path;

use cozo::{DataValue, DbInstance};

use crate::cards_import::run_guarded;
use crate::elements::ensure_elements_schema;
use crate::errors::KnowledgeError;
use crate::paragraphs_store::ensure_paragraph_schema;

type Result<T> = std::result::Result<T, KnowledgeError>;

/// Rows of one document in each of the five relations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerCounts {
    pub paragraphs: usize,
    pub elements: usize,
    pub element_parts: usize,
    pub block_sizes: usize,
    /// The native ingest's one `doc_figure_placements` row (0 or 1).
    pub figure_placements: usize,
}

impl LayerCounts {
    pub fn total(&self) -> usize {
        self.paragraphs
            + self.elements
            + self.element_parts
            + self.block_sizes
            + self.figure_placements
    }
}

const SELECT: [(&str, &str); 5] = [
    (
        "?[para_id] := *doc_paragraphs{para_id, document_id}, document_id = $did",
        ":rm doc_paragraphs { para_id }",
    ),
    (
        "?[element_id] := *doc_elements{element_id, document_id}, document_id = $did",
        ":rm doc_elements { element_id }",
    ),
    (
        "?[element_id, part, ord] := *doc_element_parts{element_id, part, ord, document_id}, document_id = $did",
        ":rm doc_element_parts { element_id, part, ord }",
    ),
    (
        "?[chunk_id, block_idx] := *doc_chunk_block_sizes{chunk_id, block_idx}, starts_with(chunk_id, $prefix)",
        ":rm doc_chunk_block_sizes { chunk_id, block_idx }",
    ),
    (
        "?[document_id] := *doc_figure_placements{document_id}, document_id = $did",
        ":rm doc_figure_placements { document_id }",
    ),
];

fn ensure(db: &DbInstance) -> Result<()> {
    archon_docs::schema::ensure_doc_schema(db)
        .map_err(|e| KnowledgeError::Schema(e.to_string()))?;
    // created on first use by the native ingest; a store made before it has none
    archon_docs::pdf_native_source::ensure_figure_placements(db)
        .map_err(|e| KnowledgeError::Schema(e.to_string()))?;
    ensure_paragraph_schema(db)?;
    ensure_elements_schema(db)
}

fn params(document_id: &str) -> BTreeMap<String, DataValue> {
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(document_id));
    p.insert(
        "prefix".to_string(),
        DataValue::from(format!("chunk-{document_id}-").as_str()),
    );
    p
}

/// How many rows of `document_id` each relation holds.
pub fn count_document(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
) -> Result<LayerCounts> {
    ensure(db)?;
    let p = params(document_id);
    let mut n = [0usize; 5];
    for (i, (select, _)) in SELECT.iter().enumerate() {
        n[i] = run_guarded(db, db_path, select, p.clone(), "count document layers")?
            .rows
            .len();
    }
    Ok(LayerCounts {
        paragraphs: n[0],
        elements: n[1],
        element_parts: n[2],
        block_sizes: n[3],
        figure_placements: n[4],
    })
}

/// Remove `document_id`'s rows from the five relations; returns what was there. Nothing is removed (and the counts are
/// all zero) when the document has no row in any of them; the caller refuses that. Every other document's rows are
/// untouched: each `:rm` names only keys selected by this document's id or chunk-id prefix.
pub fn clear_document(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
) -> Result<LayerCounts> {
    let before = count_document(db, db_path, document_id)?;
    if before.total() == 0 {
        return Ok(before);
    }
    let p = params(document_id);
    for (select, rm) in SELECT {
        run_guarded(
            db,
            db_path,
            &format!("{select} {rm}"),
            p.clone(),
            "clear document layers",
        )?;
    }
    let after = count_document(db, db_path, document_id)?;
    if after.total() != 0 {
        return Err(KnowledgeError::Store(format!(
            "clear-layers {document_id}: rows left after the removal: {after:?}"
        )));
    }
    Ok(before)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cozo::ScriptMutability;

    fn put(db: &DbInstance, script: &str) {
        db.run_script(script, Default::default(), ScriptMutability::Mutable)
            .unwrap();
    }

    fn store() -> DbInstance {
        let db = DbInstance::new("mem", "", "").unwrap();
        ensure(&db).unwrap();
        for d in ["doc-a", "doc-b"] {
            put(
                &db,
                &format!(
                    "?[para_id, document_id, chunk_id, block_idx, page, page_printed, ordinal, role, section_path, byte_start, \
                 byte_end, text_sha256, bbox_json, word_count, derivation_version] <- [[\"para-{d}-1\", \"{d}\", \"chunk-{d}-0\", \
                 0, 1, \"1\", 0, \"body\", \"\", 0, 10, \"x\", \"[]\", 2, \"v\"], [\"para-{d}-2\", \"{d}\", \"chunk-{d}-1\", 1, 1, \
                 \"1\", 1, \"body\", \"\", 0, 10, \"y\", \"[]\", 2, \"v\"]] :put doc_paragraphs {{para_id => document_id, chunk_id, \
                 block_idx, page, page_printed, ordinal, role, section_path, byte_start, byte_end, text_sha256, bbox_json, \
                 word_count, derivation_version}}"
                ),
            );
            put(
                &db,
                &format!(
                    "?[element_id, part, ord, para_id, document_id] <- [[\"el-{d}\", \"caption\", 0, \"para-{d}-1\", \"{d}\"]] \
                 :put doc_element_parts {{element_id, part, ord => para_id, document_id}}"
                ),
            );
            put(
                &db,
                &format!(
                    "?[chunk_id, block_idx, font_size, lines, source] <- [[\"chunk-{d}-0\", 0, 9.5, 1, \"t\"], [\"chunk-{d}-1\", 3, \
                 10.0, 2, \"t\"]] :put doc_chunk_block_sizes {{chunk_id, block_idx => font_size, lines, source}}"
                ),
            );
        }
        db
    }

    fn element(db: &DbInstance, d: &str) {
        put(
            db,
            &format!(
                "?[element_id, document_id, kind, page, bbox_json, chunk_id, block_idx, text_sha256, caption_para_id, \
             owner_para_id, caption_text, source, derivation_version] <- [[\"el-{d}\", \"{d}\", \"table\", 1, \"[]\", \
             \"chunk-{d}-0\", 0, \"z\", \"para-{d}-1\", \"para-{d}-1\", \"Table 1\", \"block\", \"elements-v2\"]] \
             :put doc_elements {{element_id => document_id, kind, page, bbox_json, chunk_id, block_idx, text_sha256, \
             caption_para_id, owner_para_id, caption_text, source, derivation_version}}"
            ),
        );
    }

    #[test]
    fn clears_one_document_and_leaves_the_other_untouched() {
        let db = store();
        element(&db, "doc-a");
        element(&db, "doc-b");
        let b_before = count_document(&db, None, "doc-b").unwrap();
        let got = clear_document(&db, None, "doc-a").unwrap();
        assert_eq!(
            got,
            LayerCounts {
                paragraphs: 2,
                elements: 1,
                element_parts: 1,
                block_sizes: 2,
                figure_placements: 0
            }
        );
        assert_eq!(count_document(&db, None, "doc-a").unwrap().total(), 0);
        assert_eq!(count_document(&db, None, "doc-b").unwrap(), b_before);
        assert_eq!(
            b_before,
            LayerCounts {
                paragraphs: 2,
                elements: 1,
                element_parts: 1,
                block_sizes: 2,
                figure_placements: 0
            }
        );
    }

    #[test]
    fn an_unknown_document_removes_nothing_and_reports_zero() {
        let db = store();
        let got = clear_document(&db, None, "doc-unknown").unwrap();
        assert_eq!(got.total(), 0);
        assert_eq!(count_document(&db, None, "doc-a").unwrap().paragraphs, 2);
    }

    fn placement(db: &DbInstance, d: &str) {
        archon_docs::pdf_native_source::ensure_figure_placements(db).unwrap();
        put(
            db,
            &format!(
                "?[document_id, placements, kept, skipped, source] <- [[\"{d}\", \"[]\", 0, 0, \"sidecar\"]] \
                 :put doc_figure_placements {{document_id => placements, kept, skipped, source}}"
            ),
        );
    }

    fn placement_ids(db: &DbInstance) -> Vec<String> {
        db.run_script(
            "?[d] := *doc_figure_placements{document_id: d}",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .unwrap()
        .rows
        .iter()
        .map(|r| r[0].get_str().unwrap().to_string())
        .collect()
    }

    #[test]
    fn clears_the_documents_figure_placements_row_and_no_other() {
        // the native ingest's one placements row per document goes with the other layers
        let db = store();
        placement(&db, "doc-a");
        placement(&db, "doc-b");
        clear_document(&db, None, "doc-a").unwrap();
        assert_eq!(placement_ids(&db), vec!["doc-b".to_string()]);
    }

    #[test]
    fn a_document_with_only_a_placements_row_is_cleared() {
        // a placements row alone is something to clear, not "nothing to clear"
        let db = DbInstance::new("mem", "", "").unwrap();
        placement(&db, "doc-a");
        let got = clear_document(&db, None, "doc-a").unwrap();
        assert_eq!(got.total(), 1, "{got:?}");
        assert!(placement_ids(&db).is_empty());
    }

    #[test]
    fn a_document_without_a_placements_row_clears_its_other_layers() {
        // a tsv or pre-placements document has no placements row; that is not an error
        let db = store();
        placement(&db, "doc-b");
        let got = clear_document(&db, None, "doc-a").unwrap();
        assert_eq!(got.paragraphs, 2);
        assert_eq!(placement_ids(&db), vec!["doc-b".to_string()]);
    }

    #[test]
    fn a_chunk_prefix_of_another_document_is_not_matched() {
        // "doc-a" must not take the block sizes of a document whose id merely starts with "doc-a"
        let db = store();
        put(
            &db,
            "?[chunk_id, block_idx, font_size, lines, source] <- [[\"chunk-doc-ab-0\", 0, 9.0, 1, \"t\"]] \
                   :put doc_chunk_block_sizes {chunk_id, block_idx => font_size, lines, source}",
        );
        clear_document(&db, None, "doc-a").unwrap();
        let left = db
            .run_script(
                "?[c] := *doc_chunk_block_sizes{chunk_id: c}, c = \"chunk-doc-ab-0\"",
                Default::default(),
                ScriptMutability::Immutable,
            )
            .unwrap();
        assert_eq!(left.rows.len(), 1);
    }
}
