//! Paragraph layer: one content-addressed row per body-text block.
//!
//! A paragraph is a `Text` / `ListItem` / `Caption` block of the native extraction
//! (`doc_chunk_blocks`). Its identity is content-addressed and chained to the document:
//!
//! ```text
//! text_sha256 = sha256(chunk.content[byte_start..byte_end])     (== block text_hash)
//! para_id     = "para-" + sha256(doc_sha256 ‖ page ‖ ordinal_on_page ‖ text_sha256)[..32]
//! ```
//!
//! so any consumer can verify a paragraph from the store alone. The builder is
//! deterministic and idempotent: rebuilding a document deletes its rows and writes the same
//! set again; `ParagraphBuildStats::changed` reports whether the id set moved.
//! `role` and `section_path` are first-pass values here; the section passes refine them.
//!
//! The `doc_paragraphs` relation — its schema, `build_document` and the reads — is in `paragraphs_store`,
//! re-exported here.

use std::collections::BTreeMap;

use archon_docs::models::DocumentStatus;
use archon_docs::store;
use cozo::DbInstance;
use sha2::{Digest, Sha256};

use crate::errors::KnowledgeError;
use crate::paragraphs_sections as roles;

pub use crate::paragraphs_store::{
    PARAGRAPHS_SCHEMA, ParagraphBuildStats, build_document, count_rows, ensure_paragraph_schema,
    existing_ids, ingested_document_ids, list_document,
};

pub const DERIVATION_VERSION: &str = "paragraphs-v3"; // v3: caption descriptions, table-note

type Result<T> = std::result::Result<T, KnowledgeError>;

#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphRow {
    pub para_id: String,
    pub document_id: String,
    pub chunk_id: String,
    pub block_idx: u32,
    pub page: u32,
    pub page_printed: String,
    pub ordinal: u32,
    pub byte_start: usize,
    pub byte_end: usize,
    pub text_sha256: String,
    pub bbox_json: String,
    pub role: String,
    pub section_path: String,
    pub word_count: u32,
    pub derivation_version: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The content address of one paragraph (see module doc).
pub fn paragraph_id(doc_sha256: &str, page: u32, ordinal: u32, text_sha256: &str) -> String {
    let material = format!("{doc_sha256}\u{1f}{page}\u{1f}{ordinal}\u{1f}{text_sha256}");
    format!("para-{}", &sha256_hex(material.as_bytes())[..32])
}

/// First-pass role from the block type and the text; the section passes refine it with
/// position and section context.
pub fn first_pass_role(block_type: &str, text: &str) -> Option<&'static str> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    match block_type {
        "Text" => {
            if t.chars().all(|c| c.is_ascii_digit()) && t.len() <= 4 {
                Some("folio")
            } else {
                Some("body")
            }
        }
        "ListItem" => Some("list"),
        "Caption" => Some("caption"),
        "Equation" => Some("equation"), // display equation as LaTeX
        "Footnote" => Some("footnote"),
        "FrontMatter" => Some("front-matter"), // first-page publisher boilerplate
        "ReferenceCont" => Some("reference-cont"), // a reference entry's tail after a break
        "Abstract" => Some("abstract"), // an unlabelled abstract the sidecar told apart by its face
        "FigureText" => Some("figure-text"), // text inside a figure, not prose
        "TableText" => Some("table-text"), // text of a table the extraction did not take
        bt if roles::run_in_heading(bt).is_some() => Some("body"), // a run-in heading's paragraph
        _ => None, // SectionHeader, Heading<n> → section_path; Table → elements
    }
}

/// Validates that a block's `text_hash` is non-empty.  `compute_rows` calls this after
/// Table and content-less blocks have already been skipped (they reach `continue` before
/// this check, as they do today).  An empty hash means the block was written without a
/// verifiable sha256; the caller must stop rather than silently accept the row.
///
/// Every `doc_chunk_blocks` row must carry a `text_sha256` recomputable
/// from the stored bytes.
fn validate_block_text_hash(chunk_id: &str, block_idx: u32, text_hash: &str) -> Result<()> {
    if text_hash.is_empty() {
        return Err(KnowledgeError::Store(format!(
            "block {chunk_id}#{block_idx} has an empty text_hash \
             (requirement: every block row must carry a verifiable sha256)"
        )));
    }
    Ok(())
}

/// Compute the paragraph rows for one Ingested document from the block layer. Pure over
/// the store's rows; errors when a block's span does not re-slice or its hash disagrees
/// with the stored `text_hash` (a corrupt block layer must stop the build, not be skipped).
/// A block is a paragraph only if it holds at least one letter or digit. Whitespace-only
/// blocks, C0 control separators the extractor leaves behind (`\x1c`, `\x1f \x1e`) and
/// lone symbols in the margin (`•`, `✓`, `|`) are skipped and counted: nothing in
/// them can be quoted, located or annotated.
pub fn has_content(text: &str) -> bool {
    use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};
    // General categories, not `is_alphanumeric`: Rust counts some combining marks (Syriac
    // U+073C, Indic U+08E6) as Alphabetic, and a lone mark is not a letter.
    text.chars().any(|c| {
        matches!(
            c.general_category_group(),
            GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number
        )
    })
}

/// Character-weighted median of (font_size, chars) pairs; 0.0 when there is nothing to weigh.
pub fn body_font_size(pairs: impl Iterator<Item = (f32, usize)>) -> f32 {
    let mut v: Vec<(f32, usize)> = pairs.collect();
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let total: usize = v.iter().map(|p| p.1).sum();
    let mut acc = 0usize;
    for (s, w) in &v {
        acc += *w;
        if acc * 2 >= total {
            return *s;
        }
    }
    v.last().map(|p| p.0).unwrap_or(0.0)
}

/// How many of a document's stored blocks have a measured font size: `(sized, without)`. A block
/// with no `doc_chunk_block_sizes` row, or one with `lines = 0` (the sidecar's null size), is
/// without one: the heading rule reads it as body size (never demoted). The `build-paragraphs` report.
pub fn block_size_coverage(db: &DbInstance, document_id: &str) -> Result<(usize, usize)> {
    let store_err = |e: anyhow::Error| KnowledgeError::Store(e.to_string());
    let blocks = store::list_chunk_blocks_for_doc(db, document_id).map_err(store_err)?;
    let sizes = store::list_block_sizes_for_doc(db, document_id).map_err(store_err)?;
    let (mut sized, mut without) = (0, 0);
    for b in blocks.values().flatten() {
        match sizes.get(&(b.chunk_id.clone(), b.block_idx)) {
            Some((_, lines)) if *lines > 0 => sized += 1,
            _ => without += 1,
        }
    }
    Ok((sized, without))
}

pub fn compute_rows(
    db: &DbInstance,
    document_id: &str,
) -> Result<(Vec<ParagraphRow>, usize, usize)> {
    let source = store::get_doc_source(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?
        .ok_or_else(|| KnowledgeError::Store(format!("document not found: {document_id}")))?;
    if source.status != DocumentStatus::Ingested {
        return Err(KnowledgeError::Store(format!(
            "document {document_id} is {:?}, not Ingested — the paragraph layer is built on admitted documents only",
            source.status
        )));
    }
    let mut chunks = store::list_chunks_for_doc(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?;
    chunks.sort_by_key(|c| c.chunk_index);
    let mut blocks = store::list_chunk_blocks_for_doc(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?;
    // per-block font sizes (satellite relation; absent = unknown).
    let sizes = store::list_block_sizes_for_doc(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?;
    // Pass 1: every block in reading order, verified against its chunk bytes. Tables are
    // the element layer's; everything else becomes a paragraph row with a role.
    struct Seen<'a> {
        chunk_id: &'a str,
        block_idx: u32,
        page: u32,
        bbox: [f32; 4],
        block_type: String,
        byte_start: usize,
        byte_end: usize,
        text: &'a str,
        text_sha256: String,
        font_size: f32,
    }
    let mut ordered: Vec<Seen<'_>> = Vec::new();
    let mut table_boxes: Vec<(u32, [f32; 4])> = Vec::new(); // notes under tables
    let mut seen = 0usize;
    let mut skipped = 0usize;
    for chunk in &chunks {
        let mut chunk_blocks = blocks.remove(&chunk.chunk_id).unwrap_or_default();
        chunk_blocks.sort_by_key(|b| b.block_idx);
        for b in chunk_blocks {
            seen += 1;
            let text = chunk.content.get(b.char_start..b.char_end).ok_or_else(|| {
                KnowledgeError::Store(format!(
                    "block {}#{} span {}..{} does not re-slice chunk content (len {})",
                    chunk.chunk_id,
                    b.block_idx,
                    b.char_start,
                    b.char_end,
                    chunk.content.len()
                ))
            })?;
            let text_sha256 = sha256_hex(text.as_bytes());
            if !b.text_hash.is_empty() && b.text_hash != text_sha256 {
                return Err(KnowledgeError::Store(format!(
                    "block {}#{} text_hash {} != sha256(slice) {}",
                    chunk.chunk_id, b.block_idx, b.text_hash, text_sha256
                )));
            }
            if b.block_type == "Table" {
                table_boxes.push((b.page, [b.x0, b.y0, b.x1, b.y1]));
            }
            if b.block_type == "Table" || !has_content(text) {
                skipped += 1;
                continue;
            }
            // Table and content-less blocks reached `continue` above.  Every remaining
            // block that will become a paragraph row must carry a non-empty text_hash.
            validate_block_text_hash(&chunk.chunk_id, b.block_idx, &b.text_hash)?;
            ordered.push(Seen {
                chunk_id: &chunk.chunk_id,
                block_idx: b.block_idx,
                page: b.page,
                bbox: [b.x0, b.y0, b.x1, b.y1],
                block_type: b.block_type,
                byte_start: b.char_start,
                byte_end: b.char_end,
                text,
                text_sha256,
                font_size: sizes
                    .get(&(chunk.chunk_id.clone(), b.block_idx))
                    .filter(|(_, lines)| *lines > 0)
                    .map(|(s, _)| *s)
                    .unwrap_or(0.0),
            });
        }
    }
    // The document's body size: character-weighted median size of its longer Text blocks.
    let body_size = body_font_size(
        ordered
            .iter()
            .filter(|s| {
                roles::is_text_type(&s.block_type)
                    && s.font_size > 0.0
                    && s.text.split_whitespace().count() >= 12
            })
            .map(|s| (s.font_size, s.text.len())),
    );
    // Pass 2: roles and section paths from the whole sequence.
    let views: Vec<roles::BlockView<'_>> = ordered
        .iter()
        .map(|s| roles::BlockView {
            page: s.page,
            block_type: &s.block_type,
            text: s.text,
            bbox: s.bbox,
            word_count: s.text.split_whitespace().count() as u32,
            rel_size: if body_size > 0.0 && s.font_size > 0.0 {
                s.font_size / body_size
            } else {
                0.0
            },
        })
        .collect();
    let mut classified = roles::classify_document(&views);
    roles::extend_captions_across_columns(&views, &table_boxes, &mut classified);
    roles::mark_table_notes(&views, &table_boxes, &mut classified);
    // a role outside the builder's list stops the build, so that the list and the code agree
    // every consumer that switches on the role cannot drift apart unseen
    if let Some(i) = roles::first_unlisted_role(&classified) {
        let s = &ordered[i];
        return Err(KnowledgeError::Store(format!(
            "block {}#{} (page {}) has the role {:?}, which is not in the builder's list \
             (paragraphs_sections::ROLES): add it there, to the documented role list",
            s.chunk_id, s.block_idx, s.page, classified[i].role
        )));
    }
    let mut rows = Vec::with_capacity(ordered.len());
    let mut ordinal_on_page: BTreeMap<u32, u32> = BTreeMap::new();
    for (s, c) in ordered.iter().zip(classified) {
        let ordinal = {
            let e = ordinal_on_page.entry(s.page).or_insert(0);
            *e += 1;
            *e
        };
        rows.push(ParagraphRow {
            para_id: paragraph_id(&source.content_hash, s.page, ordinal, &s.text_sha256),
            document_id: document_id.to_string(),
            chunk_id: s.chunk_id.to_string(),
            block_idx: s.block_idx,
            page: s.page,
            page_printed: String::new(),
            ordinal,
            byte_start: s.byte_start,
            byte_end: s.byte_end,
            text_sha256: s.text_sha256.clone(),
            bbox_json: format!("[{},{},{},{}]", s.bbox[0], s.bbox[1], s.bbox[2], s.bbox[3]),
            role: c.role.to_string(),
            section_path: c.section_path,
            word_count: s.text.split_whitespace().count() as u32,
            derivation_version: DERIVATION_VERSION.to_string(),
        });
    }
    Ok((rows, seen, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_id_is_stable_and_content_addressed() {
        let a = paragraph_id("doc", 3, 2, "abc");
        let b = paragraph_id("doc", 3, 2, "abc");
        assert_eq!(a, b);
        assert!(a.starts_with("para-") && a.len() == 5 + 32);
        assert_ne!(
            a,
            paragraph_id("doc", 3, 3, "abc"),
            "ordinal disambiguates repeats"
        );
        assert_ne!(
            a,
            paragraph_id("doc", 4, 2, "abc"),
            "page is part of the address"
        );
        assert_ne!(
            a,
            paragraph_id("other", 3, 2, "abc"),
            "document sha is part of the address"
        );
        assert_ne!(
            a,
            paragraph_id("doc", 3, 2, "abd"),
            "text sha is part of the address"
        );
    }

    #[test]
    fn first_pass_roles() {
        assert_eq!(first_pass_role("Text", "A body paragraph."), Some("body"));
        assert_eq!(
            first_pass_role(
                "Equation",
                "\\hat{g}(X_{i,j}) = \\hat{t}(X_{i,j}; \\Phi) + \\hat{b}_i"
            ),
            Some("equation")
        );
        assert_eq!(first_pass_role("Text", "17"), Some("folio"));
        assert_eq!(
            first_pass_role("Footnote", "1 The data was provided by Oleg Komogortsev."),
            Some("footnote")
        );
        assert_eq!(
            first_pass_role("FrontMatter", "https://doi.org/10.1016/j.image.2022.116804"),
            Some("front-matter")
        );
        assert_eq!(first_pass_role("ListItem", "1. item"), Some("list"));
        assert_eq!(
            first_pass_role("Caption", "Fig. 1. Caption"),
            Some("caption")
        );
        assert_eq!(first_pass_role("SectionHeader", "2 Methods"), None);
        assert_eq!(first_pass_role("Heading2", "2.1 Participants"), None);
        assert_eq!(
            first_pass_role("RunIn3:13", "Participants. Twenty students took part."),
            Some("body")
        );
        assert_eq!(first_pass_role("Table", "<table>"), None);
        assert_eq!(
            first_pass_role("Text", "   "),
            None,
            "empty text is skipped"
        );
    }

    /// `build_document` must refuse a block whose `text_hash` is empty.
    /// This test fails to compile on the code before the fix (the function did not exist)
    /// and passes once `validate_block_text_hash` is present and `compute_rows` calls it.
    #[test]
    fn empty_block_text_hash_is_refused() {
        // An empty hash → error naming the chunk and block.
        assert!(
            super::validate_block_text_hash("chunk-xyz", 3, "").is_err(),
            "an empty text_hash must yield an error"
        );
        let err = super::validate_block_text_hash("chunk-xyz", 3, "")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("chunk-xyz"),
            "error must name the chunk: {err}"
        );
        assert!(err.contains("#3"), "error must name the block index: {err}");
        // A non-empty hash is accepted.
        assert!(super::validate_block_text_hash("chunk-xyz", 3, "deadbeef").is_ok());
    }

    #[test]
    fn blocks_without_a_letter_or_digit_are_not_paragraphs() {
        assert!(!has_content(""));
        assert!(!has_content("   \n"));
        assert!(!has_content("\u{1c}"));
        assert!(!has_content("\u{1f} \u{1e}"));
        assert!(!has_content("•"));
        assert!(!has_content("✓ ✓ ✓"));
        assert!(has_content("17")); // a folio is a digit
        assert!(has_content("• item"));
        assert!(has_content("α"));
        assert!(has_content("東京"));
        assert!(!has_content("\u{73c}")); // Syriac combining mark alone
        assert!(!has_content("\u{8e6} \u{b70}\u{b63}\u{bd6}"));
        assert!(has_content("²")); // superscript two is a Number
    }
}
