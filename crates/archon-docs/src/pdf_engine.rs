//! Which engine read a stored PDF. The extraction record that seals a document's chunks names the
//! tool that made them (`tool_name`), so nothing more is stored and an older store needs no change:
//! a PDF that went through the native extractor has `pdf-native/<engine>` there. Versions before
//! that wrote `pdf-native` alone, and for such a document the engine is not known.

use std::collections::BTreeMap;
use std::fmt;

use anyhow::Result;
use archon_policy::PdfNativeEngine;
use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::block_chunking::{COORD_MARKER, COORD_PDF_NATIVE};
use crate::models::{DocumentStatus, SourceDocument};

const ENGINES: [(PdfNativeEngine, &str); 3] = [
    (PdfNativeEngine::Tsv, "pdf-native/tsv"),
    (PdfNativeEngine::Hybrid, "pdf-native/hybrid"),
    (PdfNativeEngine::Pymupdf, "pdf-native/pymupdf"),
];
const MARKER: &str = "marker";
const PLAIN_TEXT: &str = "poppler";
/// The tool of a PDF whose only text was read from its page images.
pub(crate) const IMAGE_TEXT: &str = "image-ocr";

/// What read the text of a PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PdfEngine {
    /// An engine of the native extractor, by its name in the policy.
    Native(&'static str),
    Marker,
    /// `pdftotext` alone: the native extractor was off or failed, or did not exist yet.
    PlainText,
    ImageText,
    Unknown,
}

impl PdfEngine {
    fn of(tool_name: &str) -> Self {
        let native = ENGINES.iter().find(|(_, tool)| *tool == tool_name);
        match (native, tool_name) {
            (Some((engine, _)), _) => Self::Native(engine.as_str()),
            (_, MARKER) => Self::Marker,
            (_, PLAIN_TEXT) => Self::PlainText,
            (_, IMAGE_TEXT) => Self::ImageText,
            _ => Self::Unknown,
        }
    }

    /// Whether this is an engine that a policy chooses.
    fn is_chosen(self) -> bool {
        matches!(self, Self::Native(_) | Self::Marker)
    }
}

impl fmt::Display for PdfEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Native(name) => name,
            Self::Marker => "Marker",
            Self::PlainText => "none (plain text of pdftotext, without boxes)",
            Self::ImageText => "none (text recognized in the page images)",
            Self::Unknown => "unknown (stored by another version of archon)",
        })
    }
}

/// The tool name for the extraction record of a PDF whose blocks have the coordinates `coord`.
pub(crate) fn tool_name(coord: &str, engine: PdfNativeEngine) -> &'static str {
    match coord {
        COORD_MARKER => MARKER,
        COORD_PDF_NATIVE => {
            let known = ENGINES.iter().find(|(e, _)| *e == engine);
            known.map_or("pdf-native", |(_, tool)| tool)
        }
        _ => PLAIN_TEXT,
    }
}

/// The engine of `document`; `None` for one that is no PDF and for a PDF that is not read yet.
pub fn engine_of(db: &DbInstance, document: &SourceDocument) -> Result<Option<PdfEngine>> {
    let tools = tool_names(db, Some(&document.document_id))?;
    Ok(engine(document, &tools))
}

/// How many of `documents` each engine read.
pub(crate) fn count(
    db: &DbInstance,
    documents: &[SourceDocument],
) -> Result<BTreeMap<PdfEngine, usize>> {
    let tools = tool_names(db, None)?;
    let mut counts = BTreeMap::new();
    for engine in documents.iter().filter_map(|d| engine(d, &tools)) {
        *counts.entry(engine).or_default() += 1;
    }
    Ok(counts)
}

fn engine(document: &SourceDocument, tools: &BTreeMap<String, String>) -> Option<PdfEngine> {
    if document.media_type != "application/pdf" {
        return None;
    }
    match tools.get(&document.document_id) {
        Some(tool) => Some(PdfEngine::of(tool)),
        None => matches!(
            document.status,
            DocumentStatus::Ingested | DocumentStatus::Processing | DocumentStatus::Processed
        )
        .then_some(PdfEngine::Unknown),
    }
}

/// The tool of the newest extraction record of each document, or of `document_id` alone.
fn tool_names(db: &DbInstance, document_id: Option<&str>) -> Result<BTreeMap<String, String>> {
    let mut params = BTreeMap::new();
    let one = document_id.map_or("", |id| {
        params.insert("did".into(), DataValue::from(id));
        "document_id = $did, "
    });
    let query = format!(
        "?[document_id, created_at, tool_name] := {one}\
         *doc_artifacts{{document_id, artifact_type: 'ocr_text', created_at, provenance_record_id}}, \
         *prov_records{{record_id: provenance_record_id, tool_name}} \
         :order created_at"
    );
    let result = crate::cozo_retry::run_script_guarded(
        db,
        &query,
        params,
        ScriptMutability::Immutable,
        "list the extraction tools of the documents",
    );
    let rows = match result {
        Ok(result) => result.rows,
        // A store in which no document was read yet.
        Err(e)
            if e.to_string()
                .contains(crate::errors::COZO_RELATION_NOT_FOUND) =>
        {
            return Ok(BTreeMap::new());
        }
        Err(e) => return Err(e.context("list the extraction tools of the documents failed")),
    };
    let text = |value: &DataValue| value.get_str().unwrap_or_default().to_string();
    Ok(rows
        .iter()
        .map(|row| (text(&row[0]), text(&row[2])))
        .collect())
}

/// What `docs status` says of the engines in `counts`: how many PDFs each read, and, when the
/// policy's choice was not the same for all, that it was not. Nothing for a store without PDFs.
pub fn status_lines(counts: &BTreeMap<PdfEngine, usize>) -> Vec<String> {
    if counts.is_empty() {
        return Vec::new();
    }
    let each: Vec<_> = counts.iter().map(|(e, n)| format!("{n} {e}")).collect();
    let mut lines = vec![format!("PDF engines:     {}", each.join(", "))];
    if counts.keys().filter(|engine| engine.is_chosen()).count() > 1 {
        lines.push(
            "  More than one engine read the PDFs of this store. `archon docs show <id>` names the \
             engine of a document; `archon docs reprocess <id>` reads it with the one of the policy."
                .to_string(),
        );
    }
    lines
}

#[cfg(test)]
#[path = "pdf_engine_tests.rs"]
mod tests;
