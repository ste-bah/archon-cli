//! The paragraph layer `doc_paragraphs`: `corpus-index build-paragraphs` and
//! `dump-paragraphs`. Split out of `corpus_index.rs`.

use anyhow::{Result, anyhow, bail};

use archon_knowledge::paragraphs::ParagraphBuildStats;

use super::corpus_index::open_db;

/// `corpus-index build-paragraphs (--doc <id> | --all)`.
pub(crate) fn build_paragraphs(doc: Option<String>, all: bool) -> Result<()> {
    use archon_knowledge::paragraphs;
    let (db, path) = open_db()?;
    let ids: Vec<String> = match (doc, all) {
        (Some(id), _) => vec![id],
        (None, true) => paragraphs::ingested_document_ids(&db).map_err(|e| anyhow!("{e}"))?,
        (None, false) => bail!("build-paragraphs: pass --doc <id> or --all"),
    };
    if ids.is_empty() {
        bail!("build-paragraphs: no Ingested documents — nothing to build is not a success");
    }
    let (mut docs, mut written, mut removed, mut seen, mut skipped, mut changed) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    // block font sizes: written by the ingest from the sidecar, or by import-block-sizes
    let (mut sized, mut without, mut docs_unsized) = (0usize, 0usize, 0usize);
    for id in &ids {
        let s = paragraphs::build_document(&db, Some(&path), id)
            .map_err(|e| anyhow!("build-paragraphs {id}: {e}"))?;
        docs += 1;
        written += s.rows_written;
        removed += s.rows_removed;
        seen += s.blocks_seen;
        skipped += s.blocks_skipped;
        changed += usize::from(s.changed);
        let (n, m) = paragraphs::block_size_coverage(&db, id).map_err(|e| anyhow!("{e}"))?;
        (sized, without) = (sized + n, without + m);
        docs_unsized += usize::from(n == 0 && m > 0);
        if s.rows_written == 0 {
            let has_text = !archon_docs::store::list_chunks_for_doc(&db, id)?.is_empty();
            let media_type = archon_docs::store::get_doc_source(&db, id)?.map(|d| d.media_type);
            let media_type = media_type.unwrap_or_default();
            if let Some(reason) = zero_rows_reason(id, &media_type, has_text, &s) {
                eprintln!("build-paragraphs: WARNING {id} produced 0 paragraph rows{reason}");
            }
        }
        if docs % 50 == 0 {
            eprintln!("build-paragraphs: {docs}/{} documents", ids.len());
        }
    }
    println!(
        "build-paragraphs: {docs} document(s); blocks seen {seen}, skipped {skipped} \
         (headers/tables/empty); rows written {written}, rows replaced {removed}; \
         id set changed for {changed} document(s); total rows now {}",
        paragraphs::count_rows(&db).map_err(|e| anyhow!("{e}"))?
    );
    println!(
        "build-paragraphs: block font sizes: {sized} block(s) sized, {without} without a size \
         (read as body size by the heading rule); {docs_unsized} document(s) with no size at all \
         (the hybrid engine records sizes at ingest, the default engine, tsv, does not; \
         corpus-index import-block-sizes adds them)"
    );
    Ok(())
}

/// What to say about a document that got no paragraph rows; `None` when there is nothing to look at.
/// Only a PDF is stored with layout blocks, so a text file, a table or an image with text never has
/// rows, and reading it again changes nothing. A PDF has none when no extractor gave its boxes, as
/// in archon 1.9.3.
fn zero_rows_reason(
    id: &str,
    media_type: &str,
    has_text: bool,
    stats: &ParagraphBuildStats,
) -> Option<String> {
    if stats.blocks_seen > 0 || !has_text {
        return Some(format!(
            " ({} blocks seen, {} skipped) — an Ingested document with no body text is worth a look",
            stats.blocks_seen, stats.blocks_skipped
        ));
    }
    (media_type == "application/pdf").then(|| {
        format!(
            ": the PDF was stored without layout. Run `archon docs reprocess {id}` to read it again \
             (a scan also needs Marker)"
        )
    })
}

/// `corpus-index dump-paragraphs --doc <id>`.
pub(crate) fn dump_paragraphs(doc: String) -> Result<()> {
    use archon_knowledge::paragraphs;
    use sha2::Digest;
    let (db, _path) = open_db()?;
    let rows = paragraphs::list_document(&db, &doc).map_err(|e| anyhow!("{e}"))?;
    if rows.is_empty() {
        bail!("dump-paragraphs: no paragraph rows for {doc} (not built, or unknown id)");
    }
    let chunks = archon_docs::store::list_chunks_for_doc(&db, &doc).map_err(|e| anyhow!("{e}"))?;
    let content: std::collections::HashMap<&str, &str> = chunks
        .iter()
        .map(|c| (c.chunk_id.as_str(), c.content.as_str()))
        .collect();
    for r in &rows {
        let slice = content
            .get(r.chunk_id.as_str())
            .and_then(|c| c.get(r.byte_start..r.byte_end));
        let mut obj = serde_json::json!({
            "para_id": r.para_id, "document_id": r.document_id, "chunk_id": r.chunk_id,
            "block_idx": r.block_idx, "page": r.page, "page_printed": r.page_printed,
            "ordinal": r.ordinal, "byte_start": r.byte_start, "byte_end": r.byte_end,
            "text_sha256": r.text_sha256, "bbox": r.bbox_json, "role": r.role,
            "section_path": r.section_path, "word_count": r.word_count,
            "derivation_version": r.derivation_version,
        });
        match slice {
            Some(s) => {
                obj["slice_sha256"] =
                    serde_json::Value::from(format!("{:x}", sha2::Sha256::digest(s.as_bytes())));
                obj["text_head"] = serde_json::Value::from(s.chars().take(80).collect::<String>());
            }
            None => {
                obj["slice_error"] =
                    serde_json::Value::from("span does not re-slice the chunk content");
            }
        }
        println!("{obj}");
    }
    eprintln!("dump-paragraphs: {} rows for {doc}", rows.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(media_type: &str, has_text: bool, seen: usize) -> Option<String> {
        let stats = ParagraphBuildStats {
            blocks_seen: seen,
            blocks_skipped: seen,
            ..Default::default()
        };
        zero_rows_reason("doc-1", media_type, has_text, &stats)
    }

    #[test]
    fn corpus_index_names_the_reprocess_only_for_a_pdf_with_text_and_no_blocks() {
        let pdf = reason("application/pdf", true, 0).expect("a PDF without layout is named");
        assert!(pdf.contains("`archon docs reprocess doc-1`"), "{pdf}");
        for other in ["text/plain", "text/markdown", "text/csv", "image/png"] {
            assert_eq!(reason(other, true, 0), None, "{other} never has blocks");
        }
        // Blocks but no paragraph among them, or no text at all: a reprocess is not the answer.
        let odd = [
            reason("application/pdf", true, 4),
            reason("application/pdf", false, 0),
            reason("text/plain", false, 0),
        ];
        for text in odd {
            let text = text.expect("a document without body text is worth a look");
            assert!(text.contains("no body text"), "{text}");
            assert!(!text.contains("reprocess"), "{text}");
        }
    }
}
