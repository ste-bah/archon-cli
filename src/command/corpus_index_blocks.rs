//! The block layer: `corpus-index dump-blocks` (blocks with their slices and font sizes, page
//! breaks and sentences, read-only) and `import-block-sizes` (per-block font sizes into
//! `doc_chunk_block_sizes`). Split out of `corpus_index.rs`.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use archon_docs::pdf_native_source::PdfNativeSource;

use super::corpus_index::{datavalue_to_json, open_db};

/// `corpus-index dump-blocks --doc <id>`: the block layer of one document as JSONL.
pub(crate) fn dump_blocks(doc: String) -> Result<()> {
    let (db, _path) = open_db()?;
    let dump = block_dump(&db, &doc)?;
    for line in &dump.lines {
        println!("{line}");
    }
    eprintln!(
        "dump-blocks: {} block rows, {} page-break rows, {} sentence rows for {doc}",
        dump.blocks, dump.breaks, dump.sentences
    );
    if !dump.sized {
        eprintln!(
            "dump-blocks: no block has a font size. {}",
            PdfNativeSource::recorded_by_hybrid(&doc)
        );
    }
    Ok(())
}

/// What `dump-blocks` prints: one JSON object per line (blocks, then page breaks, then
/// sentences), the three counts of its summary line, and whether any block has a size row.
pub(crate) struct BlockDump {
    pub(crate) lines: Vec<serde_json::Value>,
    pub(crate) blocks: usize,
    pub(crate) breaks: usize,
    pub(crate) sentences: usize,
    pub(crate) sized: bool,
}

/// The block layer of `doc` in `db`, read-only; an error when the document has no block row.
///
/// Every block line carries `font_size`, `size_lines` and `size_source` from its
/// `doc_chunk_block_sizes` row: all three `null` when the block has no row, and
/// `font_size` `null` when the row measured no line (`lines = 0`, stored as 0.0: no size, not 0).
pub(crate) fn block_dump(db: &cozo::DbInstance, doc: &str) -> Result<BlockDump> {
    let mut lines = Vec::new();
    let mut params = std::collections::BTreeMap::new();
    params.insert("doc".to_string(), cozo::DataValue::from(doc));
    // Blocks joined with their chunk. Offsets are BYTE offsets into `content`
    // despite the historical `char_*` column names (see block_chunking.rs).
    let blocks = db
        .run_script(
            "?[chunk_id, block_idx, char_start, char_end, page, x0, y0, x1, y1, \
             block_type, text_hash, chunk_index, page_start, page_end, content] := \
             *doc_chunks{chunk_id, document_id, chunk_index, page_start, page_end, content}, \
             document_id = $doc, \
             *doc_chunk_blocks{chunk_id, block_idx, char_start, char_end, page, x0, y0, \
             x1, y1, block_type, text_hash}",
            params.clone(),
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("dump-blocks: {e}"))?;
    if blocks.rows.is_empty() {
        bail!(
            "dump-blocks: no block rows for document {doc} (unknown id, or a coord-less document)"
        );
    }
    let sizes = db
        .run_script(
            "?[chunk_id, block_idx, font_size, lines, source] := \
             *doc_chunks{chunk_id, document_id}, document_id = $doc, \
             *doc_chunk_block_sizes{chunk_id, block_idx, font_size, lines, source}",
            params.clone(),
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("dump-blocks (block sizes): {e}"))?;
    let sizes: std::collections::HashMap<(String, i64), &[cozo::DataValue]> = sizes
        .rows
        .iter()
        .map(|r| {
            let key = (
                r[0].get_str().unwrap_or("").to_string(),
                r[1].get_int().unwrap_or(-1),
            );
            (key, &r[2..5])
        })
        .collect();
    let breaks = db
        .run_script(
            "?[chunk_id, offset_in_chunk, page] := \
             *doc_chunks{chunk_id, document_id}, document_id = $doc, \
             *doc_chunk_page_breaks{chunk_id, offset_in_chunk, page}",
            params.clone(),
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("dump-blocks (page breaks): {e}"))?;
    let sentences = db
        .run_script(
            "?[chunk_id, sentence_idx, byte_start, byte_end, text_sha256, page, bbox] := \
             *doc_chunks{chunk_id, document_id}, document_id = $doc, \
             *doc_chunk_sentences{chunk_id, sentence_idx, byte_start, byte_end, \
             text_sha256, page, bbox}",
            params,
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("dump-blocks (sentences): {e}"))?;
    for row in &blocks.rows {
        let mut obj = serde_json::Map::new();
        obj.insert("kind".to_string(), serde_json::Value::from("block"));
        for (i, col) in [
            "chunk_id",
            "block_idx",
            "char_start",
            "char_end",
            "page",
            "x0",
            "y0",
            "x1",
            "y1",
            "block_type",
            "text_hash",
            "chunk_index",
            "page_start",
            "page_end",
        ]
        .iter()
        .enumerate()
        {
            obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
        }
        let content = row[14].get_str().unwrap_or("");
        let a = row[2].get_int().unwrap_or(-1);
        let b = row[3].get_int().unwrap_or(-1);
        let slice = if a >= 0 && b >= a && (b as usize) <= content.len() {
            content.get(a as usize..b as usize)
        } else {
            None
        };
        match slice {
            Some(s) => {
                use sha2::Digest;
                let sha = format!("{:x}", sha2::Sha256::digest(s.as_bytes()));
                obj.insert("slice".to_string(), serde_json::Value::from(s));
                obj.insert("slice_sha256".to_string(), serde_json::Value::from(sha));
                // Multi-byte characters preceding this block in the chunk: the drift
                // between byte and char offsets at this point.
                let prefix = &content[..a as usize];
                let drift = prefix.len() - prefix.chars().count();
                obj.insert(
                    "byte_char_drift".to_string(),
                    serde_json::Value::from(drift as u64),
                );
            }
            None => {
                obj.insert(
                    "slice_error".to_string(),
                    serde_json::Value::from("span is not a valid byte range on a char boundary"),
                );
            }
        }
        obj.insert(
            "content_len".to_string(),
            serde_json::Value::from(content.len() as u64),
        );
        let key = (
            row[0].get_str().unwrap_or("").to_string(),
            row[1].get_int().unwrap_or(-1),
        );
        let (font_size, size_lines, size_source) = match sizes.get(&key) {
            Some(r) => {
                let lines = r[1].get_int().unwrap_or(0);
                let size = match r[0].get_float() {
                    Some(f) if lines > 0 => serde_json::Value::from(f),
                    _ => serde_json::Value::Null,
                };
                (
                    size,
                    serde_json::Value::from(lines),
                    serde_json::Value::from(r[2].get_str().unwrap_or("")),
                )
            }
            None => (
                serde_json::Value::Null,
                serde_json::Value::Null,
                serde_json::Value::Null,
            ),
        };
        obj.insert("font_size".to_string(), font_size);
        obj.insert("size_lines".to_string(), size_lines);
        obj.insert("size_source".to_string(), size_source);
        lines.push(serde_json::Value::Object(obj));
    }
    for row in &breaks.rows {
        let mut obj = serde_json::Map::new();
        obj.insert("kind".to_string(), serde_json::Value::from("page_break"));
        for (i, col) in ["chunk_id", "offset_in_chunk", "page"].iter().enumerate() {
            obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
        }
        lines.push(serde_json::Value::Object(obj));
    }
    for row in &sentences.rows {
        let mut obj = serde_json::Map::new();
        obj.insert("kind".to_string(), serde_json::Value::from("sentence"));
        for (i, col) in [
            "chunk_id",
            "sentence_idx",
            "byte_start",
            "byte_end",
            "text_sha256",
            "page",
            "bbox",
        ]
        .iter()
        .enumerate()
        {
            obj.insert((*col).to_string(), datavalue_to_json(&row[i]));
        }
        lines.push(serde_json::Value::Object(obj));
    }
    Ok(BlockDump {
        lines,
        blocks: blocks.rows.len(),
        breaks: breaks.rows.len(),
        sentences: sentences.rows.len(),
        sized: !sizes.is_empty(),
    })
}

/// `corpus-index import-block-sizes <path>`.
pub(crate) fn import_block_sizes(path: PathBuf) -> Result<()> {
    let (db, _p) = open_db()?;
    let files: Vec<PathBuf> = if path.is_dir() {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&path)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| x == "jsonl")
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("doc-"))
            })
            .collect();
        v.sort();
        v
    } else {
        vec![path.clone()]
    };
    if files.is_empty() {
        bail!(
            "import-block-sizes: no doc-*.jsonl files under {}",
            path.display()
        );
    }
    let (mut docs, mut rows, mut sized, mut bad) = (0usize, 0usize, 0usize, 0usize);
    for f in &files {
        let mut batch: Vec<(String, u32, f32, u32, String)> = Vec::new();
        for line in std::fs::read_to_string(f)?
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            let v: serde_json::Value =
                serde_json::from_str(line).map_err(|e| anyhow!("{}: {e}", f.display()))?;
            let (Some(c), Some(b), Some(s)) = (
                v["chunk_id"].as_str(),
                v["block_idx"].as_u64(),
                v["font_size"].as_f64(),
            ) else {
                bad += 1;
                continue;
            };
            let lines = v["lines"].as_u64().unwrap_or(0) as u32;
            if lines > 0 {
                sized += 1;
            }
            batch.push((
                c.to_string(),
                b as u32,
                s as f32,
                lines,
                v["source"].as_str().unwrap_or("").to_string(),
            ));
        }
        if batch.is_empty() {
            bail!("import-block-sizes: {} holds no usable row", f.display());
        }
        rows += archon_docs::store::put_block_sizes(&db, &batch)?;
        docs += 1;
    }
    println!(
        "import-block-sizes: {docs} file(s), {rows} block rows written ({sized} with a measured size, {} without), {bad} malformed line(s) skipped",
        rows - sized
    );
    if bad > 0 {
        bail!("import-block-sizes: {bad} malformed line(s)");
    }
    Ok(())
}

#[cfg(test)]
#[path = "corpus_index_blocks_tests.rs"]
mod tests;
