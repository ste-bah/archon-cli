//! `corpus-index probes`: the per-document coverage report (spatial, locator and
//! sentence coverage, ligature and OCR damage, duplicate page hashes per document),
//! written to `corpus-import/corpus-probes.json`. Split out of `corpus_index.rs`
//! (the layer subcommands each live in their own sibling module).

use std::path::Path;

use anyhow::{Context, Result, anyhow};

use super::corpus_index::open_db;

/// `corpus-index probes`: the per-document coverage report. The totals are printed before the
/// report is written, so they are there when it cannot be.
pub(crate) fn probes() -> Result<()> {
    let (db, path) = open_db()?;
    let run = |script: &str| -> Result<cozo::NamedRows> {
        db.run_script(
            script,
            Default::default(),
            cozo::ScriptMutability::Immutable,
        )
        .map_err(|e| anyhow!("probe query failed: {e}"))
    };
    let srcs = run("?[document_id, source_path] := *doc_sources{document_id, source_path}")?;
    let mut path_of = std::collections::HashMap::new();
    for r in &srcs.rows {
        path_of.insert(
            r[0].get_str().unwrap_or_default().to_string(),
            r[1].get_str()
                .unwrap_or_default()
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string(),
        );
    }
    let spatial = run("?[chunk_id] := *doc_chunk_spatial{chunk_id}")?;
    let spatial_ids: std::collections::HashSet<String> = spatial
        .rows
        .iter()
        .filter_map(|r| r[0].get_str().map(str::to_string))
        .collect();
    // duplicate page-text hashes per document (the audited identical-pages class)
    let pages = run("?[document_id, text_hash] := *doc_pages{page_id, document_id, text_hash}")?;
    let mut page_hashes: std::collections::HashMap<String, Vec<String>> = Default::default();
    for r in &pages.rows {
        page_hashes
            .entry(r[0].get_str().unwrap_or_default().to_string())
            .or_default()
            .push(r[1].get_str().unwrap_or_default().to_string());
    }
    let mut dup_docs = Vec::new();
    for (doc, hs) in &page_hashes {
        let real: Vec<&String> = hs
            .iter()
            .filter(|h| !h.is_empty() && *h != "none")
            .collect();
        let distinct: std::collections::HashSet<&&String> = real.iter().collect();
        if real.len() >= 3 && distinct.len() < real.len() {
            dup_docs.push(serde_json::json!({
                "document_id": doc,
                "pages_with_text": real.len(),
                "distinct_hashes": distinct.len(),
            }));
        }
    }
    // sentence layer (S2/S3) stats per chunk → per doc
    let sent = run("?[chunk_id, count(sentence_idx), sum(has_bbox)] := \
         *doc_chunk_sentences{chunk_id, sentence_idx, bbox}, \
         has_bbox = if(bbox == '', 0, 1)")
    .unwrap_or_else(|_| cozo::NamedRows::new(vec![], vec![]));
    let mut sent_of: std::collections::HashMap<String, (i64, i64)> = Default::default();
    for r in &sent.rows {
        sent_of.insert(
            r[0].get_str().unwrap_or_default().to_string(),
            (
                r[1].get_int().unwrap_or(0),
                r[2].get_int()
                    .unwrap_or(r[2].get_float().unwrap_or(0.0) as i64),
            ),
        );
    }
    let locs = run("?[document_id, count(locator_id)] := *doc_locators{locator_id, document_id}")?;
    let mut loc_of = std::collections::HashMap::new();
    for r in &locs.rows {
        loc_of.insert(
            r[0].get_str().unwrap_or_default().to_string(),
            r[1].get_int().unwrap_or(0),
        );
    }
    const LIG: &[&str] = &[
        "benefcial",
        "signifcant",
        "difcult",
        "specifcally",
        "confdence",
        "benefts",
        "signifcance",
        "efcient",
        "infuence",
        "refect ",
        "frst ",
        "fnd ",
    ];
    const OCR: &[&str] = &["pnractical", "consiaered", "Involvernent", "1tsely"];
    let chunks =
        run("?[document_id, chunk_id, content] := *doc_chunks{chunk_id, document_id, content}")?;
    #[derive(Default)]
    struct Row {
        chunks: i64,
        spatial: i64,
        lig: i64,
        ocr: i64,
        sentences: i64,
        sent_bbox: i64,
    }
    let mut per: std::collections::BTreeMap<String, Row> = Default::default();
    for r in &chunks.rows {
        let doc = r[0].get_str().unwrap_or_default().to_string();
        let cid = r[1].get_str().unwrap_or_default();
        let content = r[2].get_str().unwrap_or_default();
        let e = per.entry(doc).or_default();
        e.chunks += 1;
        if spatial_ids.contains(cid) {
            e.spatial += 1;
        }
        if let Some(&(n, nb)) = sent_of.get(cid) {
            e.sentences += n;
            e.sent_bbox += nb;
        }
        e.lig += LIG
            .iter()
            .map(|p| content.matches(p).count() as i64)
            .sum::<i64>();
        e.ocr += OCR
            .iter()
            .map(|p| content.matches(p).count() as i64)
            .sum::<i64>();
    }
    let mut out = Vec::new();
    let (mut tot_c, mut tot_s, mut docs_lig, mut docs_full) = (0i64, 0i64, 0usize, 0usize);
    for (doc, row) in &per {
        tot_c += row.chunks;
        tot_s += row.spatial;
        if row.lig > 0 {
            docs_lig += 1;
        }
        if row.spatial == row.chunks {
            docs_full += 1;
        }
        out.push(serde_json::json!({
            "document_id": doc,
            "source": path_of.get(doc).cloned().unwrap_or_default(),
            "chunks": row.chunks,
            "spatial_rows": row.spatial,
            "spatial_coverage": (row.spatial as f64 / row.chunks.max(1) as f64 * 1000.0).round() / 1000.0,
            "locators": loc_of.get(doc).copied().unwrap_or(0),
            "ligature_hits": row.lig,
            "ocr_damage_hits": row.ocr,
            "sentences": row.sentences,
            "sentences_with_bbox": row.sent_bbox,
        }));
    }
    let report = serde_json::json!({
        "generated_by": "archon corpus-index probes",
        "documents": out.len(),
        "total_chunks": tot_c,
        "total_spatial_rows": tot_s,
        "spatial_coverage_overall": (tot_s as f64 / tot_c.max(1) as f64 * 1000.0).round() / 1000.0,
        "docs_with_full_spatial": docs_full,
        "docs_with_ligature_dropout": docs_lig,
        "docs_with_duplicate_page_hashes": dup_docs,
        "per_document": out,
    });
    let dest = path
        .parent()
        .unwrap_or(Path::new("."))
        .join("corpus-import/corpus-probes.json");
    println!(
        "documents: {} | chunks: {tot_c} | spatial coverage: {:.1}% | full-spatial docs: {} | ligature-affected docs: {}",
        out.len(),
        tot_s as f64 / tot_c.max(1) as f64 * 100.0,
        docs_full,
        docs_lig
    );
    write_report(&dest, &report)?;
    println!("written: {}", dest.display());
    Ok(())
}

/// Writes the report, its folder first; an error names the path it was about.
fn write_report(dest: &Path, report: &serde_json::Value) -> Result<()> {
    if let Some(folder) = dest.parent() {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("cannot create the folder {}", folder.display()))?;
    }
    std::fs::write(dest, serde_json::to_string_pretty(report)?)
        .with_context(|| format!("cannot write {}", dest.display()))
}
