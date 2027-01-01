//! Element layer: building one document's rows. `compute_rows` reads the block layer, the
//! paragraph layer and the figure placements; `build_document` deletes the document's rows and writes
//! them again, leaving the `statistic` rows of the study-card import alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use archon_docs::models::DocumentStatus;
use archon_docs::store;
use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::elements::{
    COLUMNS, DERIVATION_VERSION, ElementBuildStats, ElementRow, FigureInput, PartRow, bbox_json,
    element_id, ensure_elements_schema, sha256_hex, table_skip_reason,
};
use crate::elements_captions::{
    CaptionCandidate, caption_group, nearest_body, nearest_caption, table_notes,
};
use crate::errors::KnowledgeError;
use crate::paragraphs;

type Result<T> = std::result::Result<T, KnowledgeError>;

/// Compute the element rows of one Ingested document from the block layer, the paragraph
/// layer (captions and owners) and the figure placements.
pub fn compute_rows(
    db: &DbInstance,
    document_id: &str,
    figures: &[FigureInput],
) -> Result<(Vec<ElementRow>, ElementBuildStats)> {
    let source = store::get_doc_source(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?
        .ok_or_else(|| KnowledgeError::Store(format!("document not found: {document_id}")))?;
    if source.status != DocumentStatus::Ingested {
        return Err(KnowledgeError::Store(format!(
            "document {document_id} is {:?}, not Ingested",
            source.status
        )));
    }
    let chunks = store::list_chunks_for_doc(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?;
    let content: BTreeMap<&str, &str> = chunks
        .iter()
        .map(|c| (c.chunk_id.as_str(), c.content.as_str()))
        .collect();
    let blocks = store::list_chunk_blocks_for_doc(db, document_id)
        .map_err(|e| KnowledgeError::Store(e.to_string()))?;
    let paras = paragraphs::list_document(db, document_id)?;
    let candidates: Vec<CaptionCandidate> = paras
        .iter()
        .filter(|p| p.role == "caption" || p.role == "body" || p.role == "table-note")
        .map(|p| {
            let text = content
                .get(p.chunk_id.as_str())
                .and_then(|c| c.get(p.byte_start..p.byte_end))
                .unwrap_or("")
                .to_string();
            let b: Vec<f32> = serde_json::from_str(&p.bbox_json).unwrap_or_default();
            CaptionCandidate {
                para_id: p.para_id.clone(),
                page: p.page,
                bbox: if b.len() == 4 {
                    [b[0], b[1], b[2], b[3]]
                } else {
                    [0.0; 4]
                },
                text,
                role: p.role.clone(),
                ordinal: p.ordinal,
            }
        })
        .collect();

    let mut stats = ElementBuildStats::default();
    let mut rows = Vec::new();
    let mut parts: Vec<PartRow> = Vec::new();
    // (caption_para_id, owner_para_id, caption_text, has_caption, caption part indices)
    let attach =
        |page: u32, b: [f32; 4], below: bool| -> (String, String, String, bool, Vec<usize>) {
            match nearest_caption(page, b, below, &candidates) {
                Some(i) => {
                    let group = caption_group(i, &candidates);
                    let head = &candidates[group[0]];
                    let text = group
                        .iter()
                        .map(|&g| candidates[g].text.trim())
                        .collect::<Vec<_>>()
                        .join(" ");
                    (
                        head.para_id.clone(),
                        head.para_id.clone(),
                        text,
                        true,
                        group,
                    )
                }
                None => {
                    let owner = nearest_body(page, b, &candidates)
                        .map(|i| candidates[i].para_id.clone())
                        .unwrap_or_default();
                    (String::new(), owner, String::new(), false, Vec::new())
                }
            }
        };
    let mut push_parts = |element_id: &str, part: &str, idx: &[usize]| {
        for (ord, &i) in idx.iter().enumerate() {
            parts.push(PartRow {
                element_id: element_id.to_string(),
                part: part.to_string(),
                ord: ord as i64,
                para_id: candidates[i].para_id.clone(),
                document_id: document_id.to_string(),
            });
        }
    };

    // Tables: every Table block, in chunk order.
    let mut ordered_chunks: Vec<&archon_docs::models::ChunkArtifact> = chunks.iter().collect();
    ordered_chunks.sort_by_key(|c| c.chunk_index);
    for chunk in ordered_chunks {
        let mut cb = blocks.get(&chunk.chunk_id).cloned().unwrap_or_default();
        cb.sort_by_key(|b| b.block_idx);
        for b in cb.into_iter().filter(|b| b.block_type == "Table") {
            let text = chunk.content.get(b.char_start..b.char_end).ok_or_else(|| {
                KnowledgeError::Store(format!(
                    "table block {}#{} span {}..{} does not re-slice chunk content",
                    chunk.chunk_id, b.block_idx, b.char_start, b.char_end
                ))
            })?;
            if let Some(reason) = table_skip_reason(text) {
                stats.tables_skipped += 1;
                stats.skips.push(format!(
                    "table block {}#{} p{}: {reason}",
                    chunk.chunk_id, b.block_idx, b.page
                ));
                continue;
            }
            let bbox = [b.x0, b.y0, b.x1, b.y1];
            let text_sha256 = sha256_hex(text.as_bytes());
            let (caption_para_id, owner_para_id, caption_text, has_caption, group) =
                attach(b.page, bbox, false);
            if !has_caption {
                stats.tables_without_caption += 1;
            }
            stats.tables += 1;
            let eid = element_id(&source.content_hash, "table", b.page, bbox, &text_sha256);
            let notes = table_notes(b.page, bbox, &candidates);
            stats.table_notes += notes.len();
            push_parts(&eid, "caption", &group);
            push_parts(&eid, "note", &notes);
            rows.push(ElementRow {
                element_id: eid,
                document_id: document_id.to_string(),
                kind: "table".to_string(),
                page: b.page,
                bbox_json: bbox_json(bbox),
                chunk_id: chunk.chunk_id.clone(),
                block_idx: b.block_idx as i64,
                text_sha256,
                caption_para_id,
                owner_para_id,
                caption_text,
                source: "block".to_string(),
                derivation_version: DERIVATION_VERSION.to_string(),
            });
        }
    }

    // Figures: every kept placement.
    for f in figures {
        let text_sha256 = format!("xref:{}", f.xref);
        let (caption_para_id, owner_para_id, caption_text, has_caption, group) =
            attach(f.page, f.bbox, true);
        if !has_caption {
            stats.figures_without_caption += 1;
        }
        stats.figures += 1;
        let eid = element_id(&source.content_hash, "figure", f.page, f.bbox, &text_sha256);
        push_parts(&eid, "caption", &group);
        rows.push(ElementRow {
            element_id: eid,
            document_id: document_id.to_string(),
            kind: "figure".to_string(),
            page: f.page,
            bbox_json: bbox_json(f.bbox),
            chunk_id: String::new(),
            block_idx: -1,
            text_sha256,
            caption_para_id,
            owner_para_id,
            caption_text,
            source: "pymupdf".to_string(),
            derivation_version: DERIVATION_VERSION.to_string(),
        });
    }
    stats.parts = parts;
    Ok((rows, stats))
}

fn guard_config(db_path: Option<&Path>) -> archon_cozo::CozoGuardConfig {
    let mut config = archon_cozo::CozoGuardConfig::default();
    if let Some(p) = db_path {
        config.write_lock_path = Some(archon_cozo::write_lock_path_for_db(p));
    }
    config
}

fn run_guarded(
    db: &DbInstance,
    db_path: Option<&Path>,
    script: &str,
    params: BTreeMap<String, DataValue>,
    label: &str,
) -> Result<cozo::NamedRows> {
    archon_cozo::run_script_guarded(
        db,
        script,
        params,
        ScriptMutability::Mutable,
        label,
        &guard_config(db_path),
    )
    .map_err(|e| KnowledgeError::Store(format!("{label}: {e}")))
}

pub fn existing_ids(db: &DbInstance, document_id: &str) -> Result<BTreeSet<String>> {
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    // Statistic rows belong to the study-card import, not to this build.
    let out = db
        .run_script(
            "?[element_id] := *doc_elements{element_id, document_id, kind}, document_id = $did, kind != 'statistic'",
            params,
            ScriptMutability::Immutable,
        )
        .map_err(|e| KnowledgeError::Store(format!("list element ids: {e}")))?;
    Ok(out
        .rows
        .iter()
        .filter_map(|r| r[0].get_str().map(str::to_string))
        .collect())
}

/// Build (or rebuild) the element rows of one document. Idempotent.
pub fn build_document(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
    figures: &[FigureInput],
) -> Result<ElementBuildStats> {
    ensure_elements_schema(db)?;
    let (rows, mut stats) = compute_rows(db, document_id, figures)?;
    let before = existing_ids(db, document_id)?;
    let after: BTreeSet<String> = rows.iter().map(|r| r.element_id.clone()).collect();
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    run_guarded(
        db,
        db_path,
        "?[element_id] := *doc_elements{element_id, document_id, kind}, document_id = $did, kind != 'statistic' \
         :rm doc_elements { element_id }",
        params,
        "rm doc_elements (doc)",
    )?;
    let values: Vec<DataValue> = rows
        .iter()
        .map(|r| {
            DataValue::List(vec![
                DataValue::from(r.element_id.as_str()),
                DataValue::from(r.document_id.as_str()),
                DataValue::from(r.kind.as_str()),
                DataValue::from(r.page as i64),
                DataValue::from(r.bbox_json.as_str()),
                DataValue::from(r.chunk_id.as_str()),
                DataValue::from(r.block_idx),
                DataValue::from(r.text_sha256.as_str()),
                DataValue::from(r.caption_para_id.as_str()),
                DataValue::from(r.owner_para_id.as_str()),
                DataValue::from(r.caption_text.as_str()),
                DataValue::from(r.source.as_str()),
                DataValue::from(r.derivation_version.as_str()),
            ])
        })
        .collect();
    for batch in values.chunks(2000) {
        let mut params = BTreeMap::new();
        params.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        run_guarded(
            db,
            db_path,
            &format!(
                "?[{COLUMNS}] <- $rows :put doc_elements {{ element_id => document_id, kind, page, \
                 bbox_json, chunk_id, block_idx, text_sha256, caption_para_id, owner_para_id, \
                 caption_text, source, derivation_version }}"
            ),
            params,
            "put doc_elements",
        )?;
    }
    run_guarded(
        db,
        db_path,
        "?[element_id, part, ord] := *doc_element_parts{element_id, part, ord, document_id}, \
         document_id = $did :rm doc_element_parts { element_id, part, ord }",
        [("did".to_string(), DataValue::from(document_id))]
            .into_iter()
            .collect(),
        "rm doc_element_parts (doc)",
    )?;
    let part_values: Vec<DataValue> = stats
        .parts
        .iter()
        .map(|p| {
            DataValue::List(vec![
                DataValue::from(p.element_id.as_str()),
                DataValue::from(p.part.as_str()),
                DataValue::from(p.ord),
                DataValue::from(p.para_id.as_str()),
                DataValue::from(p.document_id.as_str()),
            ])
        })
        .collect();
    for batch in part_values.chunks(2000) {
        let mut params = BTreeMap::new();
        params.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        run_guarded(
            db,
            db_path,
            "?[element_id, part, ord, para_id, document_id] <- $rows \
             :put doc_element_parts { element_id, part, ord => para_id, document_id }",
            params,
            "put doc_element_parts",
        )?;
    }
    stats.rows_removed = before.len();
    stats.changed = before != after;
    Ok(stats)
}
