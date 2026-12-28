//! Marker JSON → normalized `Block` stream (Port #2 / S-0 substrate).
//!
//! Faithful port of `markdown_chunker.py::_walk_blocks:250` — an iterative,
//! stack-based walk of Marker's nested block tree (avoids recursion on huge docs,
//! e.g. von Uexküll 188 MB). It emits the typed text blocks that feed the chunker
//! (`chunk::chunk_blocks`), the table gate (`table`), and `doc_chunk_spatial` bboxes.
//!
//! Rules (verbatim to the reference):
//! - A `Page` block's `id` (`/page/N/…`) sets the current page to `N + 1`
//!   (Marker is 0-indexed; Archon lineage is 1-indexed) — `:269`.
//! - Only blocks whose `block_type` ∈ {Text, SectionHeader, Table, ListItem, Caption} (and
//!   Equation, Footnote, FrontMatter, Heading1–6, RunIn<level>:<chars>, ReferenceCont, Abstract, FigureText,
//!   TableText since) are emitted, and only when they carry BOTH non-empty HTML-stripped text AND a bbox
//!   (`if text and bbox`, `:279`).
//! - Children are visited in document order (`:292`, reversed push onto the stack).
//!
//! The native sidecar's tree goes through the same walk with one difference:
//! its kinds are a closed set the sidecar writes itself, so a block of a kind the walk does not know
//! is refused with the kind and the block named ([`parse_native_json`]), never passed over with its
//! words. Marker's own non-text types (`PageHeader`, `Figure`, …) are still passed over.

use regex::Regex;
use serde_json::Value;

use crate::chunk::{Block, BlockType, FigureRegion};

/// Marker block types that carry structure and text (`_TEXT_BLOCK_TYPES:230`).
/// Returns `None` for structural/non-text blocks (Page, Document, Figure, …).
fn block_type_from_str(s: &str) -> Option<BlockType> {
    match s {
        "Text" => Some(BlockType::Text),
        "SectionHeader" => Some(BlockType::SectionHeader),
        "Table" => Some(BlockType::Table),
        "ListItem" => Some(BlockType::ListItem),
        "Caption" => Some(BlockType::Caption),
        // Display equations enter the text layer as LaTeX:
        // equations must be extracted and indexed.
        "Equation" => Some(BlockType::Equation),
        // Footnotes are stored and labelled as footnotes on every route (Marker's own
        // `Footnote` blocks were dropped here before: 26 of 29 on the head-to-head sets), and the
        // native sidecar's first-page publisher boilerplate is kept as front matter.
        "Footnote" => Some(BlockType::Footnote),
        "FrontMatter" => Some(BlockType::FrontMatter),
        // The native sidecar's rows that continue a reference entry across a column or page break
        "ReferenceCont" => Some(BlockType::ReferenceCont),
        // The native sidecar's unlabelled abstract, told apart from the body by its face
        "Abstract" => Some(BlockType::Abstract),
        // The native sidecar's text inside a figure (not prose); dropped here it lost its words
        "FigureText" => Some(BlockType::FigureText),
        // The native sidecar's text of a table the extraction did not take, a kind of its own
        // so that the paragraph builder gives it the role `table-text`; dropped here it would lose its words
        "TableText" => Some(BlockType::TableText),
        // The native sidecar's section headings with their levels, and paragraphs that open
        // with a run-in heading ('RunIn2:13': level 2, the first 13 characters).
        _ => heading_type_from_str(s),
    }
}

fn heading_type_from_str(s: &str) -> Option<BlockType> {
    let level = |d: &str| d.parse::<u8>().ok().filter(|l| (1..=6).contains(l));
    if let Some(d) = s.strip_prefix("Heading") {
        return level(d).map(BlockType::Heading);
    }
    let (l, n) = s.strip_prefix("RunIn")?.split_once(':')?;
    Some(BlockType::RunIn(
        level(l)?,
        n.parse::<u16>().ok().filter(|n| *n > 0)?,
    ))
}

/// Strip HTML tags — faithful to `_extract_text_from_html:245`
/// (`re.sub(r'<[^>]+>', '', html).strip()`). Note `<[^>]+>` requires ≥1 char
/// between the brackets, so a literal `<>` is left intact, exactly like the reference.
///
/// Then decode the character references the markup carries: Marker and the
/// pdf-native sidecar both HTML-escape block text (`&amp;`, `&lt;`, `&gt;`, `&quot;`,
/// `&#x27;`, numeric references), and the reference port stored them verbatim, so
/// `doc_chunks.content` read `Higgins, &amp; Rothstein` where the page reads `&`. Decoding
/// happens once, after the tags are gone: a literal `&amp;` printed on the page arrives
/// as `&amp;amp;` and comes back as `&amp;`, exactly as printed.
pub fn strip_html(html: &str) -> String {
    let re = Regex::new(r"<[^>]+>").expect("static tag regex");
    decode_entities(re.replace_all(html, "").trim())
}

/// Decode the HTML character references that appear in block markup: the five named
/// ones plus decimal and hexadecimal numeric references. Anything else (`&foo;`, a bare
/// `&`) is left as written.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let re = Regex::new(r"&(?:(amp|lt|gt|quot|apos|nbsp)|#x([0-9A-Fa-f]{1,6})|#([0-9]{1,7}));")
        .expect("static entity regex");
    re.replace_all(s, |c: &regex::Captures| {
        if let Some(name) = c.get(1) {
            match name.as_str() {
                "amp" => "&".to_string(),
                "lt" => "<".to_string(),
                "gt" => ">".to_string(),
                "quot" => "\"".to_string(),
                "apos" => "'".to_string(),
                _ => "\u{00A0}".to_string(),
            }
        } else {
            let code = c
                .get(2)
                .map(|h| u32::from_str_radix(h.as_str(), 16))
                .or_else(|| c.get(3).map(|d| d.as_str().parse::<u32>()))
                .and_then(|r| r.ok())
                .and_then(char::from_u32);
            match code {
                Some(ch) if ch != '\0' => ch.to_string(),
                _ => c.get(0).map(|m| m.as_str()).unwrap_or("").to_string(),
            }
        }
    })
    .into_owned()
}

/// Parse a Marker `bbox` value `[x0, y0, x1, y1]` into `[f32; 4]`.
/// A missing / non-4-element / non-numeric bbox yields `None` → the block is skipped
/// (the reference's `if text and bbox` guard, and `merge_bboxes` needs 4 coords).
fn parse_bbox(v: &Value) -> Option<[f32; 4]> {
    let arr = v.as_array()?;
    if arr.len() != 4 {
        return None;
    }
    let mut out = [0f32; 4];
    for (i, e) in arr.iter().enumerate() {
        out[i] = e.as_f64()? as f32;
    }
    Some(out)
}

/// Build a `Block` for an emittable Marker block. `Table` blocks (Port T) are parsed into a
/// cell grid and, if they pass the gate, rendered as a `[TABLE] …` chunk so tables flow
/// through the chunker as first-class, citable chunks. A table the native sidecar marks
/// `"gated": true` has already been through its prose and region guards, so it
/// only has to be a grid (`table::is_structural_table`); any other table goes through
/// `table::is_real_table`. A rejected table falls back to its text with cells
/// separated by spaces and rows by newlines, never glued together. Returns `None` when there is
/// no text.
fn build_block(
    block_type: BlockType,
    html: &str,
    bbox: [f32; 4],
    page: u32,
    pre_gated: bool,
) -> Option<Block> {
    if block_type == BlockType::Table {
        let grid = crate::table::parse_table_html(html);
        let accepted = if pre_gated {
            crate::table::is_structural_table(&grid)
        } else {
            crate::table::is_real_table(&grid, &crate::table::default_title_markers())
        };
        if accepted {
            let g = crate::table::TableGrid {
                page_num: page,
                rows: grid,
                bbox,
            };
            return Some(Block {
                block_type: BlockType::Table,
                text: crate::table::table_chunk_text(&g, "", ""),
                bbox,
                page,
            });
        }
        // Not a genuine data table → keep the content as prose text rather than drop it, one
        // line per row and a space between cells (`strip_html` glued "Treatment" and
        // "12" of neighbouring cells into "Treatment12").
        let text = if grid.is_empty() {
            strip_html(html)
        } else {
            crate::table::grid_text(&grid)
        };
        return if text.is_empty() {
            None
        } else {
            Some(Block {
                block_type: BlockType::Text,
                text,
                bbox,
                page,
            })
        };
    }
    let text = strip_html(html);
    if text.is_empty() {
        None
    } else {
        Some(Block {
            block_type,
            text,
            bbox,
            page,
        })
    }
}

/// Walk Marker's parsed JSON tree into a flat `Vec<Block>` in document order.
/// Faithful port of `_walk_blocks` — see module docs. A block of a type the walk does not know
/// is passed over (Marker's `PageHeader`, `PageFooter`, `Figure`, …).
pub fn parse_marker_json(root: &Value) -> Vec<Block> {
    match walk(root, false) {
        Ok(blocks) => blocks,
        Err(e) => unreachable!("the Marker walk refuses no kind: {e}"),
    }
}

/// Convenience: parse a Marker JSON string into a `Vec<Block>`.
/// This is the contract the Marker sidecar client uses (stdout → blocks).
pub fn parse_marker_str(json: &str) -> Result<Vec<Block>, serde_json::Error> {
    let value: Value = serde_json::from_str(json)?;
    Ok(parse_marker_json(&value))
}

/// The kinds of the native sidecar's tree that hold blocks and carry no text of their own: the
/// root and its pages (`to_marker_json`: Document → Page → leaf blocks).
const NATIVE_STRUCTURE: [&str; 2] = ["Document", "Page"];

/// The native sidecar's tree (`scripts/archon_pdf_native/output.py`, `to_marker_json`) into
/// blocks: the Marker walk, except that a block of a kind the walk does not know is refused, not
/// passed over. The sidecar writes a closed set of kinds, so such a block
/// means the sidecar is newer than this binary; passed over, its words would be lost with every gate
/// green (866 `TableText` blocks would have been, had v1.2 run with a binary built before that
/// kind). The blocks are the Marker walk's whenever nothing is refused.
pub fn parse_native_json(root: &Value) -> Result<Vec<Block>, UnknownBlockKind> {
    walk(root, true)
}

/// [`parse_native_json`] over the sidecar's stdout.
pub fn parse_native_str(json: &str) -> Result<Vec<Block>, NativeTreeError> {
    let value: Value = serde_json::from_str(json).map_err(NativeTreeError::Json)?;
    parse_native_json(&value).map_err(NativeTreeError::UnknownKind)
}

/// A block of the native sidecar's tree whose kind this binary does not know: the kind
/// as written (empty when the block has none), the block's id, the page the walk was on
/// (1-indexed) and the start of its text.
#[derive(Debug, Clone, PartialEq)]
pub struct UnknownBlockKind {
    pub kind: String,
    pub id: Option<String>,
    pub page: u32,
    pub text: String,
}

impl UnknownBlockKind {
    fn of(node: &Value, kind: &str, page: u32) -> Self {
        let html = node.get("html").and_then(Value::as_str).unwrap_or("");
        Self {
            kind: kind.to_string(),
            id: node.get("id").and_then(Value::as_str).map(str::to_string),
            page,
            text: strip_html(html).chars().take(80).collect(),
        }
    }
}

impl std::fmt::Display for UnknownBlockKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind.as_str() {
            "" => write!(f, "a block with no kind")?,
            k => write!(f, "a block of kind {k:?}")?,
        }
        write!(
            f,
            " that this archon does not know (block {}, page {}: {:?}); its words are not dropped, \
             the document fails: build archon from the sidecar's commit, or teach \
             crates/archon-ingest-ext/src/marker.rs the kind",
            self.id.as_deref().unwrap_or("without an id"),
            self.page,
            self.text
        )
    }
}

impl std::error::Error for UnknownBlockKind {}

/// Why the native sidecar's stdout gives no blocks: it is not JSON, or its tree holds a block of
/// a kind this binary does not know.
#[derive(Debug)]
pub enum NativeTreeError {
    Json(serde_json::Error),
    UnknownKind(UnknownBlockKind),
}

impl std::fmt::Display for NativeTreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "pdf-native json parse failed: {e}"),
            Self::UnknownKind(k) => write!(f, "pdf-native sidecar wrote {k}"),
        }
    }
}

impl std::error::Error for NativeTreeError {}

/// The walk both routes share. `refuse_unknown` (the native route): a block whose type is neither
/// a text type nor `Document`/`Page` ends the walk with that block named.
fn walk(root: &Value, refuse_unknown: bool) -> Result<Vec<Block>, UnknownBlockKind> {
    let page_re = Regex::new(r"^/page/(\d+)/").expect("static page-id regex");
    let mut blocks: Vec<Block> = Vec::new();
    // Stack of (node, current_page). Start at page 1 (reference default).
    let mut stack: Vec<(&Value, u32)> = vec![(root, 1)];

    while let Some((node, cur_page)) = stack.pop() {
        let bt = node.get("block_type").and_then(Value::as_str).unwrap_or("");

        // Track the current page from `Page` blocks (0-indexed id → 1-indexed page).
        let mut page = cur_page;
        if bt == "Page"
            && let Some(id) = node.get("id").and_then(Value::as_str)
            && let Some(caps) = page_re.captures(id)
            && let Ok(n) = caps[1].parse::<u32>()
        {
            page = n + 1;
        }

        // Emit text-bearing blocks with a bbox (Table blocks become [TABLE] chunks).
        match block_type_from_str(bt) {
            Some(block_type) => {
                let html = node.get("html").and_then(Value::as_str).unwrap_or("");
                let pre_gated = node.get("gated").and_then(Value::as_bool).unwrap_or(false);
                if let Some(bbox) = node.get("bbox").and_then(parse_bbox)
                    && let Some(block) = build_block(block_type, html, bbox, page, pre_gated)
                {
                    blocks.push(block);
                }
            }
            None if refuse_unknown && !NATIVE_STRUCTURE.contains(&bt) => {
                return Err(UnknownBlockKind::of(node, bt, page));
            }
            None => {}
        }

        // Push children reversed so they pop (and emit) in document order.
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children.iter().rev() {
                stack.push((child, page));
            }
        }
    }

    Ok(blocks)
}

/// Marker block types that are image regions (no text). `Figure`/`Picture` are Marker's figure
/// types; `Image` covers other renderers.
fn is_figure_block(s: &str) -> bool {
    matches!(s, "Figure" | "Picture" | "Image")
}

/// Walk Marker's JSON tree collecting figure/picture regions (page + bbox) for the opt-in
/// figure-region VLM path. Deliberately INDEPENDENT of [`parse_marker_json`] (which drops non-text
/// blocks and must stay byte-identical for chunk parity) — same tree, same 1-indexed page tracking,
/// but it emits image regions instead of text blocks.
pub fn parse_marker_figures(root: &Value) -> Vec<FigureRegion> {
    let page_re = Regex::new(r"^/page/(\d+)/").expect("static page-id regex");
    let mut figures: Vec<FigureRegion> = Vec::new();
    let mut stack: Vec<(&Value, u32)> = vec![(root, 1)];

    while let Some((node, cur_page)) = stack.pop() {
        let bt = node.get("block_type").and_then(Value::as_str).unwrap_or("");

        let mut page = cur_page;
        if bt == "Page"
            && let Some(id) = node.get("id").and_then(Value::as_str)
            && let Some(caps) = page_re.captures(id)
            && let Ok(n) = caps[1].parse::<u32>()
        {
            page = n + 1;
        }

        if is_figure_block(bt)
            && let Some(bbox) = node.get("bbox").and_then(parse_bbox)
        {
            figures.push(FigureRegion { page, bbox });
        }

        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children.iter().rev() {
                stack.push((child, page));
            }
        }
    }

    figures
}

/// Convenience: parse a Marker JSON string into a `Vec<FigureRegion>`.
pub fn parse_marker_figures_str(json: &str) -> Result<Vec<FigureRegion>, serde_json::Error> {
    let value: Value = serde_json::from_str(json)?;
    Ok(parse_marker_figures(&value))
}

#[cfg(test)]
#[path = "marker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "marker_native_tests.rs"]
mod native_tests;
