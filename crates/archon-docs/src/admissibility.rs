//! Inline admissibility gate (index-overhaul Phase E → "runs on every ingest").
//!
//! The E0 corpus probes measure damage after the fact; this module runs the
//! same checks per document INSIDE the ingest, before the Ingested status flip,
//! so a damaged extraction can never be admitted silently:
//!
//!   FAIL  — ligature dropout markers in chunk text (the pypdfium2 4.30.0 class:
//!           `beneficial`→`benefcial`; citation-fatal, invisible to later checks);
//!           one such word among many correct ones is a misprint and only a warning;
//!   FAIL  — zero chunks for a text-bearing media type (degenerate extraction);
//!   FAIL  — chunks exist but the sentence layer is empty (invariant breach);
//!   FAIL  — zero spatial rows for a PDF whose extractor fell back to flat text (the
//!           bbox-less fallback class, Marker's or the native sidecar's; for Marker:
//!           whole-doc GPU OOM → CPU timeout → text-chunk fallback silently
//!           zeroed B&T's 99.5% spatial layer, F1 2026-07-31 — never "ok");
//!   WARN  — duplicate page-text hashes (the audited identical-pages class);
//!   WARN  — known OCR-damage tokens.
//!
//! `ARCHON_ADMISSIBILITY=warn` downgrades failures to warnings; `off` skips the
//! gate. Default is enforcing.

use cozo::{DbInstance, ScriptMutability};

use crate::admissibility_ligatures::LostLigatures;
use crate::errors::DocsError;

/// Known shredded-OCR tokens from the audited corpus (warning-class).
const OCR_DAMAGE_MARKERS: &[&str] = &["pnractical", "consiaered", "Involvernent", "1tsely"];

#[derive(Clone, Debug, Default)]
pub struct AdmissibilityReport {
    pub chunks: usize,
    pub sentences: usize,
    pub spatial_chunks: usize,
    pub ligature_hits: usize,
    pub ocr_damage_hits: usize,
    pub failures: Vec<String>,
    pub warnings: Vec<String>,
}

enum Mode {
    Enforce,
    Warn,
    Off,
}

/// Admission mode for ingested evidence: `enforce` (default), `warn`, or `off`.
pub const ADMISSIBILITY_ENV: &str = "ARCHON_ADMISSIBILITY";

fn mode() -> Mode {
    match std::env::var(ADMISSIBILITY_ENV)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "off" | "0" => Mode::Off,
        "warn" => Mode::Warn,
        _ => Mode::Enforce,
    }
}

fn storage(e: impl std::fmt::Display) -> DocsError {
    DocsError::Storage {
        message: e.to_string(),
    }
}

/// Run the admissibility checks for one freshly ingested document.
/// `expect_text` is false for pure-image media (empty OCR is legitimate there).
/// `expect_spatial` is true for PDFs: every PDF pipeline (Marker or block-layer)
/// produces spatial rows, so a PDF with chunks but ZERO spatial rows is the
/// bbox-less fallback signature and must not be admitted as ok.
/// Returns the report; `report.failures` is non-empty when the document must
/// NOT be admitted (already downgraded to warnings in `warn` mode).
pub fn check_document(
    db: &DbInstance,
    document_id: &str,
    expect_text: bool,
    expect_spatial: bool,
) -> Result<AdmissibilityReport, DocsError> {
    let mut report = AdmissibilityReport::default();
    let mode = mode();
    if matches!(mode, Mode::Off) {
        return Ok(report);
    }

    let param = |v: &str| {
        let mut p = std::collections::BTreeMap::new();
        p.insert("d".to_string(), cozo::DataValue::from(v));
        p
    };

    let chunks = db
        .run_script(
            "?[page_start, chunk_index, chunk_id, page_end, content] := *doc_chunks{chunk_id, \
             document_id, page_start, page_end, chunk_index, content}, document_id = $d \
             :order page_start, chunk_index",
            param(document_id),
            ScriptMutability::Immutable,
        )
        .map_err(storage)?;
    report.chunks = chunks.rows.len();
    for row in &chunks.rows {
        let content = row[4].get_str().unwrap_or_default();
        report.ocr_damage_hits += OCR_DAMAGE_MARKERS
            .iter()
            .map(|m| content.matches(m).count())
            .sum::<usize>();
    }

    let texts = chunks
        .rows
        .iter()
        .map(|row| row[4].get_str().unwrap_or_default());
    let lost = LostLigatures::of(texts);
    report.ligature_hits = lost.hits;

    let sentences = db
        .run_script(
            "?[count(sentence_idx)] := *doc_chunks{chunk_id, document_id}, document_id = $d, \
             *doc_chunk_sentences{chunk_id, sentence_idx}",
            param(document_id),
            ScriptMutability::Immutable,
        )
        .map_err(storage)?;
    report.sentences = sentences
        .rows
        .first()
        .and_then(|r| r[0].get_int())
        .unwrap_or(0) as usize;

    let spatial = db
        .run_script(
            "?[count(chunk_id)] := *doc_chunks{chunk_id, document_id}, document_id = $d, \
             *doc_chunk_spatial{chunk_id}",
            param(document_id),
            ScriptMutability::Immutable,
        )
        .map_err(storage)?;
    report.spatial_chunks = spatial
        .rows
        .first()
        .and_then(|r| r[0].get_int())
        .unwrap_or(0) as usize;

    let pages = db
        .run_script(
            "?[text_hash] := *doc_pages{page_id, document_id, text_hash}, document_id = $d",
            param(document_id),
            ScriptMutability::Immutable,
        )
        .map_err(storage)?;
    let real_hashes: Vec<&str> = pages
        .rows
        .iter()
        .filter_map(|r| r[0].get_str())
        .filter(|h| !h.is_empty() && *h != "none")
        .collect();
    let distinct: std::collections::HashSet<&&str> = real_hashes.iter().collect();

    if lost.is_misprint() {
        let row = &chunks.rows[lost.first];
        let pages = match (row[0].get_int(), row[3].get_int()) {
            (Some(from), Some(to)) if to > from => format!("pages {from} to {to}"),
            (from, _) => format!("page {}", from.unwrap_or_default()),
        };
        report.warnings.push(format!(
            "{0} stands {1} time(s) in the text without its fi, ff or fl, first on {pages}, beside {2} \
             correct words with an fi or ff. That can be a misprint, and a reader that loses the \
             ligatures of one font looks the same: compare the document there with its text \
             (archon docs search {0} --mode exact --doc {document_id} --debug). If more words lack \
             letters, do not cite the text as it is; ingest the document with another engine",
            lost.named(),
            lost.hits,
            lost.correct
        ));
    } else if lost.hits > 0 {
        report.failures.push(format!(
            "ligature dropout: {} word(s) of the text lack an fi, ff or fl ({}): the extraction lost \
             the ligature (with Marker, check its pypdfium2 version), or the document, or the OCR of \
             one of its images, spells it so; {ADMISSIBILITY_ENV}=warn admits the document",
            lost.words.len().max(lost.hits),
            lost.named()
        ));
    }
    if expect_text && report.chunks == 0 {
        report
            .failures
            .push("degenerate extraction: 0 chunks for a text-bearing media type".into());
    }
    if report.chunks > 0 && report.sentences == 0 {
        report.failures.push(format!(
            "no sentence in the text: its {} chunk(s) hold no prose, only formulas, for instance, or \
             the labels of a drawing",
            report.chunks
        ));
    }
    if expect_spatial && report.chunks > 0 && report.spatial_chunks == 0 {
        report.failures.push(format!(
            "bbox-less fallback extraction: 0 of {} chunks carry spatial rows for a PDF — \
             the coordinate extractor (Marker, or the native sidecar for this document) \
             failed and the text fell back to flat chunks; fix the extraction and reprocess \
             (for Marker, a windowed budget: marker_memory_budget_mb) instead of admitting",
            report.chunks
        ));
    }
    if real_hashes.len() >= 3 && distinct.len() < real_hashes.len() {
        report.warnings.push(format!(
            "duplicate page-text hashes: {} pages with text, only {} distinct",
            real_hashes.len(),
            distinct.len()
        ));
    }
    if report.ocr_damage_hits > 0 {
        report.warnings.push(format!(
            "known OCR-damage tokens: {} hit(s)",
            report.ocr_damage_hits
        ));
    }

    if matches!(mode, Mode::Warn) && !report.failures.is_empty() {
        let downgraded = report
            .failures
            .drain(..)
            .map(|f| format!("ADMISSIBILITY (downgraded): {f}"));
        report.warnings.extend(downgraded);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest_text::ingest_text_source;
    use crate::schema::ensure_doc_schema;

    fn test_db() -> DbInstance {
        let db = DbInstance::new("mem", "", "").unwrap();
        ensure_doc_schema(&db).unwrap();
        db
    }

    #[test]
    #[serial_test::serial(docs_global_state)]
    fn clean_document_is_admissible() {
        let db = test_db();
        let r = ingest_text_source(
            &db,
            "corpus/test/clean.txt",
            "text/plain",
            "A perfectly ordinary sentence about significant findings. Another one follows it.",
        )
        .unwrap();
        let report = check_document(&db, &r.document_id, true, false).unwrap();
        assert!(
            report.failures.is_empty(),
            "failures: {:?}",
            report.failures
        );
        assert!(report.chunks > 0 && report.sentences > 0);
    }

    #[test]
    #[serial_test::serial(docs_global_state)]
    fn ligature_dropout_is_a_failure() {
        let db = test_db();
        let r = ingest_text_source(
            &db,
            "corpus/test/damaged.txt",
            "text/plain",
            "The results were benefcial and signifcant across every trial we ran.",
        )
        .unwrap();
        let report = check_document(&db, &r.document_id, true, false).unwrap();
        assert_eq!(report.ligature_hits, 2);
        assert!(
            report.failures.iter().any(|f| f.contains("ligature")),
            "expected ligature failure, got {:?}",
            report.failures
        );
    }

    #[test]
    fn missing_document_reports_no_chunks() {
        let db = test_db();
        let report = check_document(&db, "doc-does-not-exist", true, false).unwrap();
        assert_eq!(report.chunks, 0);
        assert!(report.failures.iter().any(|f| f.contains("degenerate")));
    }

    #[test]
    #[serial_test::serial(docs_global_state)]
    fn bboxless_fallback_on_pdf_is_a_failure() {
        // The B&T/FCM class (F1 2026-07-31): chunks + sentences present but zero
        // spatial rows on a document whose pipeline should have produced them.
        let db = test_db();
        let r = ingest_text_source(
            &db,
            "corpus/test/fallback.pdf",
            "text/plain",
            "A chapter of perfectly extractable prose. It reads fine and hides the loss.",
        )
        .unwrap();
        let report = check_document(&db, &r.document_id, true, true).unwrap();
        assert_eq!(report.spatial_chunks, 0);
        assert!(
            report.failures.iter().any(|f| f.contains("bbox-less")),
            "expected bbox-less fallback failure, got {:?}",
            report.failures
        );
    }

    #[test]
    #[serial_test::serial(docs_global_state)]
    fn pdf_with_spatial_rows_is_admissible() {
        let db = test_db();
        let r = ingest_text_source(
            &db,
            "corpus/test/spatial.pdf",
            "text/plain",
            "A chapter of perfectly extractable prose. It reads fine and keeps its boxes.",
        )
        .unwrap();
        // give the first chunk a spatial row, as the Marker/block path would
        let chunks = db
            .run_script(
                "?[chunk_id] := *doc_chunks{chunk_id, document_id}, document_id = $d",
                {
                    let mut p = std::collections::BTreeMap::new();
                    p.insert(
                        "d".to_string(),
                        cozo::DataValue::from(r.document_id.as_str()),
                    );
                    p
                },
                ScriptMutability::Immutable,
            )
            .unwrap();
        let chunk_id = chunks.rows[0][0].get_str().unwrap().to_string();
        db.run_script(
            "?[chunk_id, page_num, super_box, blocks, coord_space, spatial_hash] <- \
             [[$c, 1, '[]', '[]', 'pdf', 'h']] \
             :put doc_chunk_spatial { chunk_id => page_num, super_box, blocks, coord_space, spatial_hash }",
            {
                let mut p = std::collections::BTreeMap::new();
                p.insert("c".to_string(), cozo::DataValue::from(chunk_id.as_str()));
                p
            },
            ScriptMutability::Mutable,
        )
        .unwrap();
        let report = check_document(&db, &r.document_id, true, true).unwrap();
        assert!(report.spatial_chunks > 0);
        assert!(
            !report.failures.iter().any(|f| f.contains("bbox-less")),
            "spatial layer present must not trip the fallback gate: {:?}",
            report.failures
        );
    }
}
