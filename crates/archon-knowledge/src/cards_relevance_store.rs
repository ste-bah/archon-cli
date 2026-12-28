//! Study cards: `card_relevance` in the store: which columns the relation has, the reads,
//! and the upgrade of the older relation to the current one.
//!
//! `card_relevance` was created with the columns of a block file's `row` (`RELEVANCE_ROW_COLUMNS`); the
//! `card_sha256` column came after: the sha256 of the `study_cards.card_json` the block was written on
//! (`RELEVANCE_COLUMNS`). The reads take either relation as it is: in the older relation, `card_sha256` reads
//! as "" (not recorded), which `card-coverage` counts as stale. No read creates or changes schema; only
//! `import_relevance` upgrades (`upgrade_relevance`), when it writes a row.

use std::collections::BTreeMap;
use std::path::Path;

use cozo::{DataValue, DbInstance};
use serde_json::Value;

use crate::cards::{CARD_RELEVANCE_SCHEMA, missing_card_relations, run_ro};
use crate::cards_import::run_guarded;
use crate::cards_relevance::{OrderedRow, RELEVANCE_COLUMNS, RELEVANCE_ROW_COLUMNS};
use crate::errors::KnowledgeError;

type Result<T> = std::result::Result<T, KnowledgeError>;

/// What a store holds as `card_relevance`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelevanceSchema {
    /// No `card_relevance`.
    Absent,
    /// The older relation: `RELEVANCE_ROW_COLUMNS`, no `card_sha256` (v1.13).
    Before309,
    /// `RELEVANCE_COLUMNS`.
    Current,
}

pub(crate) fn json_of(v: &DataValue) -> Value {
    match v {
        DataValue::Null => Value::Null,
        DataValue::Bool(b) => Value::from(*b),
        DataValue::Num(cozo::Num::Int(x)) => Value::from(*x),
        DataValue::Num(cozo::Num::Float(x)) => Value::from(*x),
        DataValue::Str(s) => Value::from(s.to_string()),
        other => Value::from(format!("{other:?}")),
    }
}

/// Which `card_relevance` this store has (read with `::columns`; nothing is created or changed). A relation
/// with columns other than the older relation's or the current one's is an error, never read as either.
pub fn relevance_schema(db: &DbInstance) -> Result<RelevanceSchema> {
    if missing_card_relations(db)?.contains(&"card_relevance") {
        return Ok(RelevanceSchema::Absent);
    }
    let cols: Vec<String> = run_ro(
        db,
        "::columns card_relevance",
        BTreeMap::new(),
        "card_relevance columns",
    )?
    .rows
    .iter()
    .filter_map(|r| r.first().and_then(|v| v.get_str()).map(str::to_string))
    .collect();
    if cols == RELEVANCE_COLUMNS {
        Ok(RelevanceSchema::Current)
    } else if cols == RELEVANCE_ROW_COLUMNS {
        Ok(RelevanceSchema::Before309)
    } else {
        Err(KnowledgeError::Schema(format!(
            "card_relevance has the columns {cols:?}, neither the current {RELEVANCE_COLUMNS:?} nor \
             the earlier {RELEVANCE_ROW_COLUMNS:?}"
        )))
    }
}

/// The query reading `card_relevance` rows with `RELEVANCE_COLUMNS` bound in order, `filter` (a rule-body
/// condition, e.g. `document_id = $did`; "" for every row) added to its body; None when the store has no
/// `card_relevance`. The older relation gives `card_sha256` as "" (not recorded). `export-snapshot` runs it with
/// its `:order`.
pub fn relevance_select(db: &DbInstance, filter: &str) -> Result<Option<String>> {
    let cols = RELEVANCE_COLUMNS.join(", ");
    let body = match relevance_schema(db)? {
        RelevanceSchema::Absent => return Ok(None),
        RelevanceSchema::Current => format!("*card_relevance{{{cols}}}"),
        RelevanceSchema::Before309 => format!(
            "*card_relevance{{{}}}, card_sha256 = ''",
            RELEVANCE_ROW_COLUMNS.join(", ")
        ),
    };
    let filter = if filter.is_empty() {
        String::new()
    } else {
        format!(", {filter}")
    };
    Ok(Some(format!("?[{cols}] := {body}{filter}")))
}

/// A document's `card_relevance` row, its columns in order (`card_sha256` last); None when it has none or
/// the store has no `card_relevance` (a read never creates it).
pub fn relevance_row(db: &DbInstance, document_id: &str) -> Result<Option<OrderedRow>> {
    let Some(query) = relevance_select(db, "document_id = $did")? else {
        return Ok(None);
    };
    let mut p = BTreeMap::new();
    p.insert("did".to_string(), DataValue::from(document_id));
    let out = run_ro(db, &query, p, "card_relevance row")?;
    Ok(out.rows.first().map(|r| {
        OrderedRow(
            RELEVANCE_COLUMNS
                .iter()
                .zip(r.iter())
                .map(|(c, v)| (c.to_string(), json_of(v)))
                .collect(),
        )
    }))
}

/// `dump-cards`' relevance line: `{"card_relevance":<the row, columns in order>}`, or
/// `{"card_relevance":null}` when the document has no row.
pub fn relevance_dump_line(row: Option<&OrderedRow>) -> String {
    let body = row
        .map(OrderedRow::to_json)
        .unwrap_or_else(|| "null".to_string());
    format!("{{\"card_relevance\":{body}}}")
}

/// Each `card_relevance` row's document and `card_sha256` ("" in the older relation); empty when the store has
/// none. What `card-coverage` counts.
pub fn relevance_card_shas(db: &DbInstance) -> Result<BTreeMap<String, String>> {
    let Some(query) = relevance_select(db, "")? else {
        return Ok(BTreeMap::new());
    };
    let last = RELEVANCE_COLUMNS.len() - 1;
    Ok(
        run_ro(db, &query, BTreeMap::new(), "card_relevance card shas")?
            .rows
            .iter()
            .filter_map(|r| Some((r[0].get_str()?.to_string(), r[last].get_str()?.to_string())))
            .collect(),
    )
}

/// Give the older `card_relevance` the `card_sha256` column. Cozo cannot add a column to a stored
/// relation, so the relation is replaced, in one transaction, by one of `CARD_RELEVANCE_SCHEMA` holding every
/// row with `card_sha256` "" (not recorded: the store never knew the card such a row was written on; a
/// re-import of its block records it). Some(rows kept) when it upgraded; None when there was nothing to
/// upgrade. The rows are read again after the replace, and a count or schema that differs is an error.
pub(crate) fn upgrade_relevance(db: &DbInstance, db_path: Option<&Path>) -> Result<Option<usize>> {
    if relevance_schema(db)? != RelevanceSchema::Before309 {
        return Ok(None);
    }
    let Some(query) = relevance_select(db, "")? else {
        return Ok(None);
    };
    let rows = run_ro(
        db,
        &query,
        BTreeMap::new(),
        "card_relevance before the upgrade",
    )?
    .rows;
    let kept = rows.len();
    let mut p = BTreeMap::new();
    p.insert(
        "rows".to_string(),
        DataValue::List(rows.into_iter().map(DataValue::List).collect()),
    );
    run_guarded(
        db,
        db_path,
        &format!(
            "?[{}] <- $rows\n{}",
            RELEVANCE_COLUMNS.join(", "),
            CARD_RELEVANCE_SCHEMA.replacen(":create", ":replace", 1)
        ),
        p,
        "upgrade card_relevance",
    )?;
    let schema = relevance_schema(db)?;
    let after = relevance_card_shas(db)?;
    let recorded = after.values().filter(|s| !s.is_empty()).count();
    if schema != RelevanceSchema::Current || after.len() != kept || recorded != 0 {
        return Err(KnowledgeError::Store(format!(
            "upgrade card_relevance: read back {schema:?} with {} rows ({recorded} with a \
             card_sha256), expected Current with {kept} rows and none",
            after.len()
        )));
    }
    Ok(Some(kept))
}

#[cfg(test)]
#[path = "cards_relevance_store_tests.rs"]
mod tests;
