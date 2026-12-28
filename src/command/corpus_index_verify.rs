//! Tier-2 mandatory verification (2026-08-05): the `--verify-quotes` gate for
//! `corpus-index import clauses`.
//!
//! Every ANCHORED incoming clause (one carrying an `archon:<doc>` text_layer_id)
//! must locate its quote inside that document — exact match, or fuzzy similarity
//! >= 0.90 (the house match_kind gate) — or the record is QUARANTINED instead of
//! written. Entries are born verified; the post-hoc stale-row sweeps of 2026-08-04
//! become structurally unnecessary. Unanchored rows (empty text_layer_id — the
//! cited-only class) and non-archon refs skip the gate by design.
//!
//! A quote found exact only with the document's
//! display-equation rows left out (`steps_over`) passes, but it is counted and
//! named apart — `N exact stepping over display equations` in the count line and one
//! `quote gate: stepped: …` line per record ('exact, stepping over (43), (44), (45) on
//! p19') — never as plain exact, so such quotes can be seen.

use archon_docs::quote_verify::{self, MatchKind, QuoteLocation, Verdict};
use cozo::DbInstance;

pub(crate) const FUZZY_FLOOR: f64 = 0.90;

#[derive(Default)]
pub(crate) struct QuoteGateStats {
    /// Exact as the document's text reads.
    pub exact: usize,
    /// Exact only with display-equation rows left out: passed, counted apart.
    pub stepped: usize,
    pub fuzzy: usize,
    pub skipped_unanchored: usize,
    pub rejected: usize,
    /// One line per stepped record: its source line, clause, document, the rows it steps over
    /// and the start of its quote.
    pub stepped_records: Vec<String>,
}

impl QuoteGateStats {
    /// The gate's report: the count line (every verdict its own count), then one line per
    /// record that passed stepping over display equations.
    pub fn summary(&self) -> String {
        let mut out = format!(
            "quote gate: {} exact, {} exact stepping over display equations, {} fuzzy>={FUZZY_FLOOR}, \
             {} unanchored (skipped), {} rejected",
            self.exact, self.stepped, self.fuzzy, self.skipped_unanchored, self.rejected
        );
        for r in &self.stepped_records {
            out.push_str("\nquote gate: stepped: ");
            out.push_str(r);
        }
        out
    }
}

/// A stepped record's line: where it is, what it steps over, how its quote begins.
fn stepped_record(
    line: usize,
    obj: &serde_json::Value,
    doc_id: &str,
    loc: &QuoteLocation,
    quote: &str,
) -> String {
    let clause = obj
        .get("clause_id")
        .and_then(|v| v.as_str())
        .unwrap_or("(no clause_id)");
    let start: String = quote.chars().take(60).collect();
    let more = if quote.chars().count() > 60 {
        "…"
    } else {
        ""
    };
    format!(
        "line {line}, clause {clause}, {doc_id}: {} — \"{start}{more}\"",
        loc.verdict_label()
    )
}

/// A record that passed (or skipped) the gate: (source line, record).
pub(crate) type PassedRecord = (usize, serde_json::Value);
/// A record the gate rejected: (source line, record, human-readable reason).
pub(crate) type RejectedRecord = (usize, serde_json::Value, String);

/// Map source_id → archon_document_id for every registered corpus source. Used by the
/// anchored-omission guard: an unanchored clause whose source IS ingested is suspicious.
pub(crate) fn load_source_doc_map(db: &DbInstance) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    if let Ok(rows) = db.run_script(
        "?[source_id, archon_document_id] := \
         *corpus_sources{source_id, archon_document_id}",
        Default::default(),
        cozo::ScriptMutability::Immutable,
    ) {
        for r in rows.rows {
            if let (Some(sid), Some(did)) = (r[0].get_str(), r[1].get_str()) {
                map.insert(sid.to_string(), did.to_string());
            }
        }
    }
    map
}

/// Partition clause records into (passing, rejected-with-reason). Passing includes
/// legitimately unanchored rows (cited-only sources); rejected rows carry a
/// human-readable reason for the quarantine sidecar. Never mutates records.
///
/// Adversarial-review hardening (2026-08-05):
/// - a NON-archon text_layer scheme is rejected (previously it silently skipped the
///   gate — the "unverified quotes wearing cited-only camouflage" hole);
/// - an unanchored row whose source row carries a non-empty archon_document_id is
///   rejected (the gate-dodge-by-omission hole): if the source is ingested, anchor
///   the quote.
pub(crate) fn gate_clause_records(
    db: &DbInstance,
    records: Vec<PassedRecord>,
) -> (Vec<PassedRecord>, Vec<RejectedRecord>, QuoteGateStats) {
    let mut pass = Vec::new();
    let mut reject = Vec::new();
    let mut stats = QuoteGateStats::default();
    let source_docs = load_source_doc_map(db);

    for (line, obj) in records {
        let raw_layer = obj
            .get("text_layer_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let doc = raw_layer.strip_prefix("archon:").map(str::to_string);
        let Some(doc_id) = doc.filter(|d| d.starts_with("doc-")) else {
            if !raw_layer.is_empty() {
                stats.rejected += 1;
                reject.push((
                    line,
                    obj,
                    format!(
                        "unrecognized text_layer_id scheme '{raw_layer}' — new rows must \
                         use 'archon:<doc-id>' (verified) or empty (cited-only)"
                    ),
                ));
                continue;
            }
            let sid = obj
                .get("source_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(did) = source_docs.get(&sid).filter(|d| !d.is_empty()) {
                stats.rejected += 1;
                reject.push((
                    line,
                    obj,
                    format!(
                        "unanchored row but source '{sid}' is ingested as {did} — anchor \
                         the quote (text_layer_id archon:{did}); unanchored rows are for \
                         cited-only sources"
                    ),
                ));
                continue;
            }
            stats.skipped_unanchored += 1;
            pass.push((line, obj));
            continue;
        };
        let quote = obj
            .get("normalized_quote")
            .and_then(|v| v.as_str())
            .filter(|q| !q.trim().is_empty())
            .or_else(|| obj.get("quote").and_then(|v| v.as_str()))
            .unwrap_or("")
            .trim()
            .to_string();
        if quote.split_whitespace().count() < 4 {
            stats.rejected += 1;
            reject.push((line, obj, "anchored row with <4-word quote".into()));
            continue;
        }
        match quote_verify::find_fragment_bboxes(db, &doc_id, &quote) {
            Ok(Some(loc)) if loc.match_kind == MatchKind::Exact => {
                if loc.verdict() == Verdict::Stepped {
                    stats.stepped += 1;
                    let named = stepped_record(line, &obj, &doc_id, &loc, &quote);
                    stats.stepped_records.push(named);
                } else {
                    stats.exact += 1;
                }
                pass.push((line, obj));
            }
            Ok(Some(loc)) if loc.similarity >= FUZZY_FLOOR => {
                // A quote that carries an ellipsis and only verifies fuzzy is an
                // elision/splice — a defect class with 420 legacy instances.
                // A source-OWN ellipsis verifies exact and never reaches this arm.
                if quote.contains('…') || quote.contains("...") {
                    stats.rejected += 1;
                    reject.push((
                        line,
                        obj,
                        format!(
                            "quote carries an ellipsis and verifies only fuzzy \
                             ({:.2}) — an elided/spliced quote; quote contiguous \
                             text instead (a source-own ellipsis verifies exact \
                             and passes)",
                            loc.similarity
                        ),
                    ));
                } else {
                    stats.fuzzy += 1;
                    pass.push((line, obj));
                }
            }
            Ok(Some(loc)) => {
                stats.rejected += 1;
                reject.push((
                    line,
                    obj,
                    format!(
                        "quote verifies below threshold in {doc_id} \
                         (similarity {:.2} < {FUZZY_FLOOR})",
                        loc.similarity
                    ),
                ));
            }
            Ok(None) => {
                stats.rejected += 1;
                reject.push((line, obj, format!("quote not found in {doc_id}")));
            }
            Err(e) => {
                stats.rejected += 1;
                reject.push((line, obj, format!("verify-quote error for {doc_id}: {e}")));
            }
        }
    }
    (pass, reject, stats)
}

/// Source-identity guard (adversarial-review hardening, 2026-08-05). The store is a
/// keyed upsert, so a colliding `source_id` silently replaces the existing row and
/// cross-wires every clause citing it (real case: two Elpidorou-2018 papers). Reject:
/// - an incoming source whose `source_id` exists with a DIFFERENT identity
///   (sha256 or bibliography title), unless `allow_replace`;
/// - an incoming source whose `archon_document_id` is already registered under a
///   DIFFERENT source_id (same work authored twice under two slugs).
pub(crate) fn gate_source_records(
    db: &DbInstance,
    records: Vec<PassedRecord>,
    allow_replace: bool,
) -> (Vec<PassedRecord>, Vec<RejectedRecord>, usize) {
    let mut existing: std::collections::BTreeMap<String, (String, String, String)> =
        Default::default();
    let mut doc_owner: std::collections::BTreeMap<String, String> = Default::default();
    if let Ok(rows) = db.run_script(
        "?[source_id, sha256, archon_document_id, bibliography_json] := \
         *corpus_sources{source_id, sha256, archon_document_id, bibliography_json}",
        Default::default(),
        cozo::ScriptMutability::Immutable,
    ) {
        for r in rows.rows {
            let sid = r[0].get_str().unwrap_or("").to_string();
            let sha = r[1].get_str().unwrap_or("").to_string();
            let did = r[2].get_str().unwrap_or("").to_string();
            let title = serde_json::from_str::<serde_json::Value>(r[3].get_str().unwrap_or(""))
                .ok()
                .and_then(|b| b.get("title").and_then(|t| t.as_str()).map(str::to_string))
                .unwrap_or_default();
            if !did.is_empty() {
                doc_owner.insert(did.clone(), sid.clone());
            }
            existing.insert(sid, (sha, did, title));
        }
    }
    let mut pass = Vec::new();
    let mut reject = Vec::new();
    let mut rejected = 0usize;
    for (line, obj) in records {
        let sid = obj
            .get("source_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let sha = obj
            .get("sha256")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let did = obj
            .get("archon_document_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = obj
            .get("bibliography_json")
            .and_then(|v| v.get("title"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(owner) = doc_owner
            .get(&did)
            .filter(|o| !did.is_empty() && **o != sid)
            .cloned()
        {
            rejected += 1;
            reject.push((
                line,
                obj,
                format!(
                    "document {did} is already registered under source '{owner}' — one \
                     work must not carry two source ids (duplicate authoring?)"
                ),
            ));
            continue;
        }
        if !allow_replace && let Some((ex_sha, _ex_did, ex_title)) = existing.get(&sid).cloned() {
            {
                let sha_conflict = !sha.is_empty() && !ex_sha.is_empty() && sha != ex_sha;
                let title_conflict = !title.is_empty() && !ex_title.is_empty() && title != ex_title;
                if sha_conflict || title_conflict {
                    rejected += 1;
                    reject.push((
                        line,
                        obj,
                        format!(
                            "source_id '{sid}' already exists with a different identity \
                             (stored title '{ex_title}') — a keyed upsert would silently \
                             cross-wire its clauses; pick a distinct source_id or pass \
                             --replace-sources if this replacement is intentional"
                        ),
                    ));
                    continue;
                }
            }
        }
        pass.push((line, obj));
    }
    (pass, reject, rejected)
}

#[cfg(test)]
#[path = "corpus_index_verify_tests.rs"]
mod tests;
