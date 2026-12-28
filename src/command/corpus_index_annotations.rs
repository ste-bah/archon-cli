//! Paragraph annotations: `corpus-index import-annotations`,
//! `annotation-coverage`, `dump-annotations` and `clear-annotations` over
//! `para_annotations` / `para_concept`. Split out of `corpus_index.rs`.

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};

use super::corpus_index::open_db;

/// `corpus-index import-annotations <path> [--run-id]`.
pub(crate) fn import_annotations(path: PathBuf, run_id: Option<String>) -> Result<()> {
    use archon_knowledge::annotations;
    let (db, dbp) = open_db()?;
    let files: Vec<PathBuf> = if path.is_dir() {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&path)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| x == "json")
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("doc-"))
            })
            .collect();
        v.sort();
        v
    } else {
        vec![path.clone()]
    };
    if files.is_empty() {
        bail!(
            "import-annotations: no doc-*.json files under {}",
            path.display()
        );
    }
    let (mut docs, mut rows, mut edges, mut refused_total, mut own) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    for f in &files {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(f)?)
            .with_context(|| format!("parse {}", f.display()))?;
        let (doc, prov, inputs) = read_annotation_file(&v, f, run_id.as_deref())?;
        let s = annotations::import_document(&db, Some(&dbp), &doc, &inputs, &prov)
            .map_err(|e| anyhow!("import-annotations {doc}: {e}"))?;
        docs += 1;
        rows += s.rows_written;
        edges += s.concept_edges;
        refused_total += s.refused.len();
        own += s.own_provenance;
        for r in &s.refused {
            eprintln!("import-annotations: refused {doc}: {r}");
        }
    }
    println!(
        "import-annotations: {docs} document(s); rows written {rows} ({own} with their record's own provenance); \
         concept edges {edges}; refused {refused_total}"
    );
    if refused_total > 0 {
        bail!("import-annotations: {refused_total} record(s) refused (listed above)");
    }
    Ok(())
}

fn str_field(v: &serde_json::Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

/// One `annotate.py` record file as (document id, the provenance of its top level, its records).
/// The top level describes the run that wrote the file; a record that carries its own
/// `provenance` (added by a `--missing-only` pass or replaced by a `--retag` pass)
/// gets that provenance on its row, and its run id names its pass: `<run id>:<pass>`, the run id
/// being `--run-id` or the record's own prompt sha prefix and model. A `provenance` that is not an
/// object, or lacks one of model, prompt_sha256, vocab_sha256, vocab_status and pass, refuses the
/// file: nothing of it is imported.
pub(crate) fn read_annotation_file(
    v: &serde_json::Value,
    f: &std::path::Path,
    run_id: Option<&str>,
) -> Result<(
    String,
    archon_knowledge::annotations::Provenance,
    Vec<archon_knowledge::annotations::AnnotationInput>,
)> {
    use archon_knowledge::annotations;
    let doc = str_field(v, "document_id");
    if doc.is_empty() {
        bail!("import-annotations: {} has no document_id", f.display());
    }
    let default_run_id = |prompt_sha: &str, model: &str| {
        run_id.map(str::to_string).unwrap_or_else(|| {
            format!(
                "{}:{}",
                &prompt_sha.chars().take(12).collect::<String>(),
                model
            )
        })
    };
    let model = str_field(v, "model");
    let prompt_sha = str_field(v, "prompt_sha256");
    let prov = annotations::Provenance {
        run_id: default_run_id(&prompt_sha, &model),
        model,
        prompt_sha256: prompt_sha,
        vocab_sha256: str_field(v, "vocab_sha256"),
        vocab_status: str_field(v, "vocab_status"),
    };
    let mut inputs = Vec::new();
    for r in v
        .get("records")
        .and_then(|r| r.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let para_id = str_field(r, "para_id");
        let provenance = match r.get("provenance") {
            None => None,
            Some(p) => {
                let Some(o) = p.as_object() else {
                    bail!(
                        "import-annotations: {}: the record for {para_id} has a provenance that is not an object",
                        f.display()
                    );
                };
                let mut got = std::collections::BTreeMap::new();
                for k in [
                    "model",
                    "prompt_sha256",
                    "vocab_sha256",
                    "vocab_status",
                    "pass",
                ] {
                    match o.get(k).and_then(|x| x.as_str()) {
                        Some(s) if !s.trim().is_empty() => {
                            got.insert(k, s.to_string());
                        }
                        _ => bail!(
                            "import-annotations: {}: the provenance of the record for {para_id} has no {k}",
                            f.display()
                        ),
                    }
                }
                Some(annotations::Provenance {
                    run_id: format!(
                        "{}:{}",
                        default_run_id(&got["prompt_sha256"], &got["model"]),
                        got["pass"]
                    ),
                    model: got["model"].clone(),
                    prompt_sha256: got["prompt_sha256"].clone(),
                    vocab_sha256: got["vocab_sha256"].clone(),
                    vocab_status: got["vocab_status"].clone(),
                })
            }
        };
        inputs.push(annotations::AnnotationInput {
            para_id,
            text_sha256: str_field(r, "text_sha256"),
            summary: str_field(r, "summary"),
            tags: r
                .get("tags")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|t| t.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            roles: r
                .get("roles")
                .and_then(|x| x.as_object())
                .map(|o| {
                    o.iter()
                        .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                        .collect()
                })
                .unwrap_or_default(),
            entities_json: r
                .get("entities")
                .map(|x| x.to_string())
                .unwrap_or_else(|| "[]".into()),
            stats_json: r
                .get("stats")
                .map(|x| x.to_string())
                .unwrap_or_else(|| "[]".into()),
            claims_json: r
                .get("claim_candidates")
                .map(|x| x.to_string())
                .unwrap_or_else(|| "[]".into()),
            proposed_json: r
                .get("proposed_concepts")
                .map(|x| x.to_string())
                .unwrap_or_else(|| "[]".into()),
            provenance,
        });
    }
    if inputs.is_empty() {
        bail!(
            "import-annotations: {} has 0 records — an empty annotation file is not an import",
            f.display()
        );
    }
    Ok((doc, prov, inputs))
}

/// `corpus-index annotation-coverage [--doc <id>]`.
pub(crate) fn annotation_coverage(doc: Option<String>) -> Result<()> {
    use archon_knowledge::annotations;
    let (db, _p) = open_db()?;
    let c = annotations::coverage(&db, doc.as_deref()).map_err(|e| anyhow!("{e}"))?;
    println!(
        "annotation-coverage: documents {} · body paragraphs {} · annotated {} · missing {} · documents incomplete {}",
        c.documents, c.body_paragraphs, c.annotated, c.missing, c.documents_incomplete
    );
    Ok(())
}

/// `corpus-index dump-annotations --doc <id>`.
pub(crate) fn dump_annotations(doc: String) -> Result<()> {
    use archon_knowledge::annotations;
    let (db, _p) = open_db()?;
    let rows = annotations::list_document(&db, &doc).map_err(|e| anyhow!("{e}"))?;
    for (pid, summary, tags, stats, claims, model) in &rows {
        println!(
            "{}",
            serde_json::json!({"para_id": pid, "summary": summary, "tags": tags, "stats": stats, "claims": claims, "model": model})
        );
    }
    eprintln!("dump-annotations: {} rows for {doc}", rows.len());
    Ok(())
}

/// `corpus-index clear-annotations --doc <id>`.
pub(crate) fn clear_annotations(doc: String) -> Result<()> {
    use archon_knowledge::annotations;
    let (db, dbp) = open_db()?;
    let n = annotations::clear_document(&db, Some(&dbp), &doc).map_err(|e| anyhow!("{e}"))?;
    if n == 0 {
        bail!(
            "clear-annotations: {doc} had no annotation rows — nothing to clear is not a success"
        );
    }
    println!("clear-annotations: {doc}: {n} annotation row(s) and their concept edges removed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(pid: &str, provenance: Option<serde_json::Value>) -> serde_json::Value {
        let mut r = serde_json::json!({
            "para_id": pid, "text_sha256": "aaaaaaaa", "role": "body", "summary": "A summary.",
            "tags": ["measure-gaze-synchrony"], "roles": {}, "entities": [], "stats": [],
            "claim_candidates": [], "proposed_concepts": []
        });
        if let Some(p) = provenance {
            r["provenance"] = p;
        }
        r
    }

    fn file(records: Vec<serde_json::Value>) -> serde_json::Value {
        serde_json::json!({
            "document_id": "doc-1", "model": "claude-opus-5-5",
            "prompt_sha256": "2fe5d657aaaabbbbcccc", "vocab_sha256": "f115d0ef", "vocab_status": "locked",
            "roles": null, "complete": true, "eligible": records.len(), "records": records, "not_accepted": []
        })
    }

    fn pass(model: &str) -> serde_json::Value {
        serde_json::json!({
            "pass": "retag 2026-10-20T10:00:00Z", "provider": "anthropic-batch", "model": model,
            "prompt_sha256": "7c95a11d0000111122223333", "vocab_sha256": "5053975d", "vocab_status": "locked"
        })
    }

    /// A file holding the original run's records and a pass's records (each with its
    /// own `provenance`), written to disk and read back as the import reads it.
    #[test]
    fn a_file_with_both_kinds_of_records_gives_each_record_its_own_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc-1.json");
        let v = file(vec![
            record("para-old", None),
            record("para-new", Some(pass("claude-sonnet-5-5"))),
        ]);
        std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
        let read: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (doc, prov, inputs) = read_annotation_file(&read, &path, None).unwrap();
        assert_eq!(doc, "doc-1");
        assert_eq!(
            (prov.model.as_str(), prov.vocab_sha256.as_str()),
            ("claude-opus-5-5", "f115d0ef")
        );
        assert_eq!(prov.run_id, "2fe5d657aaaa:claude-opus-5-5");
        assert_eq!(inputs.len(), 2);
        assert!(inputs[0].provenance.is_none());
        let own = inputs[1].provenance.as_ref().unwrap();
        assert_eq!(own.model, "claude-sonnet-5-5");
        assert_eq!(own.prompt_sha256, "7c95a11d0000111122223333");
        assert_eq!(own.vocab_sha256, "5053975d");
        assert_eq!(own.vocab_status, "locked");
        assert_eq!(
            own.run_id,
            "7c95a11d0000:claude-sonnet-5-5:retag 2026-10-20T10:00:00Z"
        );
        // --run-id names the file's rows; a pass's rows get it with their pass
        let (_, prov, inputs) = read_annotation_file(&read, &path, Some("v1.16")).unwrap();
        assert_eq!(prov.run_id, "v1.16");
        assert_eq!(
            inputs[1].provenance.as_ref().unwrap().run_id,
            "v1.16:retag 2026-10-20T10:00:00Z"
        );
    }

    #[test]
    fn a_provenance_without_its_pass_or_not_an_object_refuses_the_file() {
        let path = std::path::Path::new("doc-1.json");
        let p = serde_json::json!({
            "provider": "anthropic-batch", "model": "claude-opus-5-5",
            "prompt_sha256": "7c95a11d", "vocab_sha256": "5053975d", "vocab_status": "locked"
        });
        let err = read_annotation_file(&file(vec![record("para-x", Some(p))]), path, None)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("the provenance of the record for para-x has no pass"),
            "{err}"
        );
        let err = read_annotation_file(
            &file(vec![record("para-x", Some(serde_json::json!("retag")))]),
            path,
            None,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("has a provenance that is not an object"),
            "{err}"
        );
        let err = read_annotation_file(&file(vec![]), path, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("has 0 records"), "{err}");
    }
}
