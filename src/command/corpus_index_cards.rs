//! Study cards: `corpus-index import-cards`, `card-coverage`, `dump-cards` and
//! `clear-cards`. Split out of `corpus_index.rs`. `import-relevance` writes the relevance
//! pass's blocks into `card_relevance`, each with the sha256 of the card it was written on;
//! `import-cards` (a card of other bytes) and `clear-cards` drop the document's row.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use super::corpus_index::open_db;

/// `corpus-index import-cards <path>`.
pub(crate) fn import_cards(path: PathBuf) -> Result<()> {
    use archon_knowledge::cards;
    let (db, dbp) = open_db()?;
    let files: Vec<PathBuf> = if path.is_dir() {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&path)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.to_string_lossy().ends_with(".bundle.json"))
            .collect();
        v.sort();
        v
    } else {
        vec![path.clone()]
    };
    if files.is_empty() {
        bail!(
            "import-cards: no *.bundle.json files under {} — importing nothing is not an import",
            path.display()
        );
    }
    let (mut docs, mut anchors, mut results, mut stats, mut dropped, mut refused) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    for f in &files {
        let b: cards::Bundle = serde_json::from_str(&std::fs::read_to_string(f)?)
            .with_context(|| format!("parse {}", f.display()))?;
        let texts = cards::load_texts(&db, &b.document_id)
            .map_err(|e| anyhow!("import-cards {}: {e}", b.document_id))?;
        let s = cards::import_bundle(&db, Some(&dbp), &b, &texts)
            .map_err(|e| anyhow!("import-cards {}: {e}", b.document_id))?;
        if !s.refused.is_empty() {
            refused += 1;
            for r in &s.refused {
                eprintln!("import-cards: refused {}: {r}", b.document_id);
            }
            continue;
        }
        docs += 1;
        anchors += s.anchors;
        results += s.results;
        stats += s.statistics;
        dropped += s.relevance_dropped;
        println!(
            "import-cards: {} anchors {} results {} statistic elements {} (replaced {} card row; dropped {} relevance row)",
            b.document_id,
            s.anchors,
            s.results,
            s.statistics,
            s.removed_before,
            s.relevance_dropped
        );
    }
    println!(
        "import-cards: {docs} card(s) imported; anchors {anchors}; results {results}; statistic elements {stats}; relevance rows dropped {dropped}; refused {refused}"
    );
    if refused > 0 {
        bail!(
            "import-cards: {refused} card(s) refused (reasons above); nothing was written for them"
        );
    }
    Ok(())
}

/// The `doc-*.json` block files of a directory (sorted), or the one file given. `relevance/` holds other
/// files beside the blocks (`run-ledger.jsonl`, `dry-run.json`, `raw/`, `superseded/`): only `doc-*.json`
/// are blocks.
fn relevance_files(path: &Path) -> Result<Vec<PathBuf>> {
    if !path.exists() {
        bail!("import-relevance: {} does not exist", path.display());
    }
    if !path.is_dir() {
        return Ok(vec![path.to_path_buf()]);
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir(path)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter(|p| {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            name.starts_with("doc-") && name.ends_with(".json")
        })
        .collect();
    v.sort();
    Ok(v)
}

/// `corpus-index import-relevance <dir|file> --app-context-sha256 <hex>`.
pub(crate) fn import_relevance(path: PathBuf, app_context_sha256: String) -> Result<()> {
    use archon_knowledge::cards;
    let want = app_context_sha256.trim().to_string();
    if want.len() != 64
        || !want
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        bail!(
            "import-relevance: --app-context-sha256 {want:?} is not a sha256 (64 lowercase hex); give the approved app-context file's sha256"
        );
    }
    let files = relevance_files(&path)?;
    if files.is_empty() {
        bail!(
            "import-relevance: no doc-*.json files under {} — importing nothing is not an import",
            path.display()
        );
    }
    let (db, dbp) = open_db()?;
    let (mut imported, mut replaced, mut refused) = (0usize, 0usize, 0usize);
    for f in &files {
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let file_doc = name.strip_suffix(".json").unwrap_or(&name).to_string();
        let parsed = std::fs::read_to_string(f)
            .map_err(|e| format!("cannot read it: {e}"))
            .and_then(|t| {
                serde_json::from_str::<cards::RelevanceFile>(&t)
                    .map_err(|e| format!("not a {} file: {e}", cards::RELEVANCE_FORMAT))
            });
        let reasons = match parsed {
            Err(why) => vec![why],
            Ok(rf) => {
                let s = cards::import_relevance(&db, Some(&dbp), &rf, Some(&file_doc), &want)
                    .map_err(|e| anyhow!("import-relevance {name}: {e}"))?;
                if let Some(kept) = s.upgraded {
                    println!(
                        "import-relevance: card_relevance upgraded (column card_sha256 added): {kept} rows kept, their card_sha256 \"\" (not recorded) until their blocks are re-imported"
                    );
                }
                if s.refused.is_empty() {
                    match &s.replaced {
                        None => {
                            imported += 1;
                            println!("import-relevance: {} imported", s.document_id);
                        }
                        Some(r) => {
                            replaced += 1;
                            println!(
                                "import-relevance: {} replaced (its earlier row: app context {}, run {}, card {})",
                                s.document_id,
                                r.str("app_context_sha256"),
                                r.str("run_id"),
                                shown_card(r.str("card_sha256"))
                            );
                        }
                    }
                }
                s.refused
            }
        };
        if !reasons.is_empty() {
            refused += 1;
            for r in &reasons {
                eprintln!("import-relevance: refused {name}: {r}");
            }
        }
    }
    println!(
        "import-relevance: imported {imported}, replaced {replaced}, refused {refused} ({} files; app context {want})",
        files.len()
    );
    if refused > 0 {
        bail!(
            "import-relevance: {refused} block(s) refused (reasons above); nothing was written for them"
        );
    }
    Ok(())
}

/// A relevance row's `card_sha256` as the messages show it: "" is a row whose card was not recorded.
fn shown_card(sha: &str) -> &str {
    if sha.is_empty() { "not recorded" } else { sha }
}

/// `corpus-index card-coverage [--doc <id>]`.
pub(crate) fn card_coverage(doc: Option<String>) -> Result<()> {
    let (db, _p) = open_db()?;
    let c = archon_knowledge::cards::coverage(&db, doc.as_deref()).map_err(|e| anyhow!("{e}"))?;
    println!(
        "card-coverage: documents {} · cards {} · complete {} · incomplete {} · missing {} · relevance {} · relevance stale {} · relevance orphan {} · relevance missing {}",
        c.documents,
        c.cards,
        c.complete,
        c.incomplete,
        c.missing,
        c.relevance,
        c.relevance_stale,
        c.relevance_orphan,
        c.relevance_missing
    );
    Ok(())
}

/// `corpus-index dump-cards --doc <id>`.
pub(crate) fn dump_cards(doc: String) -> Result<()> {
    let (db, _p) = open_db()?;
    let (head, anchors) =
        archon_knowledge::cards::dump_document(&db, &doc).map_err(|e| anyhow!("{e}"))?;
    let relevance =
        archon_knowledge::cards::relevance_row(&db, &doc).map_err(|e| anyhow!("{e}"))?;
    let Some(head) = head else {
        if relevance.is_some() {
            bail!(
                "dump-cards: no study card for {doc}, and a card_relevance row without a card (an orphan; `clear-cards --doc {doc}` drops it)"
            );
        }
        bail!("dump-cards: no study card for {doc}");
    };
    println!("{head}");
    println!(
        "{}",
        archon_knowledge::cards::relevance_dump_line(relevance.as_ref())
    );
    for a in &anchors {
        println!("{a}");
    }
    let rel = match &relevance {
        Some(r) => {
            let have = archon_knowledge::cards::card_json_sha256(&db, &doc)
                .map_err(|e| anyhow!("{e}"))?
                .unwrap_or_default();
            let card = match r.str("card_sha256") {
                "" => "card not recorded: stale".to_string(),
                s if s == have => "written on this card".to_string(),
                s => format!("written on another card {s}: stale"),
            };
            format!(
                "1 relevance row (app context {}; {card})",
                r.str("app_context_sha256")
            )
        }
        None => "no relevance row".to_string(),
    };
    eprintln!(
        "dump-cards: 1 card, {} anchors and {rel} for {doc}",
        anchors.len()
    );
    Ok(())
}

/// `corpus-index clear-cards --doc <id>`.
pub(crate) fn clear_cards(doc: String) -> Result<()> {
    let (db, dbp) = open_db()?;
    let c = archon_knowledge::cards::clear_document(&db, Some(&dbp), &doc)
        .map_err(|e| anyhow!("{e}"))?;
    if c.cards == 0 && c.relevance == 0 {
        bail!("clear-cards: {doc} had no study card — nothing to clear is not a success");
    }
    if c.cards == 0 {
        println!(
            "clear-cards: {doc}: no study card; its orphan card_relevance row dropped (relevance rows dropped {})",
            c.relevance
        );
        return Ok(());
    }
    println!(
        "clear-cards: {doc}: its card, results, anchors and statistic elements removed; relevance rows dropped {}",
        c.relevance
    );
    Ok(())
}
