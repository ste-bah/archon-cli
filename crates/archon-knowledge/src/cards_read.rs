//! Study cards: the reads behind `card-coverage` and `dump-cards`. Neither writes; a store
//! without the card relations reads as one without cards. Coverage also counts the `card_relevance` rows:
//! of the cards, those with a row written on that card (current), with a row written on another card or
//! on one it does not record (stale), and with none (missing); and the rows whose document has no card
//! (orphan).

use std::collections::BTreeMap;

use cozo::{DataValue, DbInstance};

use crate::cards::{missing_card_relations, run_ro, sha256_hex};
use crate::cards_relevance::relevance_card_shas;
use crate::errors::KnowledgeError;
use crate::paragraphs;

type Result<T> = std::result::Result<T, KnowledgeError>;

#[derive(Clone, Debug, Default)]
pub struct Coverage {
    pub documents: usize,
    pub cards: usize,
    pub complete: usize,
    pub incomplete: usize,
    pub missing: usize,
    /// Cards with a `card_relevance` row written on them: its `card_sha256` is the sha256 of the card's
    /// `card_json`.
    pub relevance: usize,
    /// Cards whose `card_relevance` row was written on another card, or does not record its card (a row of
    /// the older relation, `card_sha256` "").
    pub relevance_stale: usize,
    /// `card_relevance` rows whose document has no card.
    pub relevance_orphan: usize,
    /// Cards with no `card_relevance` row.
    pub relevance_missing: usize,
}

/// Ingested documents vs card rows and relevance rows, corpus-wide or for one document. The relevance rows
/// are counted for the cards of those documents; an orphan is counted for any document (restricted to the
/// one document when one is given).
pub fn coverage(db: &DbInstance, document_id: Option<&str>) -> Result<Coverage> {
    let ids: Vec<String> = match document_id {
        Some(d) => vec![d.to_string()],
        None => paragraphs::ingested_document_ids(db)?,
    };
    // document -> (complete, sha256 of card_json)
    let mut cards: BTreeMap<String, (bool, String)> = BTreeMap::new();
    if !missing_card_relations(db)?.contains(&"study_cards") {
        let query = "?[document_id, complete, card_json] := \
                     *study_cards{document_id, complete, card_json}";
        for r in run_ro(db, query, BTreeMap::new(), "cards")?.rows {
            if let (Some(d), Some(complete), Some(json)) =
                (r[0].get_str(), r[1].get_bool(), r[2].get_str())
            {
                cards.insert(d.to_string(), (complete, sha256_hex(json.as_bytes())));
            }
        }
    }
    let relevance = relevance_card_shas(db)?;
    let mut c = Coverage {
        documents: ids.len(),
        relevance_orphan: relevance
            .keys()
            .filter(|d| !cards.contains_key(*d))
            .filter(|d| document_id.is_none_or(|one| one == d.as_str()))
            .count(),
        ..Default::default()
    };
    for d in &ids {
        match (cards.get(d), relevance.get(d)) {
            (Some((_, card)), Some(row)) if row == card => c.relevance += 1,
            (Some(_), Some(_)) => c.relevance_stale += 1,
            (Some(_), None) => c.relevance_missing += 1,
            (None, _) => {}
        }
        match cards.get(d).map(|(complete, _)| *complete) {
            Some(true) => {
                c.cards += 1;
                c.complete += 1
            }
            Some(false) => {
                c.cards += 1;
                c.incomplete += 1
            }
            None => c.missing += 1,
        }
    }
    Ok(c)
}

/// One document's card row (card_json and counts) and its anchors, for `dump-cards`.
pub fn dump_document(
    db: &DbInstance,
    document_id: &str,
) -> Result<(Option<serde_json::Value>, Vec<serde_json::Value>)> {
    let missing = missing_card_relations(db)?;
    if missing.contains(&"study_cards") || missing.contains(&"card_anchors") {
        // `card_relevance` is not read here: a store without that relation dumps empty
        return Ok((None, Vec::new()));
    }
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(document_id));
    let card = run_ro(
        db,
        "?[card_json, complete, n_results, n_anchors, model, run_id] := \
         *study_cards{document_id, card_json, complete, n_results, n_anchors, model, run_id}, document_id = $did",
        p.clone(),
        "dump study_cards",
    )?;
    let head = card.rows.first().map(|r| {
        serde_json::json!({
            "document_id": document_id,
            "card": serde_json::from_str::<serde_json::Value>(r[0].get_str().unwrap_or("null")).unwrap_or(serde_json::Value::Null),
            "complete": r[1].get_bool(),
            "n_results": r[2].get_int(),
            "n_anchors": r[3].get_int(),
            "model": r[4].get_str(),
            "run_id": r[5].get_str(),
        })
    });
    let anchors = run_ro(
        db,
        "?[anchor_id, field_path, kind, para_id, element_id, quote, quote_sha256, chunk_id, byte_start, byte_end, page, \
         bbox_json, bbox_kind, fold] := *card_anchors{anchor_id, document_id, field_path, kind, para_id, element_id, \
         quote, quote_sha256, chunk_id, byte_start, byte_end, page, bbox_json, bbox_kind, fold}, document_id = $did \
         :order field_path",
        p,
        "dump card_anchors",
    )?;
    let cols = [
        "anchor_id",
        "field_path",
        "kind",
        "para_id",
        "element_id",
        "quote",
        "quote_sha256",
        "chunk_id",
        "byte_start",
        "byte_end",
        "page",
        "bbox_json",
        "bbox_kind",
        "fold",
    ];
    let list = anchors
        .rows
        .iter()
        .map(|r| {
            let mut o = serde_json::Map::new();
            for (i, c) in cols.iter().enumerate() {
                let v = match &r[i] {
                    DataValue::Str(s) => serde_json::Value::from(s.to_string()),
                    DataValue::Num(cozo::Num::Int(x)) => serde_json::Value::from(*x),
                    other => serde_json::Value::from(format!("{other:?}")),
                };
                o.insert((*c).to_string(), v);
            }
            serde_json::Value::Object(o)
        })
        .collect();
    Ok((head, list))
}
