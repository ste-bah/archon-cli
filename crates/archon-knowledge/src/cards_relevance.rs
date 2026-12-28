//! Study cards: the relevance blocks. The relevance pass
//! writes one file per finished card, `<RUN>/relevance/<document_id>.json`, format `card-relevance-v1`:
//!
//! - `row`: exactly `RELEVANCE_ROW_COLUMNS`, in order; the importer stores it as it is;
//! - `block`: the same block as JSON (not read here: `relevance.py status` checks that the row equals it);
//! - `card_sha256`: the sha256 of the card's canonical JSON, which is the store's `study_cards.card_json` byte
//!   for byte; the importer stores it beside the row, as `card_relevance`'s last column;
//! - `provenance` (not read here).
//!
//! `card_relevance`'s columns are the row's and `card_sha256` (`RELEVANCE_COLUMNS`), so the store tells a row
//! written on the card it holds (current) from one written on another card (stale) and from one whose card is
//! gone (orphan); `card-coverage` counts the three. `import-cards` drops a document's row when it writes a card
//! with other bytes, and `clear-cards` drops it with the card (`cards_import`).
//!
//! A store whose `card_relevance` was created before the `card_sha256` column (v1.13) has the row's
//! columns only (`RelevanceSchema::Before309`). The reads take it as it is, with `card_sha256` "" (not
//! recorded: such a row counts as stale); the first `import_relevance` that writes a row replaces the
//! relation by one with the new column, every row kept with `card_sha256` "" (`upgrade_relevance`), and
//! re-importing the blocks fills it.
//!
//! `import_relevance` checks one file against the store and writes its row. A file that fails any check
//! writes nothing and returns every reason at once:
//! - the format is `card-relevance-v1`; the document id of the file name, the file and the row agree;
//! - the row's keys are exactly `RELEVANCE_ROW_COLUMNS`, in order and each once; `deflationary` is a
//!   boolean, every other value a string; `signals_json` is a JSON array;
//! - `row.app_context_sha256` equals the app-context sha256 the import requires: a changed app context
//!   reruns every block, and the store takes only blocks of the approved one;
//! - the file has a `card_sha256`, the document has a study card in this store, and `card_sha256`
//!   equals the sha256 of its `card_json` (otherwise the block was written on another card).
//!
//! The row is written with `:put` on its key, so a re-import replaces the document's row (idempotent per
//! document) and reports the row it replaced. The reads are `cards_relevance_store`'s: `relevance_row` (the
//! row `dump-cards` prints), `relevance_card_shas` (what `card-coverage` counts) and `relevance_select` (the
//! query both run, and `export-snapshot` too). No read creates or changes schema.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use cozo::{DataValue, DbInstance};
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::Value;

use crate::cards::{ensure_card_schema, missing_card_relations, sha256_hex};
use crate::cards_import::{run_guarded, stored_card_json};
use crate::cards_relevance_store::upgrade_relevance;
pub use crate::cards_relevance_store::{
    RelevanceSchema, relevance_card_shas, relevance_dump_line, relevance_row, relevance_schema,
    relevance_select,
};
use crate::errors::KnowledgeError;

type Result<T> = std::result::Result<T, KnowledgeError>;

pub const RELEVANCE_FORMAT: &str = "card-relevance-v1";

/// The columns of a `card-relevance-v1` file's `row`, in order: `relevance.py`'s `COLUMNS`, and the
/// columns of a `card_relevance` created before the `card_sha256` column.
pub const RELEVANCE_ROW_COLUMNS: [&str; 10] = [
    "document_id",
    "signals_json",
    "transfer",
    "transfer_why",
    "contradicts",
    "deflationary",
    "note",
    "app_context_sha256",
    "model",
    "run_id",
];

/// `card_relevance`'s columns in schema order: the row's columns, then `card_sha256`, the sha256 of the
/// `study_cards.card_json` the block was written on. `CARD_RELEVANCE_SCHEMA`, the export list of
/// `export-snapshot` and `relevance.py`'s `STORE_COLUMNS`; tests hold them equal.
pub const RELEVANCE_COLUMNS: [&str; 11] = [
    "document_id",
    "signals_json",
    "transfer",
    "transfer_why",
    "contradicts",
    "deflationary",
    "note",
    "app_context_sha256",
    "model",
    "run_id",
    "card_sha256",
];

/// The one boolean column; every other column is a string.
const BOOL_COLUMN: &str = "deflationary";

/// A JSON object with its keys in file order and repeated keys kept. serde_json's own map keeps one value
/// per key (and may sort the keys), so it cannot tell whether a row has exactly the columns, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrderedRow(pub Vec<(String, Value)>);

impl OrderedRow {
    pub fn keys(&self) -> Vec<&str> {
        self.0.iter().map(|(k, _)| k.as_str()).collect()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The value of a string column, or "" when it is absent or not a string.
    pub fn str(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }

    /// The object as one compact JSON line, its keys in order.
    pub fn to_json(&self) -> String {
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|(k, v)| format!("{}:{v}", Value::from(k.as_str())))
            .collect();
        format!("{{{}}}", parts.join(","))
    }
}

impl<'de> Deserialize<'de> for OrderedRow {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Pairs;
        impl<'de> Visitor<'de> for Pairs {
            type Value = OrderedRow;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut m: A,
            ) -> std::result::Result<OrderedRow, A::Error> {
                let mut pairs = Vec::new();
                while let Some((k, v)) = m.next_entry::<String, Value>()? {
                    pairs.push((k, v));
                }
                Ok(OrderedRow(pairs))
            }
        }
        d.deserialize_map(Pairs)
    }
}

/// The parts of a `card-relevance-v1` file the import reads (`block` and `provenance` are not read).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct RelevanceFile {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub document_id: String,
    #[serde(default)]
    pub row: Option<OrderedRow>,
    #[serde(default)]
    pub card_sha256: String,
}

#[derive(Clone, Debug, Default)]
pub struct RelevanceImport {
    pub document_id: String,
    /// The row this import replaced (all its columns); None when the document had none.
    pub replaced: Option<OrderedRow>,
    /// Some(rows kept) when this import first upgraded an older `card_relevance` to the `card_sha256` columns.
    pub upgraded: Option<usize>,
    /// Why nothing was written; empty when the row was written.
    pub refused: Vec<String>,
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn check_keys(keys: &[&str]) -> Option<String> {
    if keys == RELEVANCE_ROW_COLUMNS {
        return None;
    }
    let want: BTreeSet<&str> = RELEVANCE_ROW_COLUMNS.iter().copied().collect();
    let have: BTreeSet<&str> = keys.iter().copied().collect();
    let missing: Vec<&str> = RELEVANCE_ROW_COLUMNS
        .iter()
        .copied()
        .filter(|c| !have.contains(c))
        .collect();
    let extra: Vec<&str> = keys.iter().copied().filter(|k| !want.contains(k)).collect();
    let mut seen = BTreeSet::new();
    let twice: Vec<&str> = keys.iter().copied().filter(|k| !seen.insert(*k)).collect();
    let mut what = Vec::new();
    if !missing.is_empty() {
        what.push(format!("missing {missing:?}"));
    }
    if !extra.is_empty() {
        what.push(format!("not columns {extra:?}"));
    }
    if !twice.is_empty() {
        what.push(format!("given twice {twice:?}"));
    }
    if what.is_empty() {
        what.push("the columns in another order".to_string());
    }
    Some(format!(
        "row keys {keys:?} are not exactly a block row's columns {RELEVANCE_ROW_COLUMNS:?}: {}",
        what.join("; ")
    ))
}

fn check_row(row: &OrderedRow, document_id: &str, app_context_sha256: &str) -> Vec<String> {
    if let Some(why) = check_keys(&row.keys()) {
        return vec![why];
    }
    let mut why = Vec::new();
    for c in RELEVANCE_ROW_COLUMNS {
        let v = row.get(c).unwrap_or(&Value::Null);
        let ok = if c == BOOL_COLUMN {
            v.is_boolean()
        } else {
            v.is_string()
        };
        if !ok {
            let want = if c == BOOL_COLUMN {
                "a boolean"
            } else {
                "a string"
            };
            why.push(format!("row.{c} is {}, not {want}", kind_of(v)));
        }
    }
    if !why.is_empty() {
        return why;
    }
    if row.str("document_id") != document_id {
        why.push(format!(
            "row.document_id {} is not the file's document_id {document_id}",
            row.str("document_id")
        ));
    }
    if !matches!(
        serde_json::from_str::<Value>(row.str("signals_json")),
        Ok(Value::Array(_))
    ) {
        why.push("row.signals_json is not a JSON array".to_string());
    }
    let ctx = row.str("app_context_sha256");
    if ctx != app_context_sha256 {
        why.push(format!(
            "row.app_context_sha256 {ctx} is not the required app context {app_context_sha256} \
             (the block was written on another app context)"
        ));
    }
    why
}

/// sha256 of the store's `study_cards.card_json` for a document; None when it has no card.
pub fn card_json_sha256(db: &DbInstance, document_id: &str) -> Result<Option<String>> {
    if missing_card_relations(db)?.contains(&"study_cards") {
        return Ok(None);
    }
    Ok(stored_card_json(db, document_id)?.map(|s| sha256_hex(s.as_bytes())))
}

/// Every reason this file cannot be written to this store; empty when it can. `file_doc` is the document id
/// the file's name gives (`<document_id>.json`), when the file came from a path.
pub fn check_relevance(
    db: &DbInstance,
    f: &RelevanceFile,
    file_doc: Option<&str>,
    app_context_sha256: &str,
) -> Result<Vec<String>> {
    let mut why = Vec::new();
    if f.format != RELEVANCE_FORMAT {
        why.push(format!("format {:?} is not {RELEVANCE_FORMAT}", f.format));
    }
    if f.document_id.is_empty() {
        why.push("the file has no document_id".to_string());
    }
    if let Some(d) = file_doc
        && d != f.document_id
    {
        why.push(format!(
            "the file name says {d}, the file says {:?}",
            f.document_id
        ));
    }
    match &f.row {
        None => why.push("the file has no row".to_string()),
        Some(row) => why.extend(check_row(row, &f.document_id, app_context_sha256)),
    }
    if f.card_sha256.is_empty() {
        why.push(
            "the file has no card_sha256 (the sha256 of the card the block was written on, which the \
             store keeps beside the row)"
                .to_string(),
        );
    }
    if !f.document_id.is_empty() {
        match card_json_sha256(db, &f.document_id)? {
            None => why.push(format!("{} has no study card in this store", f.document_id)),
            Some(have) if !f.card_sha256.is_empty() && have != f.card_sha256 => why.push(format!(
                "card_sha256 {:?} is not sha256(study_cards.card_json) {have} of the store's card \
                 (the block was written on another card)",
                f.card_sha256
            )),
            Some(_) => {}
        }
    }
    Ok(why)
}

/// Check a relevance file against the store and write its row (idempotent per document). A file failing
/// any check writes nothing and returns its reasons in `refused`.
pub fn import_relevance(
    db: &DbInstance,
    db_path: Option<&Path>,
    f: &RelevanceFile,
    file_doc: Option<&str>,
    app_context_sha256: &str,
) -> Result<RelevanceImport> {
    let mut out = RelevanceImport {
        document_id: f.document_id.clone(),
        refused: check_relevance(db, f, file_doc, app_context_sha256)?,
        ..Default::default()
    };
    let Some(row) = f.row.as_ref().filter(|_| out.refused.is_empty()) else {
        return Ok(out);
    };
    // The card exists, so the card relations do; this creates only a `card_relevance` that an older store
    // lacks, and the upgrade gives the older relation the `card_sha256` column.
    ensure_card_schema(db)?;
    out.upgraded = upgrade_relevance(db, db_path)?;
    out.replaced = relevance_row(db, &f.document_id)?;
    let mut values: Vec<DataValue> = RELEVANCE_ROW_COLUMNS
        .iter()
        .map(|c| match row.get(c) {
            Some(Value::Bool(b)) => DataValue::from(*b),
            Some(Value::String(s)) => DataValue::from(s.as_str()),
            _ => DataValue::Null, // unreachable: check_row typed every column
        })
        .collect();
    values.push(DataValue::from(f.card_sha256.as_str()));
    let mut p = BTreeMap::new();
    p.insert(
        "rows".to_string(),
        DataValue::List(vec![DataValue::List(values)]),
    );
    run_guarded(
        db,
        db_path,
        &format!(
            "?[{}] <- $rows :put card_relevance {{ document_id => {} }}",
            RELEVANCE_COLUMNS.join(", "),
            RELEVANCE_COLUMNS[1..].join(", ")
        ),
        p,
        "put card_relevance",
    )?;
    Ok(out)
}

#[cfg(test)]
#[path = "cards_relevance_tests.rs"]
pub(crate) mod tests;
