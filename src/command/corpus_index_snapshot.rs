//! `corpus-index export-snapshot`: the document layers and the index as sorted JSONL files with
//! `counts.json` and `SHA256SUMS`, for readers that cannot open the locked store.
//! Split out of `corpus_index.rs`.

use std::path::Path;

use anyhow::{Result, anyhow, bail};
use cozo::DbInstance;

use super::corpus_index::open_db;

/// The exported relations and their columns, in file order. The card relations' lists are the schemas'
/// columns in order (a test holds them to `archon_knowledge::cards`' DDL). `card_relevance` is read with
/// `cards::relevance_select`, so a store whose relation has no `card_sha256` exports `card_sha256`
/// "" (not recorded) and is not changed. `corpus_claims`, `corpus_edges` and `corpus_tensions`
/// carry every column of `archon_knowledge::corpus` (its `SPEC_*` and DDL, held equal by a test), so
/// `locus_json`, `tension_ids_json`, `evidence_locus_a/b`, `unit_ids_json`, `directed` and
/// `deriving_unit` reach the export. A list's first column is the key its rows are ordered by.
pub(crate) const SNAPSHOT_RELATIONS: &[(&str, &str)] = &[
    (
        "doc_sources",
        "document_id, source_path, content_hash, status",
    ),
    (
        "doc_paragraphs",
        "para_id, document_id, chunk_id, block_idx, page, page_printed, ordinal, byte_start, byte_end, text_sha256, bbox_json, role, section_path, word_count, derivation_version",
    ),
    (
        "doc_elements",
        "element_id, document_id, kind, page, bbox_json, chunk_id, block_idx, text_sha256, caption_para_id, owner_para_id, caption_text, source, derivation_version",
    ),
    (
        "doc_element_parts",
        "element_id, part, ord, para_id, document_id",
    ),
    (
        "para_annotations",
        "para_id, document_id, text_sha256, summary, tags_json, roles_json, entities_json, stats_json, claims_json, proposed_json, model, prompt_sha256, vocab_sha256, vocab_status, run_id, derivation_version",
    ),
    (
        "para_concept",
        "para_id, concept_id, document_id, role, source",
    ),
    (
        "study_cards",
        "document_id, schema_version, card_json, complete, n_values, n_rejected, folds, n_results, n_anchors, model, prompt_sha256, schema_sha256, vocab_sha256, run_id, derivation_version",
    ),
    (
        "card_results",
        "result_id, document_id, local_id, study_id, cond_ids_json, quantity, measure, metric_as_written, value_text, value, value_low, value_high, unit, unit_as_written, aggregate, spread_json, n_text, source, headline, approx, derived, derivation_json, anchor_id, run_id",
    ),
    (
        "card_anchors",
        "anchor_id, document_id, field_path, kind, para_id, element_id, text_sha256, quote, quote_sha256, chunk_id, byte_start, byte_end, cell_json, page, bbox_json, bbox_kind, fold, run_id",
    ),
    (
        "card_relevance",
        "document_id, signals_json, transfer, transfer_why, contradicts, deflationary, note, app_context_sha256, model, run_id, card_sha256",
    ),
    (
        "corpus_sources",
        "source_id, doc_id, archon_document_id, sha256, bibliography_json, entry_profile",
    ),
    (
        "corpus_claims",
        "claim_id, entry_id, unit_id, claim_text, claim_kind, scope, stance, support_tier, evidence_type, strength_rationale, provenance, locus_json, clause_refs_json, verbatim_ref_json, premises_json, supports_json, supported_by_json, contests_json, contested_by_json, tension_ids_json, cites_primary_json, cites_secondary_json, implicit_citations_json, interlocutors_json, coined_terms_json, flag_present, flag_text, disposition, analytic_anchor_json, volatility_json, remediation_json, use_scope, derivation, confidence, needs_human_review, build_provenance_json, created_at, schema_version",
    ),
    (
        "corpus_clauses",
        "clause_id, source_id, text_layer_id, span_start, span_end, offset_semantics, page_pdf, page_printed, quote, quote_sha256, bbox_json, chunk_id",
    ),
    (
        "corpus_edges",
        "edge_id, entry_id, subject_id, relation, object_id, locator_json, provenance, support_tier, deriving_unit, note, created_at, schema_version",
    ),
    (
        "corpus_tensions",
        "tension_id, entry_id, node_a_id, node_a_label, node_b_id, node_b_label, relation, directed, evidence_locus_a, evidence_locus_b, description, unit_ids_json, claim_ids_json, created_at, schema_version",
    ),
];

/// `corpus-index export-snapshot [--out <dir>]`.
pub(crate) fn export_snapshot(out: String) -> Result<()> {
    let (db, _p) = open_db()?;
    write_snapshot(&db, Path::new(&out))
}

/// The snapshot of `db` under `dir`: one JSONL file per relation of [`SNAPSHOT_RELATIONS`] (one JSON
/// object per row, keys sorted, rows in key order), `counts.json` and `SHA256SUMS`.
fn write_snapshot(db: &DbInstance, dir: &Path) -> Result<()> {
    // Every exported relation is created idempotently before reading, so an empty layer
    // exports as an empty file rather than a missing-relation error.
    archon_knowledge::paragraphs::ensure_paragraph_schema(db).map_err(|e| anyhow!("{e}"))?;
    archon_knowledge::elements::ensure_elements_schema(db).map_err(|e| anyhow!("{e}"))?;
    archon_knowledge::annotations::ensure_annotation_schema(db).map_err(|e| anyhow!("{e}"))?;
    // The card relations are not created here (a store that never had a card import stays
    // unchanged); a missing one exports as an empty file.
    let no_cards =
        archon_knowledge::cards::missing_card_relations(db).map_err(|e| anyhow!("{e}"))?;
    let relations = SNAPSHOT_RELATIONS;
    std::fs::create_dir_all(dir)?;
    let mut counts = serde_json::Map::new();
    let mut shas = Vec::new();
    // the paragraph rows carry their text, sliced from the chunk content by
    // the row's byte offsets (the same slice `dump-paragraphs` re-hashes). Chunk
    // content is loaded once per document; a span that does not re-slice its chunk
    // is a store defect and fails the export naming the paragraph.
    let mut chunk_text: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    {
        let ids = db
            .run_script(
                "?[document_id] := *doc_sources{document_id}",
                Default::default(),
                cozo::ScriptMutability::Immutable,
            )
            .map_err(|e| anyhow!("export-snapshot doc ids: {e}"))?;
        for row in &ids.rows {
            let Some(did) = row[0].get_str() else {
                continue;
            };
            for c in archon_docs::store::list_chunks_for_doc(db, did)
                .map_err(|e| anyhow!("export-snapshot chunks of {did}: {e}"))?
            {
                chunk_text.insert(c.chunk_id, c.content);
            }
        }
    }
    for (rel, cols) in relations {
        let names: Vec<&str> = cols.split(", ").collect();
        let key = names[0];
        let script = if *rel == "card_relevance" {
            match archon_knowledge::cards::relevance_select(db, "").map_err(|e| anyhow!("{e}"))? {
                Some(query) => format!("{query} :order {key}"),
                None => format!("?[{cols}] <- [] :order {key}"),
            }
        } else if no_cards.contains(rel) {
            format!("?[{cols}] <- [] :order {key}")
        } else {
            format!("?[{cols}] := *{rel}{{{cols}}} :order {key}")
        };
        let res = db
            .run_script(
                &script,
                Default::default(),
                cozo::ScriptMutability::Immutable,
            )
            .map_err(|e| anyhow!("export-snapshot {rel}: {e}"))?;
        let path = dir.join(format!("{rel}.jsonl"));
        let mut buf = String::new();
        for row in &res.rows {
            let mut obj = serde_json::Map::new();
            for (i, n) in names.iter().enumerate() {
                let v = &row[i];
                let jv = match v {
                    cozo::DataValue::Null => serde_json::Value::Null,
                    cozo::DataValue::Bool(b) => serde_json::Value::from(*b),
                    cozo::DataValue::Num(cozo::Num::Int(x)) => serde_json::Value::from(*x),
                    cozo::DataValue::Num(cozo::Num::Float(x)) => serde_json::Value::from(*x),
                    cozo::DataValue::Str(s) => serde_json::Value::from(s.to_string()),
                    other => serde_json::Value::from(format!("{other:?}")),
                };
                obj.insert((*n).to_string(), jv);
            }
            if *rel == "doc_paragraphs" {
                let para_id = obj["para_id"].as_str().unwrap_or("").to_string();
                let chunk_id = obj["chunk_id"].as_str().unwrap_or("");
                let start = obj["byte_start"].as_u64().unwrap_or(0) as usize;
                let end = obj["byte_end"].as_u64().unwrap_or(0) as usize;
                let slice = chunk_text
                    .get(chunk_id)
                    .and_then(|c| c.get(start..end))
                    .filter(|s| !s.trim().is_empty());
                let Some(text) = slice else {
                    bail!(
                        "export-snapshot: paragraph {para_id} does not re-slice its chunk {chunk_id} at bytes {start}..{end} (store defect; export refused)"
                    );
                };
                obj.insert("text".to_string(), serde_json::Value::from(text));
            }
            // Keys sorted whatever serde_json's features are (with `preserve_order` a map keeps its
            // insertion order; without it, as in today's builds, this does nothing).
            obj.sort_keys();
            buf.push_str(&serde_json::Value::Object(obj).to_string());
            buf.push('\n');
        }
        std::fs::write(&path, &buf)?;
        use sha2::Digest;
        let sha = format!("{:x}", sha2::Sha256::digest(buf.as_bytes()));
        counts.insert((*rel).to_string(), serde_json::Value::from(res.rows.len()));
        shas.push(format!("{sha}  {rel}.jsonl"));
        println!(
            "export-snapshot: {rel:<18} {:>7} rows  sha256 {}",
            res.rows.len(),
            &sha[..12]
        );
    }
    std::fs::write(
        dir.join("counts.json"),
        serde_json::to_string_pretty(&serde_json::Value::Object(counts))?,
    )?;
    std::fs::write(dir.join("SHA256SUMS"), shas.join("\n") + "\n")?;
    println!(
        "export-snapshot: wrote {} relation files, counts.json and SHA256SUMS under {}",
        relations.len(),
        dir.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{SNAPSHOT_RELATIONS, write_snapshot};
    use archon_knowledge::cards;
    use archon_knowledge::corpus::{self, ColTy, RelationSpec};
    use serde_json::{Value, json};

    fn exported(rel: &str) -> &'static str {
        SNAPSHOT_RELATIONS
            .iter()
            .find(|(r, _)| *r == rel)
            .map(|(_, c)| *c)
            .unwrap_or_else(|| panic!("{rel} is not exported"))
    }

    /// card_relevance.jsonl carries exactly the schema's columns, in order: the columns
    /// `import-relevance` takes from a block's `row`, then the block's `card_sha256`.
    #[test]
    fn card_export_lists_are_the_schema_columns() {
        for (rel, ddl) in [
            ("study_cards", cards::STUDY_CARDS_SCHEMA),
            ("card_results", cards::CARD_RESULTS_SCHEMA),
            ("card_anchors", cards::CARD_ANCHORS_SCHEMA),
            ("card_relevance", cards::CARD_RELEVANCE_SCHEMA),
        ] {
            assert_eq!(exported(rel), cards::ddl_columns(ddl).join(", "), "{rel}");
        }
        assert_eq!(
            exported("card_relevance"),
            cards::RELEVANCE_COLUMNS.join(", ")
        );
        assert_eq!(
            exported("card_relevance"),
            format!("{}, card_sha256", cards::RELEVANCE_ROW_COLUMNS.join(", "))
        );
    }

    /// The three relations the corpus importer writes, with corpus.rs's importer spec and the
    /// store's DDL.
    fn corpus_relations() -> [(&'static RelationSpec, &'static str); 3] {
        [
            (&corpus::SPEC_CLAIMS, corpus::CORPUS_CLAIMS_SCHEMA),
            (&corpus::SPEC_EDGES, corpus::CORPUS_EDGES_SCHEMA),
            (&corpus::SPEC_TENSIONS, corpus::CORPUS_TENSIONS_SCHEMA),
        ]
    }

    /// The columns these relations exported before the export was extended to every column of the
    /// store.
    const EXPORTED_BEFORE_324: [(&str, &str); 3] = [
        (
            "corpus_claims",
            "claim_id, entry_id, unit_id, claim_text, claim_kind, scope, stance, support_tier, evidence_type, provenance, derivation, clause_refs_json, confidence",
        ),
        (
            "corpus_edges",
            "edge_id, entry_id, subject_id, relation, object_id, locator_json, provenance, support_tier, note",
        ),
        (
            "corpus_tensions",
            "tension_id, entry_id, node_a_id, node_a_label, node_b_id, node_b_label, relation, description, claim_ids_json",
        ),
    ];

    /// corpus_claims, corpus_edges and corpus_tensions export exactly the store's columns, in
    /// corpus.rs's order (the key first, so the rows keep their order), and every column exported before
    /// is still exported under its name.
    #[test]
    fn corpus_export_lists_are_the_store_columns() {
        for (spec, ddl) in corpus_relations() {
            let rel = spec.relation;
            let columns: Vec<&str> = spec.columns.iter().map(|(c, _)| *c).collect();
            assert_eq!(exported(rel), columns.join(", "), "{rel}: corpus.rs's SPEC");
            assert_eq!(
                exported(rel),
                cards::ddl_columns(ddl).join(", "),
                "{rel}: the DDL"
            );
            assert_eq!(exported(rel).split(", ").next(), Some(spec.key), "{rel}");
        }
        for (rel, before) in EXPORTED_BEFORE_324 {
            let now: Vec<&str> = exported(rel).split(", ").collect();
            for col in before.split(", ") {
                assert!(now.contains(&col), "{rel}: {col} is no longer exported");
            }
        }
    }

    /// A record giving every column of `spec` a value that is not its default: a string naming its
    /// column, a boolean true, a JSON column a JSON text.
    fn every_column(spec: &RelationSpec, key: &str) -> Value {
        let mut m = serde_json::Map::new();
        for (col, ty) in spec.columns {
            let v = match ty {
                ColTy::Str => json!(format!("{col} of {key}")),
                ColTy::Int => json!(7),
                ColTy::Bool => json!(true),
                ColTy::Json => json!(format!(r#"{{"column":"{col}","ids":["{key}"]}}"#)),
            };
            m.insert((*col).to_string(), v);
        }
        m.insert(spec.key.to_string(), json!(key));
        Value::Object(m)
    }

    /// The row the store keeps for `rec` (`row_from_json`), as the export writes it: a value as given, a
    /// JSON column given as a JSON value its text, an absent column the column's default.
    fn stored(spec: &RelationSpec, rec: &Value) -> BTreeMap<String, Value> {
        spec.columns
            .iter()
            .map(|(col, ty)| {
                let v = match (ty, rec.get(*col)) {
                    (ColTy::Str, None) => json!(""),
                    (ColTy::Int, None) => json!(-1),
                    (ColTy::Bool, None) => json!(false),
                    (ColTy::Json, None) => json!("null"),
                    (ColTy::Json, Some(v)) if !v.is_string() => json!(v.to_string()),
                    (_, Some(v)) => v.clone(),
                };
                ((*col).to_string(), v)
            })
            .collect()
    }

    /// A store holding one claim, one tension and one edge with every column set (and a claim
    /// with its required columns only, put second) exports every column of each row under its name with
    /// the value stored: one compact JSON object per line, keys sorted, rows in key order.
    #[test]
    fn corpus_export_writes_every_column_of_the_stores_rows() {
        let db = cozo::DbInstance::new("mem", "", "").unwrap();
        archon_docs::schema::ensure_doc_schema(&db).unwrap();
        corpus::ensure_corpus_schema(&db).unwrap();
        let mut edge = every_column(&corpus::SPEC_EDGES, "edge-every-column");
        // a JSON column given as a JSON value (as an imported citation edge gives locator_json) is stored as its text
        edge["locator_json"] = json!({"page": 3, "para_id": "para-1"});
        let required_only = json!({
            "claim_id": "claim-a-required-only", "entry_id": "entry-test", "claim_text": "A claim.",
            "provenance": "test", "derivation": "test"
        });
        let records: [(&RelationSpec, Vec<Value>); 3] = [
            (
                &corpus::SPEC_CLAIMS,
                vec![
                    every_column(&corpus::SPEC_CLAIMS, "claim-z-every-column"),
                    required_only,
                ],
            ),
            (
                &corpus::SPEC_TENSIONS,
                vec![every_column(&corpus::SPEC_TENSIONS, "tension-every-column")],
            ),
            (&corpus::SPEC_EDGES, vec![edge]),
        ];
        for (spec, recs) in &records {
            let rows = recs
                .iter()
                .map(|r| corpus::row_from_json(spec, r).unwrap())
                .collect();
            assert_eq!(corpus::put_rows(&db, None, spec, rows).unwrap(), recs.len());
        }
        let dir = tempfile::tempdir().unwrap();
        write_snapshot(&db, dir.path()).unwrap();

        let mut exported_rows = BTreeMap::new();
        for (spec, recs) in &records {
            let rel = spec.relation;
            let text = std::fs::read_to_string(dir.path().join(format!("{rel}.jsonl"))).unwrap();
            let mut want: Vec<BTreeMap<String, Value>> =
                recs.iter().map(|r| stored(spec, r)).collect();
            want.sort_by(|a, b| a[spec.key].as_str().cmp(&b[spec.key].as_str()));
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines.len(), want.len(), "{rel}");
            for (line, want) in lines.iter().zip(&want) {
                let got: BTreeMap<String, Value> = serde_json::from_str(line).unwrap();
                assert_eq!(
                    got.keys().collect::<Vec<_>>(),
                    want.keys().collect::<Vec<_>>(),
                    "{rel}: every column"
                );
                assert_eq!(&got, want, "{rel}: the stored values");
                // a BTreeMap serializes compactly in key order: the line is exactly that
                assert_eq!(
                    serde_json::to_string(&got).unwrap(),
                    *line,
                    "{rel}: keys sorted"
                );
            }
            exported_rows.insert(rel, lines.iter().map(|l| l.to_string()).collect::<Vec<_>>());
        }
        // rows in key order, not in the order they were put
        let claims = &exported_rows["corpus_claims"];
        assert!(
            claims[0]
                .starts_with(r#"{"analytic_anchor_json":"null","build_provenance_json":"null","#)
        );
        assert!(claims[0].contains(r#""claim_id":"claim-a-required-only""#));
        assert!(claims[1].contains(r#""claim_id":"claim-z-every-column""#));
        // the columns the issue names reach the export with the values stored
        let claim: Value = serde_json::from_str(&claims[1]).unwrap();
        assert_eq!(
            claim["locus_json"],
            json!(r#"{"column":"locus_json","ids":["claim-z-every-column"]}"#)
        );
        assert_eq!(claim["needs_human_review"], json!(true));
        assert_eq!(
            claim["schema_version"],
            json!("schema_version of claim-z-every-column")
        );
        let tension: Value = serde_json::from_str(&exported_rows["corpus_tensions"][0]).unwrap();
        assert_eq!(tension["directed"], json!(true));
        assert_eq!(
            tension["evidence_locus_a"],
            json!("evidence_locus_a of tension-every-column")
        );
        let edge: Value = serde_json::from_str(&exported_rows["corpus_edges"][0]).unwrap();
        assert_eq!(
            edge["locator_json"],
            json!(r#"{"page":3,"para_id":"para-1"}"#)
        );
        assert_eq!(
            edge["deriving_unit"],
            json!("deriving_unit of edge-every-column")
        );
        let counts: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("counts.json")).unwrap())
                .unwrap();
        assert_eq!(
            [
                &counts["corpus_claims"],
                &counts["corpus_tensions"],
                &counts["corpus_edges"]
            ],
            [&json!(2), &json!(1), &json!(1)]
        );
        assert_eq!(counts["doc_paragraphs"], json!(0));
        let sums = std::fs::read_to_string(dir.path().join("SHA256SUMS")).unwrap();
        assert_eq!(sums.lines().count(), SNAPSHOT_RELATIONS.len());
    }
}
