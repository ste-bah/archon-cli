//! `corpus-index dump`, `show` and `remove`: the corpus_* records of one kind, read as
//! JSONL or JSON, and removed by id after an existence check. Split out of
//! `corpus_index.rs`.

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use archon_knowledge::corpus::{self, spec_for_kind};

use super::corpus_index::{open_db, sha256_hex};

/// `corpus-index dump <kind> [--entry | --source]`: every record of a kind as JSONL.
pub(crate) fn dump(kind: String, entry: Option<String>, source: Option<String>) -> Result<()> {
    let spec = spec_for_kind(&kind).ok_or_else(|| {
        anyhow!(
            "unknown kind '{kind}' (expected one of {:?})",
            corpus::ALL_KINDS
        )
    })?;
    let (db, _path) = open_db()?;
    let names: Vec<&str> = spec.columns.iter().map(|(c, _)| *c).collect();
    let head = names.join(", ");
    let has_entry = names.contains(&"entry_id");
    let has_source = names.contains(&"source_id");
    if entry.is_some() && !has_entry {
        bail!(
            "kind '{kind}' has no entry_id column — --entry cannot filter it \
             (clauses key by source_id: use --source with your manifest's \
             source_ids, or `corpus-index search`)"
        );
    }
    if source.is_some() && !has_source && kind != "sources" {
        bail!("kind '{kind}' has no source_id column — --source cannot filter it");
    }
    let mut params = std::collections::BTreeMap::new();
    let script = if let Some(e) = entry.as_deref().filter(|_| has_entry) {
        params.insert("e".to_string(), cozo::DataValue::from(e));
        format!("?[{head}] := *{}{{ {head} }}, entry_id = $e", spec.relation)
    } else if let Some(s) = source.as_deref() {
        params.insert("s".to_string(), cozo::DataValue::from(s));
        let col = if kind == "sources" {
            spec.key
        } else {
            "source_id"
        };
        format!("?[{head}] := *{}{{ {head} }}, {col} = $s", spec.relation)
    } else {
        format!("?[{head}] := *{}{{ {head} }}", spec.relation)
    };
    let out = db
        .run_script(&script, params, cozo::ScriptMutability::Immutable)
        .map_err(|e| anyhow!("dump {}: {e}", spec.relation))?;
    let stdout = std::io::stdout();
    let mut w = std::io::BufWriter::new(stdout.lock());
    use std::io::Write;
    for row in &out.rows {
        let mut obj = serde_json::Map::new();
        for (i, (col, _)) in spec.columns.iter().enumerate() {
            let v = &row[i];
            let jv = if let Some(s) = v.get_str() {
                serde_json::Value::String(s.to_string())
            } else if let Some(n) = v.get_int() {
                serde_json::Value::from(n)
            } else if let Some(b) = v.get_bool() {
                serde_json::Value::from(b)
            } else {
                serde_json::Value::String(format!("{v:?}"))
            };
            obj.insert((*col).to_string(), jv);
        }
        writeln!(w, "{}", serde_json::Value::Object(obj))?;
    }
    Ok(())
}

/// `corpus-index show <kind> <id>`: one record as JSON.
pub(crate) fn show(kind: String, id: String) -> Result<()> {
    let spec = spec_for_kind(&kind).ok_or_else(|| {
        anyhow!(
            "unknown kind '{kind}' (expected one of {:?})",
            corpus::ALL_KINDS
        )
    })?;
    let (db, _path) = open_db()?;
    let names: Vec<&str> = spec.columns.iter().map(|(c, _)| *c).collect();
    let head = names.join(", ");
    let script = format!(
        "?[{head}] := *{}{{ {head} }}, {} = $id",
        spec.relation, spec.key
    );
    let mut params = std::collections::BTreeMap::new();
    params.insert("id".to_string(), cozo::DataValue::from(id.as_str()));
    let out = db
        .run_script(&script, params, cozo::ScriptMutability::Immutable)
        .map_err(|e| anyhow!("query {}: {e}", spec.relation))?;
    let Some(row) = out.rows.first() else {
        bail!("{} '{}' not found", spec.relation, id);
    };
    let mut obj = serde_json::Map::new();
    for (i, (col, _)) in spec.columns.iter().enumerate() {
        let v = &row[i];
        let jv = if let Some(s) = v.get_str() {
            serde_json::Value::String(s.to_string())
        } else if let Some(n) = v.get_int() {
            serde_json::Value::from(n)
        } else if let Some(b) = v.get_bool() {
            serde_json::Value::from(b)
        } else {
            serde_json::Value::String(format!("{v:?}"))
        };
        obj.insert((*col).to_string(), jv);
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::Value::Object(obj))?
    );
    Ok(())
}

/// `corpus-index remove <kind> [<id> | --ids-file]`: verify-before-remove, `-y` to write.
pub(crate) fn remove(
    kind: String,
    id: Option<String>,
    ids_file: Option<PathBuf>,
    yes: bool,
) -> Result<()> {
    let spec = spec_for_kind(&kind).ok_or_else(|| {
        anyhow!(
            "unknown kind '{kind}' (expected one of {:?})",
            corpus::ALL_KINDS
        )
    })?;
    let ids: Vec<String> = match (&id, &ids_file) {
        (Some(one), None) => vec![one.clone()],
        (None, Some(f)) => std::fs::read_to_string(f)
            .with_context(|| format!("read {}", f.display()))?
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect(),
        (Some(_), Some(_)) => bail!("pass either an id or --ids-file, not both"),
        (None, None) => bail!("pass an id or --ids-file"),
    };
    if ids.is_empty() {
        bail!("no ids to remove");
    }
    let (db, path) = open_db()?;
    // verify-before-remove: :rm on a missing key is a silent no-op, so
    // existence is checked here and any miss aborts the whole batch.
    let script = format!(
        "?[{k}] := *{}{{ {k} }}, is_in({k}, $ids)",
        spec.relation,
        k = spec.key
    );
    let mut params = std::collections::BTreeMap::new();
    params.insert(
        "ids".to_string(),
        cozo::DataValue::List(
            ids.iter()
                .map(|i| cozo::DataValue::from(i.as_str()))
                .collect(),
        ),
    );
    let out = db
        .run_script(&script, params, cozo::ScriptMutability::Immutable)
        .map_err(|e| anyhow!("query {}: {e}", spec.relation))?;
    let found: std::collections::HashSet<String> = out
        .rows
        .iter()
        .filter_map(|r| r[0].get_str().map(String::from))
        .collect();
    let missing: Vec<&String> = ids.iter().filter(|i| !found.contains(*i)).collect();
    if !missing.is_empty() {
        bail!(
            "{} of {} id(s) not found in {} (first: {:?}) — aborting, nothing removed",
            missing.len(),
            ids.len(),
            spec.relation,
            missing.iter().take(5).collect::<Vec<_>>()
        );
    }
    if !yes {
        bail!(
            "would remove {} record(s) from {} — pass -y to remove",
            ids.len(),
            spec.relation
        );
    }
    let started = chrono::Utc::now().to_rfc3339();
    let n = corpus::remove_rows(&db, Some(&path), spec, &ids).map_err(|e| anyhow!("{e}"))?;
    let finished = chrono::Utc::now().to_rfc3339();
    let what = if ids.len() == 1 {
        format!("remove:{}", ids[0])
    } else {
        format!("remove-batch:{} ids", ids.len())
    };
    let rm_id = format!(
        "rm-{}-{}",
        kind,
        &sha256_hex(&format!("{what}|{started}"))[..12]
    );
    corpus::record_import(
        &db,
        Some(&path),
        &rm_id,
        &kind,
        &what,
        n as i64,
        0,
        0,
        "",
        &started,
        &finished,
    )
    .map_err(|e| anyhow!("{e}"))?;
    println!("removed {} record(s) from {} [{rm_id}]", n, spec.relation);
    Ok(())
}
