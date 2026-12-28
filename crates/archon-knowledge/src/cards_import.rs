//! Study cards: writing. A bundle that passes every check replaces the document's card rows
//! (delete + put, so an import is idempotent per document), and its numeric anchors with a word-tight box
//! become `statistic` elements; clearing removes the same rows.
//!
//! The document's `card_relevance` row was written on the card the store held. An import whose
//! `card_json` differs from the stored one by any byte drops it (the bytes are what the row's `card_sha256`
//! hashes, so the row could no longer be re-imported against the new card); an import of the same bytes
//! keeps it. With no stored card, a row there (an orphan) is left as it is: `card-coverage` counts it
//! by its `card_sha256`, current if it names the new card, stale if not. Clearing a document drops
//! its row with the card.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cozo::{DataValue, DbInstance, ScriptMutability};

use crate::cards::{
    Bundle, DERIVATION_VERSION, ensure_card_schema, missing_card_relations, run_ro, sha256_hex,
};
use crate::cards_texts::DocTexts;
use crate::cards_verify::{VerifiedAnchor, check_bundle, verify};
use crate::elements;
use crate::errors::KnowledgeError;

type Result<T> = std::result::Result<T, KnowledgeError>;

// --- writing ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ImportStats {
    pub anchors: usize,
    pub results: usize,
    pub statistics: usize,
    pub removed_before: usize,
    /// The document's `card_relevance` rows this import dropped: 1 when it replaced a card of other bytes
    /// that had one.
    pub relevance_dropped: usize,
    pub refused: Vec<String>,
}

/// What removing a document's card took: its card rows (0 or 1) and its `card_relevance` rows (0 or 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleared {
    pub cards: usize,
    pub relevance: usize,
}

fn guard_config(db_path: Option<&Path>) -> archon_cozo::CozoGuardConfig {
    let mut config = archon_cozo::CozoGuardConfig::default();
    if let Some(p) = db_path {
        config.write_lock_path = Some(archon_cozo::write_lock_path_for_db(p));
    }
    config
}

pub(crate) fn run_guarded(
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

fn opt_f(v: Option<f64>) -> DataValue {
    v.map(DataValue::from).unwrap_or(DataValue::Null)
}

/// The store's `study_cards.card_json` of a document, byte for byte; None when it has no card. The caller
/// knows `study_cards` exists.
pub(crate) fn stored_card_json(db: &DbInstance, document_id: &str) -> Result<Option<String>> {
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(document_id));
    Ok(run_ro(
        db,
        "?[card_json] := *study_cards{document_id, card_json}, document_id = $did",
        p,
        "study_cards card_json",
    )?
    .rows
    .first()
    .and_then(|r| r[0].get_str())
    .map(str::to_string))
}

/// Remove a document's card rows and statistic elements and, when `drop_relevance`, its `card_relevance`
/// row (first, so a run stopped half-way never leaves a row beside a card it was not written on). The
/// `:rm` takes the key only, so it works on old and new `card_relevance` rows alike.
fn remove_document(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
    drop_relevance: bool,
) -> Result<Cleared> {
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(document_id));
    let mut relevance = 0;
    if drop_relevance && !missing_card_relations(db)?.contains(&"card_relevance") {
        relevance = run_ro(
            db,
            "?[d] := *card_relevance{document_id: d}, d = $did",
            p.clone(),
            "count card_relevance",
        )?
        .rows
        .len();
        run_guarded(
            db,
            db_path,
            "?[document_id] := *card_relevance{document_id}, document_id = $did :rm card_relevance {document_id}",
            p.clone(),
            "rm card_relevance",
        )?;
    }
    let before = run_ro(
        db,
        "?[d] := *study_cards{document_id: d}, d = $did",
        p.clone(),
        "count study_cards",
    )?
    .rows
    .len();
    run_guarded(
        db,
        db_path,
        "?[document_id] := *study_cards{document_id}, document_id = $did :rm study_cards {document_id}",
        p.clone(),
        "rm study_cards",
    )?;
    run_guarded(
        db,
        db_path,
        "?[result_id] := *card_results{result_id, document_id}, document_id = $did :rm card_results {result_id}",
        p.clone(),
        "rm card_results",
    )?;
    run_guarded(
        db,
        db_path,
        "?[anchor_id] := *card_anchors{anchor_id, document_id}, document_id = $did :rm card_anchors {anchor_id}",
        p.clone(),
        "rm card_anchors",
    )?;
    run_guarded(
        db,
        db_path,
        "?[element_id] := *doc_elements{element_id, document_id, kind}, document_id = $did, kind = 'statistic' \
         :rm doc_elements {element_id}",
        p,
        "rm statistic elements",
    )?;
    Ok(Cleared {
        cards: before,
        relevance,
    })
}

/// Verify a bundle against the store's texts and write it (idempotent per document). A bundle with any
/// failing check writes nothing and returns its reasons in `refused`.
pub fn import_bundle(
    db: &DbInstance,
    db_path: Option<&Path>,
    bundle: &Bundle,
    texts: &DocTexts,
) -> Result<ImportStats> {
    ensure_card_schema(db)?;
    elements::ensure_elements_schema(db)?;
    let mut stats = ImportStats {
        refused: check_bundle(bundle),
        ..Default::default()
    };
    if bundle.document_id != texts.document_id {
        stats.refused.push(format!(
            "texts are for {}, the bundle is for {}",
            texts.document_id, bundle.document_id
        ));
    }
    let (verified, bad) = verify(bundle, texts);
    stats.refused.extend(bad);
    if !stats.refused.is_empty() {
        return Ok(stats);
    }
    let by_path: BTreeMap<&str, &VerifiedAnchor> = verified
        .iter()
        .map(|v| (v.field_path.as_str(), v))
        .collect();
    let did = bundle.document_id.as_str();
    let run_id = bundle.provenance.run_id.as_str();
    let card_json = bundle.card.to_string();
    // A card of other bytes drops the relevance row written on the stored one (module doc).
    let changed = stored_card_json(db, did)?.is_some_and(|stored| stored != card_json);
    let removed = remove_document(db, db_path, did, changed)?;
    stats.removed_before = removed.cards;
    stats.relevance_dropped = removed.relevance;
    let mut p = BTreeMap::new();
    p.insert(
        "rows".to_string(),
        DataValue::List(vec![DataValue::List(vec![
            DataValue::from(did),
            DataValue::from(bundle.schema_version.as_str()),
            DataValue::from(card_json.as_str()),
            DataValue::from(bundle.verdict.complete),
            DataValue::from(bundle.verdict.values),
            DataValue::from(bundle.verdict.rejected),
            DataValue::from(bundle.verdict.folds),
            DataValue::from(bundle.results.len() as i64),
            DataValue::from(verified.len() as i64),
            DataValue::from(bundle.provenance.model.as_str()),
            DataValue::from(bundle.provenance.prompt_sha256.as_str()),
            DataValue::from(bundle.provenance.schema_sha256.as_str()),
            DataValue::from(bundle.provenance.vocab_sha256.as_str()),
            DataValue::from(run_id),
            DataValue::from(DERIVATION_VERSION),
        ])]),
    );
    run_guarded(
        db,
        db_path,
        "?[document_id, schema_version, card_json, complete, n_values, n_rejected, folds, n_results, n_anchors, model, \
         prompt_sha256, schema_sha256, vocab_sha256, run_id, derivation_version] <- $rows \
         :put study_cards { document_id => schema_version, card_json, complete, n_values, n_rejected, folds, n_results, \
         n_anchors, model, prompt_sha256, schema_sha256, vocab_sha256, run_id, derivation_version }",
        p,
        "put study_cards",
    )?;
    let anchor_rows: Vec<DataValue> = verified
        .iter()
        .map(|v| {
            DataValue::List(vec![
                DataValue::from(v.anchor_id.as_str()),
                DataValue::from(did),
                DataValue::from(v.field_path.as_str()),
                DataValue::from(v.kind.as_str()),
                DataValue::from(v.para_id.as_str()),
                DataValue::from(v.element_id.as_str()),
                DataValue::from(v.text_sha256.as_str()),
                DataValue::from(v.quote.as_str()),
                DataValue::from(v.quote_sha256.as_str()),
                DataValue::from(v.chunk_id.as_str()),
                DataValue::from(v.byte_start),
                DataValue::from(v.byte_end),
                DataValue::from(v.cell_json.as_str()),
                DataValue::from(v.page as i64),
                DataValue::from(v.bbox_json.as_str()),
                DataValue::from(v.bbox_kind.as_str()),
                DataValue::from(v.fold.as_str()),
                DataValue::from(run_id),
            ])
        })
        .collect();
    for batch in anchor_rows.chunks(1000) {
        let mut p = BTreeMap::new();
        p.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        run_guarded(
            db,
            db_path,
            "?[anchor_id, document_id, field_path, kind, para_id, element_id, text_sha256, quote, quote_sha256, chunk_id, \
             byte_start, byte_end, cell_json, page, bbox_json, bbox_kind, fold, run_id] <- $rows \
             :put card_anchors { anchor_id => document_id, field_path, kind, para_id, element_id, text_sha256, quote, \
             quote_sha256, chunk_id, byte_start, byte_end, cell_json, page, bbox_json, bbox_kind, fold, run_id }",
            p,
            "put card_anchors",
        )?;
    }
    stats.anchors = verified.len();
    let result_rows: Vec<DataValue> = bundle
        .results
        .iter()
        .map(|r| {
            let aid = by_path
                .get(r.anchor_path.as_str())
                .map(|v| v.anchor_id.as_str())
                .unwrap_or("");
            DataValue::List(vec![
                DataValue::from(format!("{did}:{}", r.result_id).as_str()),
                DataValue::from(did),
                DataValue::from(r.result_id.as_str()),
                DataValue::from(r.study_id.as_str()),
                DataValue::from(
                    serde_json::to_string(&r.cond_ids)
                        .unwrap_or_default()
                        .as_str(),
                ),
                DataValue::from(r.quantity.as_str()),
                DataValue::from(r.measure.as_str()),
                DataValue::from(r.metric_as_written.as_str()),
                DataValue::from(r.value_text.as_str()),
                opt_f(r.value),
                opt_f(r.value_low),
                opt_f(r.value_high),
                DataValue::from(r.unit.as_str()),
                DataValue::from(r.unit_as_written.as_str()),
                DataValue::from(r.aggregate.as_str()),
                DataValue::from(r.spread.to_string().as_str()),
                DataValue::from(r.n_text.as_str()),
                DataValue::from(r.source.as_str()),
                DataValue::from(r.headline),
                DataValue::from(r.approx),
                DataValue::from(r.derived),
                DataValue::from(r.derivation.to_string().as_str()),
                DataValue::from(aid),
                DataValue::from(run_id),
            ])
        })
        .collect();
    for batch in result_rows.chunks(1000) {
        let mut p = BTreeMap::new();
        p.insert("rows".to_string(), DataValue::List(batch.to_vec()));
        run_guarded(
            db,
            db_path,
            "?[result_id, document_id, local_id, study_id, cond_ids_json, quantity, measure, metric_as_written, value_text, \
             value, value_low, value_high, unit, unit_as_written, aggregate, spread_json, n_text, source, headline, approx, \
             derived, derivation_json, anchor_id, run_id] <- $rows \
             :put card_results { result_id => document_id, local_id, study_id, cond_ids_json, quantity, measure, \
             metric_as_written, value_text, value, value_low, value_high, unit, unit_as_written, aggregate, spread_json, \
             n_text, source, headline, approx, derived, derivation_json, anchor_id, run_id }",
            p,
            "put card_results",
        )?;
    }
    stats.results = result_rows.len();
    // Statistic elements: numeric anchors with a word-tight box only (the box must round-trip).
    let mut seen = BTreeSet::new();
    let mut el_rows = Vec::new();
    for v in verified
        .iter()
        .filter(|v| v.numeric && v.bbox_kind == "word")
    {
        let Some(b) = v.bbox else { continue };
        // The element is the number: its text hash is the value's, its box the value's word box.
        // The element's text is what its box shows: the printed token when the number is glued to
        // punctuation, else the number as written.
        let shown = if !v.box_text.is_empty() {
            &v.box_text
        } else {
            &v.value_text
        };
        let text_sha = if shown.is_empty() {
            v.quote_sha256.clone()
        } else {
            sha256_hex(shown.as_bytes())
        };
        let eid = elements::element_id(&texts.doc_sha256, "statistic", v.page, b, &text_sha);
        if !seen.insert(eid.clone()) {
            continue;
        }
        el_rows.push(DataValue::List(vec![
            DataValue::from(eid.as_str()),
            DataValue::from(did),
            DataValue::from("statistic"),
            DataValue::from(v.page as i64),
            DataValue::from(v.bbox_json.as_str()),
            DataValue::from(v.chunk_id.as_str()),
            DataValue::from(v.block_idx),
            DataValue::from(text_sha.as_str()),
            DataValue::from(""),
            DataValue::from(v.owner_para_id.as_str()),
            DataValue::from(""),
            DataValue::from(format!("card:{}", v.anchor_id).as_str()),
            DataValue::from(DERIVATION_VERSION),
        ]));
    }
    if !el_rows.is_empty() {
        let mut p = BTreeMap::new();
        p.insert("rows".to_string(), DataValue::List(el_rows.clone()));
        run_guarded(
            db,
            db_path,
            "?[element_id, document_id, kind, page, bbox_json, chunk_id, block_idx, text_sha256, caption_para_id, \
             owner_para_id, caption_text, source, derivation_version] <- $rows \
             :put doc_elements { element_id => document_id, kind, page, bbox_json, chunk_id, block_idx, text_sha256, \
             caption_para_id, owner_para_id, caption_text, source, derivation_version }",
            p,
            "put statistic elements",
        )?;
    }
    stats.statistics = el_rows.len();
    Ok(stats)
}

/// Remove a document's card rows, statistic elements and `card_relevance` row; returns how
/// many card rows and relevance rows it had. A store without `card_relevance` (from before the
/// relevance table existed) clears its cards all the same.
pub fn clear_document(
    db: &DbInstance,
    db_path: Option<&Path>,
    document_id: &str,
) -> Result<Cleared> {
    let missing = missing_card_relations(db)?;
    if ["study_cards", "card_results", "card_anchors"]
        .iter()
        .any(|r| missing.contains(r))
    {
        return Ok(Cleared::default()); // no card was ever imported here; nothing to clear and nothing created
    }
    remove_document(db, db_path, document_id, true)
}

#[cfg(test)]
#[path = "cards_import_tests.rs"]
mod tests;
