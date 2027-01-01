//! The element layer `doc_elements`: `corpus-index build-elements` (tables from
//! Table blocks, figures from the placements the ingest recorded from the native sidecar, or for a
//! document without them the figure-placement folder) and `dump-elements`. Split out of
//! `corpus_index.rs`.

use anyhow::{Result, anyhow, bail};
use archon_docs::pdf_native_source::PdfNativeSource;

use super::corpus_index::open_db;

/// `corpus-index build-elements (--doc <id> | --all) [--figures <dir>]`.
pub(crate) fn build_elements(doc: Option<String>, all: bool, figures: String) -> Result<()> {
    use archon_knowledge::{elements, paragraphs};
    let (db, path) = open_db()?;
    let ids: Vec<String> = match (doc, all) {
        (Some(id), _) => vec![id],
        (None, true) => paragraphs::ingested_document_ids(&db).map_err(|e| anyhow!("{e}"))?,
        (None, false) => bail!("build-elements: pass --doc <id> or --all"),
    };
    if ids.is_empty() {
        bail!("build-elements: no Ingested documents — nothing to build is not a success");
    }
    let figures_dir = std::path::PathBuf::from(figures);
    let (
        mut docs,
        mut tables,
        mut tskip,
        mut figs,
        mut fig_nocap,
        mut tab_nocap,
        mut changed,
        mut nofile,
    ) = (
        0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize,
    );
    let (mut notes, mut parts) = (0usize, 0usize);
    let mut from_store = 0usize;
    let mut skip_lines: Vec<String> = Vec::new();
    for id in &ids {
        let fpath = figures_dir.join(format!("{id}.jsonl"));
        let stored = elements::figure_inputs_from_store(&db, id).map_err(|e| anyhow!("{e}"))?;
        from_store += usize::from(stored.is_some());
        let inputs: Vec<elements::FigureInput> = if let Some(stored) = stored {
            stored
        } else if fpath.is_file() {
            std::fs::read_to_string(&fpath)?
                .lines()
                .filter(|l| l.starts_with('{'))
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .filter(|v| v.get("skip").map(|s| s.is_null()).unwrap_or(false))
                .filter_map(|v| {
                    let b = v.get("bbox")?.as_array()?;
                    if b.len() != 4 {
                        return None;
                    }
                    Some(elements::FigureInput {
                        page: v.get("page")?.as_u64()? as u32,
                        bbox: [
                            b[0].as_f64()? as f32,
                            b[1].as_f64()? as f32,
                            b[2].as_f64()? as f32,
                            b[3].as_f64()? as f32,
                        ],
                        area_share: v.get("area_share").and_then(|a| a.as_f64()).unwrap_or(0.0)
                            as f32,
                        xref: v.get("xref").and_then(|x| x.as_i64()).unwrap_or(-1),
                    })
                })
                .collect()
        } else {
            nofile += 1;
            eprintln!(
                "build-elements: WARNING no figure placements for {id} (none recorded by its ingest, no {}): \
                 tables only",
                fpath.display()
            );
            Vec::new()
        };
        let s = elements::build_document(&db, Some(&path), id, &inputs)
            .map_err(|e| anyhow!("build-elements {id}: {e}"))?;
        docs += 1;
        tables += s.tables;
        tskip += s.tables_skipped;
        figs += s.figures;
        fig_nocap += s.figures_without_caption;
        tab_nocap += s.tables_without_caption;
        notes += s.table_notes;
        parts += s.parts.len();
        changed += usize::from(s.changed);
        for line in s.skips {
            skip_lines.push(format!("{id}: {line}"));
        }
        if docs % 50 == 0 {
            eprintln!("build-elements: {docs}/{} documents", ids.len());
        }
    }
    if nofile > 0 {
        eprintln!(
            "build-elements: figure placements. {}",
            PdfNativeSource::recorded_by_hybrid("<document id>")
        );
    }
    for line in &skip_lines {
        eprintln!("build-elements: skipped {line}");
    }
    println!(
        "build-elements: {docs} document(s); tables {tables} (skipped {tskip}, {tab_nocap} without caption); \
         figures {figs} ({fig_nocap} without caption); table notes {notes}; parts {parts}; \
         figures from the ingest's placements for {from_store} document(s), from {} for {}, none for {nofile}; id set changed for {changed} document(s); total rows now {}",
        figures_dir.display(),
        docs - from_store - nofile,
        elements::count_rows(&db).map_err(|e| anyhow!("{e}"))?
    );
    Ok(())
}

/// `corpus-index dump-elements --doc <id>`.
pub(crate) fn dump_elements(doc: String) -> Result<()> {
    use archon_knowledge::elements;
    let (db, _path) = open_db()?;
    let rows = elements::list_document(&db, &doc).map_err(|e| anyhow!("{e}"))?;
    // Each element's paragraph parts (caption rows and notes): the annotator shows
    // them as context beside a caption or note.
    let mut params = std::collections::BTreeMap::new();
    params.insert("did".to_string(), cozo::DataValue::from(doc.as_str()));
    let part_rows = db
        .run_script(
            "?[element_id, part, ord, para_id] := *doc_element_parts{element_id, part, ord, para_id, document_id}, \
             document_id = $did :order element_id, part, ord",
            params,
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("dump-elements parts: {e}"))?;
    let mut parts: std::collections::BTreeMap<String, Vec<serde_json::Value>> = Default::default();
    for p in &part_rows.rows {
        parts
            .entry(p[0].get_str().unwrap_or("").to_string())
            .or_default()
            .push(serde_json::json!({
                "part": p[1].get_str(), "ord": p[2].get_int(), "para_id": p[3].get_str(),
            }));
    }
    for r in &rows {
        println!(
            "{}",
            serde_json::json!({
                "element_id": r.element_id, "document_id": r.document_id, "kind": r.kind,
                "page": r.page, "bbox": r.bbox_json, "chunk_id": r.chunk_id,
                "block_idx": r.block_idx, "text_sha256": r.text_sha256,
                "caption_para_id": r.caption_para_id, "owner_para_id": r.owner_para_id,
                "caption_text": r.caption_text, "source": r.source,
                "derivation_version": r.derivation_version,
                "parts": parts.get(&r.element_id).cloned().unwrap_or_default(),
            })
        );
    }
    eprintln!("dump-elements: {} rows for {doc}", rows.len());
    if let Some(note) = no_figures_note(&db, &doc, &rows)? {
        eprintln!("dump-elements: {note}");
    }
    Ok(())
}

/// What to say of a PDF without a figure among its elements because its ingest recorded no figure
/// placements; `None` when it did, when the figures came from a folder, and for a document that is
/// no PDF.
fn no_figures_note(
    db: &cozo::DbInstance,
    doc: &str,
    rows: &[archon_knowledge::elements::ElementRow],
) -> Result<Option<String>> {
    let is_pdf = archon_docs::store::get_doc_source(db, doc)?
        .is_some_and(|d| d.media_type == "application/pdf");
    if !is_pdf || rows.iter().any(|r| r.kind == "figure") {
        return Ok(None);
    }
    let placed = archon_knowledge::elements::figure_inputs_from_store(db, doc);
    Ok(placed.map_err(|e| anyhow!("{e}"))?.is_none().then(|| {
        format!(
            "no figure is listed, and a table may be missing: the ingest of this PDF recorded no \
             figure placements. {}",
            PdfNativeSource::recorded_by_hybrid(doc)
        )
    }))
}

#[cfg(test)]
#[path = "corpus_index_elements_tests.rs"]
mod tests;
