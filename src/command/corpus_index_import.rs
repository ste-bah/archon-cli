//! `corpus-index validate` and `import`: reading a JSONL or JSON-array intermediate,
//! validating it against the relation contract, and the batched import behind the
//! source-identity and quote gates, with every rejected record written to the
//! quarantine sidecar. An import that rejected a record, or a dry run that would,
//! ends in an error, so the command exits non-zero. Split out of `corpus_index.rs`.

use std::io::BufRead;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use archon_knowledge::corpus::{self, spec_for_kind};

use super::corpus_index::{open_db, sha256_hex};
use super::corpus_index_validate::{
    kind_goes_through_the_quote_gate, kind_goes_through_the_source_gate,
};

/// Parse the intermediate: JSONL (one object per line) or a single JSON array.
fn read_records(file: &Path) -> Result<Vec<(usize, serde_json::Value)>> {
    let f = std::fs::File::open(file).with_context(|| format!("open {}", file.display()))?;
    let mut first = String::new();
    let mut reader = std::io::BufReader::new(f);
    reader.read_line(&mut first)?;
    let trimmed = first.trim_start();
    if trimmed.starts_with('[') {
        // whole-file JSON array
        let text = std::fs::read_to_string(file)?;
        let arr: Vec<serde_json::Value> =
            serde_json::from_str(&text).with_context(|| "parse JSON array")?;
        return Ok(arr
            .into_iter()
            .enumerate()
            .map(|(i, v)| (i + 1, v))
            .collect());
    }
    // JSONL
    let mut out = Vec::new();
    let mut push = |lineno: usize, s: &str| -> Result<()> {
        let t = s.trim();
        if t.is_empty() {
            return Ok(());
        }
        let v: serde_json::Value =
            serde_json::from_str(t).with_context(|| format!("line {lineno}: invalid JSON"))?;
        out.push((lineno, v));
        Ok(())
    };
    push(1, &first)?;
    for (i, line) in reader.lines().enumerate() {
        push(i + 2, &line?)?;
    }
    Ok(out)
}

pub(crate) fn validate_file(kind: &str, file: &Path) -> Result<(usize, Vec<(usize, String)>)> {
    let spec = spec_for_kind(kind).ok_or_else(|| {
        anyhow!(
            "unknown kind '{kind}' (expected one of {:?})",
            corpus::ALL_KINDS
        )
    })?;
    let records = read_records(file)?;
    let mut ok = 0usize;
    let mut errs = Vec::new();
    for (line, obj) in &records {
        match corpus::row_from_json(spec, obj) {
            Ok(_) => ok += 1,
            Err(e) => errs.push((*line, e)),
        }
    }
    Ok((ok, errs))
}

pub(crate) async fn import_file(
    kind: &str,
    file: &Path,
    quarantine: Option<&Path>,
    dry_run: bool,
    verify_quotes: bool,
    replace_sources: bool,
) -> Result<()> {
    let spec = spec_for_kind(kind).ok_or_else(|| {
        anyhow!(
            "unknown kind '{kind}' (expected one of {:?})",
            corpus::ALL_KINDS
        )
    })?;
    if verify_quotes && !kind_goes_through_the_quote_gate(kind) {
        anyhow::bail!("--verify-quotes applies to kind 'clauses' only (got '{kind}')");
    }
    let started = chrono::Utc::now().to_rfc3339();
    let mut records = read_records(file)?;
    let rows_in = records.len();

    // Tier-2 quote gate (mandatory verification, 2026-08-05): anchored clause rows
    // must verify their quote against their pinned document BEFORE schema import —
    // failures join the quarantine with a reason. Entries are born verified.
    let mut bad: Vec<serde_json::Value> = Vec::new();
    let compare_sources = kind_goes_through_the_source_gate(kind);
    let mut db_and_path = if verify_quotes || compare_sources || !dry_run {
        Some(open_db()?)
    } else {
        None
    };
    // Source-identity guard (default-on): keyed upserts make source_id collisions and
    // duplicate work registrations silent — reject them to quarantine instead.
    if compare_sources {
        let (db, _) = db_and_path.as_ref().expect("db opened for source gate");
        let (pass, rejected, n) =
            super::corpus_index_verify::gate_source_records(db, records, replace_sources);
        records = pass;
        if n > 0 {
            println!("source-identity gate: {n} rejected");
        }
        for (line, obj, reason) in rejected {
            bad.push(serde_json::json!({
                "line": line,
                "error": format!("source-gate: {reason}"),
                "record": obj,
            }));
        }
    }
    if verify_quotes {
        let (db, _) = db_and_path.as_ref().expect("db opened for quote gate");
        let (pass, rejected, stats) = super::corpus_index_verify::gate_clause_records(db, records);
        records = pass;
        for (line, obj, reason) in rejected {
            bad.push(serde_json::json!({
                "line": line,
                "error": format!("quote-gate: {reason}"),
                "record": obj,
            }));
        }
        println!("{}", stats.summary());
    }

    let mut good = Vec::new();
    for (line, obj) in records {
        match corpus::row_from_json(spec, &obj) {
            Ok(row) => good.push(row),
            Err(e) => bad.push(serde_json::json!({"line": line, "error": e, "record": obj})),
        }
    }

    if dry_run {
        println!(
            "DRY RUN {kind}: {} valid, {} would be quarantined (of {rows_in})",
            good.len(),
            bad.len()
        );
        // Nothing keeps the reasons of a dry run, so its error gives the first one.
        return match bad.first() {
            None => Ok(()),
            Some(first) => Err(anyhow!(
                "dry run: {} record(s) would be rejected; the first is line {}: {}",
                bad.len(),
                first["line"],
                first["error"].as_str().unwrap_or_default()
            )),
        };
    }

    let (db, path) = db_and_path.take().expect("db opened for import write");
    let mut written = 0usize;
    for batch in good.chunks(1000) {
        written +=
            corpus::put_rows(&db, Some(&path), spec, batch.to_vec()).map_err(|e| anyhow!("{e}"))?;
    }

    // Quarantine: every rejected record is WRITTEN with its reason — never dropped.
    let qpath = if bad.is_empty() {
        String::new()
    } else {
        let qp: PathBuf = quarantine
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| file.with_extension("quarantine.jsonl"));
        let mut body = String::new();
        for b in &bad {
            body.push_str(&b.to_string());
            body.push('\n');
        }
        std::fs::write(&qp, body).with_context(|| format!("write quarantine {}", qp.display()))?;
        qp.display().to_string()
    };

    let finished = chrono::Utc::now().to_rfc3339();
    let import_id = format!(
        "imp-{}-{}",
        kind,
        &sha256_hex(&format!("{}|{}|{}", file.display(), started, rows_in))[..12]
    );
    corpus::record_import(
        &db,
        Some(&path),
        &import_id,
        kind,
        &file.display().to_string(),
        rows_in as i64,
        written as i64,
        bad.len() as i64,
        &qpath,
        &started,
        &finished,
    )
    .map_err(|e| anyhow!("{e}"))?;

    println!(
        "import {kind}: {written} written, {} quarantined (of {rows_in}) [{import_id}]",
        bad.len()
    );
    if !bad.is_empty() {
        eprintln!(
            "  quarantine: {qpath} (first error: {})",
            bad.first()
                .and_then(|b| b.get("error"))
                .cloned()
                .unwrap_or_default()
        );
        anyhow::bail!(
            "import {kind}: {} of {rows_in} record(s) rejected, each with its reason in {qpath}",
            bad.len()
        );
    }
    Ok(())
}
