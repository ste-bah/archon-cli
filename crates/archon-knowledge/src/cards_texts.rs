//! Study cards: the store's own texts for one document (its paragraph slices and its table
//! block slices, read back from `doc_chunks`) and the grid of a stored `[TABLE]` block, which cell anchors
//! are checked against.

use std::collections::BTreeMap;

use cozo::{DataValue, DbInstance};

use crate::cards::run_ro;
use crate::errors::KnowledgeError;
use crate::{elements, paragraphs};

type Result<T> = std::result::Result<T, KnowledgeError>;

// --- the store's own texts for one document --------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ParaText {
    pub row: paragraphs::ParagraphRow,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct TableText {
    pub element: elements::ElementRow,
    /// The block's slice of its chunk (`[TABLE] …`), and where the block starts in the chunk.
    pub text: String,
    pub block_start: usize,
}

#[derive(Clone, Debug, Default)]
pub struct DocTexts {
    pub document_id: String,
    pub doc_sha256: String,
    pub paragraphs: BTreeMap<String, ParaText>,
    pub tables: BTreeMap<String, TableText>,
}

/// Read one document's paragraph slices and table block slices from the store.
pub fn load_texts(db: &DbInstance, document_id: &str) -> Result<DocTexts> {
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(document_id));
    let src = run_ro(
        db,
        "?[h] := *doc_sources{document_id, content_hash: h}, document_id = $did",
        p.clone(),
        "doc sha",
    )?;
    let doc_sha256 = src
        .rows
        .first()
        .and_then(|r| r[0].get_str())
        .map(str::to_string)
        .ok_or_else(|| {
            KnowledgeError::Store(format!("document {document_id} is not in the store"))
        })?;
    let chunks = run_ro(
        db,
        "?[chunk_id, content] := *doc_chunks{chunk_id, document_id, content}, document_id = $did",
        p.clone(),
        "chunks",
    )?;
    let content: BTreeMap<String, String> = chunks
        .rows
        .iter()
        .filter_map(|r| Some((r[0].get_str()?.to_string(), r[1].get_str()?.to_string())))
        .collect();
    let mut out = DocTexts {
        document_id: document_id.to_string(),
        doc_sha256,
        ..Default::default()
    };
    for row in paragraphs::list_document(db, document_id)? {
        let text = content
            .get(&row.chunk_id)
            .and_then(|c| c.get(row.byte_start..row.byte_end))
            .map(str::to_string)
            .ok_or_else(|| {
                KnowledgeError::Store(format!(
                    "paragraph {} does not re-slice its chunk",
                    row.para_id
                ))
            })?;
        out.paragraphs
            .insert(row.para_id.clone(), ParaText { row, text });
    }
    let blocks = run_ro(
        db,
        "?[chunk_id, block_idx, char_start, char_end] := *doc_chunks{chunk_id, document_id}, document_id = $did, \
         *doc_chunk_blocks{chunk_id, block_idx, char_start, char_end}",
        p,
        "blocks",
    )?;
    let ranges: BTreeMap<(String, i64), (usize, usize)> = blocks
        .rows
        .iter()
        .filter_map(|r| {
            Some((
                (r[0].get_str()?.to_string(), r[1].get_int()?),
                (r[2].get_int()? as usize, r[3].get_int()? as usize),
            ))
        })
        .collect();
    for e in elements::list_document(db, document_id)? {
        if e.kind != "table" {
            continue;
        }
        let Some(&(a, b)) = ranges.get(&(e.chunk_id.clone(), e.block_idx)) else {
            continue;
        };
        if let Some(text) = content.get(&e.chunk_id).and_then(|c| c.get(a..b)) {
            out.tables.insert(
                e.element_id.clone(),
                TableText {
                    element: e.clone(),
                    text: text.to_string(),
                    block_start: a,
                },
            );
        }
    }
    Ok(out)
}

// --- table grids -----------------------------------------------------------------------------------

/// One cell of a stored `[TABLE]` grid: its text (pipes unescaped) and its byte range in the block text.
#[derive(Clone, Debug, PartialEq)]
pub struct GridCell {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

/// The grid of a stored table block: `[TABLE] Page N, R rows × C columns`, then markdown rows
/// (`| a | b |`), the second being the `| --- |` separator. Row 0 is the first markdown row.
pub fn parse_table_grid(text: &str) -> std::result::Result<Vec<Vec<GridCell>>, String> {
    let mut lines = text.split('\n');
    let head = lines.next().unwrap_or("");
    if !head.starts_with("[TABLE] Page ") {
        return Err("not a [TABLE] block".into());
    }
    let mut grid: Vec<Vec<GridCell>> = Vec::new();
    let mut offset = head.len() + 1;
    for line in lines {
        let line_start = offset;
        offset += line.len() + 1;
        let is_row = line.len() >= 4 && line.starts_with("| ") && line.ends_with(" |");
        if !is_row {
            if grid.is_empty() {
                continue;
            }
            break;
        }
        // split the inner text on unescaped " | "
        let inner = &line[2..line.len() - 2];
        let base = line_start + 2;
        let bytes = inner.as_bytes();
        let mut cells = Vec::new();
        let mut cell_start = 0usize;
        let mut i = 0usize;
        while i + 3 <= bytes.len() {
            if &bytes[i..i + 3] == b" | " && (i == 0 || bytes[i - 1] != b'\\') {
                cells.push((cell_start, i));
                cell_start = i + 3;
                i += 3;
            } else {
                i += 1;
            }
        }
        cells.push((cell_start, bytes.len()));
        let row: Vec<GridCell> = cells
            .into_iter()
            .map(|(a, b)| {
                let raw = &inner[a..b];
                let lead = raw.len() - raw.trim_start().len();
                let trimmed = raw.trim();
                GridCell {
                    text: trimmed.replace("\\|", "|"),
                    start: base + a + lead,
                    end: base + a + lead + trimmed.len(),
                }
            })
            .collect();
        if row
            .iter()
            .all(|c| c.text.len() >= 3 && c.text.chars().all(|ch| ch == '-'))
        {
            continue; // the separator row
        }
        grid.push(row);
    }
    if grid.is_empty() {
        return Err("no grid rows".into());
    }
    Ok(grid)
}
