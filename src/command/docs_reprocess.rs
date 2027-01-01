use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use archon_docs::models::SourceDocument;
use archon_docs::vlm::factory::{
    self as vlm_factory, VlmProviderInitReport, VlmProviderInitStatus,
};
use archon_knowledge::pipeline::{IngestSource, PipelineEvent, PipelineOptions, ReprocessEnd};
use cozo::DbInstance;

use crate::command::docs::pipeline_output;

pub(crate) fn docs_db_path() -> PathBuf {
    crate::command::store_paths::evidence_db_path(&["ARCHON_DOCS_DB_PATH"])
}

pub(crate) fn open_docs_db() -> Result<Arc<DbInstance>> {
    archon_docs::acquire_docs_db(docs_db_path())
}

/// Effective policy for the workspace `dir` (system, user and workspace layers).
///
/// A policy file that is present but cannot be read or parsed is an ERROR, never the default:
/// the default routes PDFs through the native extractor, so a silent fallback would re-extract
/// the corpus down the wrong route with no message (postmortem 0002). An absent file is
/// not an error: the loader skips it and the default stands. A program that a policy file names
/// and may not choose is an error too: another one would read the documents in its place.
pub(crate) fn load_policy_in(dir: &Path) -> Result<archon_policy::EffectivePolicy> {
    use archon_policy::{PolicyError, ProgramUse, load_policy_to_run};
    load_policy_to_run(dir, ProgramUse::Documents).map_err(|e| match e {
        PolicyError::ProgramsRefused { .. } => {
            anyhow::anyhow!("nothing was ingested and no stored document was changed. {e}")
        }
        e => anyhow::anyhow!(e.refusal(dir)),
    })
}

/// [`load_policy_in`] for the current directory.
pub(crate) fn load_policy() -> Result<archon_policy::EffectivePolicy> {
    let cwd = std::env::current_dir().map_err(|e| {
        anyhow::anyhow!("cannot read the current directory to load the policy: {e}")
    })?;
    load_policy_in(&cwd)
}

pub(crate) async fn handle_reprocess(target: &str, options: PipelineOptions) -> Result<()> {
    let result = handle_reprocess_inner(target, options).await;
    archon_docs::vlm::clear_provider_blocking_safe().await;
    result
}

async fn handle_reprocess_inner(target: &str, options: PipelineOptions) -> Result<()> {
    // Policy first: a broken policy file stops the command before the store is opened.
    let policy = load_policy()?;
    let db_path = docs_db_path();
    let db = archon_docs::acquire_docs_db(&db_path)?;
    pipeline_output::prepare_index(&db, options);
    let vlm_report = vlm_factory::configure_registered_provider_blocking_safe(&policy).await;
    let docs = resolve_target_documents(&db, target)?;
    reprocess_documents(
        &db,
        &db_path,
        &policy,
        &vlm_report,
        &docs,
        "document evidence",
        options,
    )
    .await
}

/// Re-extracts `docs` through the default pipeline (`archon_knowledge::pipeline::ingest_path`):
/// each document is reprocessed, then the run is indexed, audited and compacted and its layers
/// are built, unless `options` defers them. `db_path` is where `db` is: the vectors are beside it.
pub(crate) async fn reprocess_documents(
    db: &DbInstance,
    db_path: &Path,
    policy: &archon_policy::EffectivePolicy,
    vlm_report: &VlmProviderInitReport,
    docs: &[SourceDocument],
    label: &str,
    options: PipelineOptions,
) -> Result<()> {
    if docs.is_empty() {
        anyhow::bail!("no documents matched for reprocess");
    }
    // Which native engine and interpreter born-digital PDFs go through, printed once:
    // the engine is policy-wide, so a wrong interpreter or engine is visible before the run.
    let pdf = &policy.docs.pdf;
    let mut coords = CoordTally::default();
    let mut print_error = None;
    let report = archon_knowledge::pipeline::ingest_path(
        db,
        Some(db_path),
        IngestSource::Reprocess(docs),
        policy,
        options,
        &mut |event| match &event {
            PipelineEvent::ReprocessStarted {
                total,
                read_ahead_jobs,
            } => {
                println!("Reprocessing {total} {label} document(s)");
                if docs.iter().any(|d| d.media_type == "application/pdf") {
                    println!("{}", native_extractor_banner(pdf, *read_ahead_jobs));
                }
                print_vlm_init_status(vlm_report);
            }
            PipelineEvent::Reprocessing { document, .. } => {
                println!(
                    "Reprocessing: {}  {}",
                    document.document_id, document.source_path
                );
            }
            PipelineEvent::Reprocessed(outcome) => match &outcome.result {
                Ok(result) => {
                    if !result.ingest.pipeline_failed {
                        coords.add(result.ingest.pdf_coord);
                    }
                    if let Err(e) = print_result(db, outcome.end, result, vlm_report) {
                        print_error.get_or_insert(e);
                    }
                }
                // The closing error names a fault of the run, once; here, what became of the
                // document: left as it was, or Failed when the sidecar had to run to show it.
                Err(err) if err.stops_a_reprocess() => {
                    println!("{}", stopped_line(db, &outcome.document_id))
                }
                Err(err) => println!("{}  {err}", heading(outcome.end, &outcome.document_id)),
            },
            _ => pipeline_output::print_stage(&event),
        },
    )
    .await?;
    if let Some(e) = print_error {
        return Err(e);
    }
    // The line `docs ingest` prints for a folder: where the boxes of the PDFs came from.
    if let Some(line) = coords.summary() {
        println!("{line}");
        if coords.none > 0 {
            println!(
                "  WARNING: {} PDF(s) landed in COORD_NONE — those chunks carry NO bboxes.",
                coords.none
            );
        }
    }
    // Non-zero, naming each, when a document failed.
    pipeline_output::finish(&report)
}

/// The line for the document a reprocess run stopped on, with its status as the store has it.
fn stopped_line(db: &DbInstance, document_id: &str) -> String {
    let status = match archon_docs::store::get_doc_source(db, document_id) {
        Ok(Some(doc)) => format!("its status is {:?}", doc.status),
        _ => "its status could not be read".to_string(),
    };
    format!("Stopped: {document_id}  a fault of the run; {status}")
}

/// The line that names a document and how it ended.
fn heading(end: ReprocessEnd, document_id: &str) -> String {
    match end {
        ReprocessEnd::Reprocessed => format!("Reprocessed: {document_id}"),
        ReprocessEnd::Failed => format!("Failed: {document_id}  its earlier evidence is gone"),
        ReprocessEnd::LeftAsItWas => format!("Left as it was: {document_id}"),
    }
}

/// Resolve a TARGET to documents: exact document ID first, then exact source path, then source
/// path prefix (literal and canonicalized).
///
/// Shared with `docs delete` so the two commands can never disagree about what a TARGET means.
pub(crate) fn resolve_target_documents(
    db: &DbInstance,
    target: &str,
) -> Result<Vec<SourceDocument>> {
    if let Some(doc) = archon_docs::store::get_doc_source(db, target)? {
        return Ok(vec![doc]);
    }

    let docs = archon_docs::store::list_doc_sources(db)?
        .into_iter()
        .filter(|doc| source_matches(target, &doc.source_path))
        .collect::<Vec<_>>();
    if docs.is_empty() {
        anyhow::bail!("no documents matched target `{target}`");
    }
    Ok(docs)
}

fn source_matches(target: &str, source: &str) -> bool {
    let target = target.trim();
    source == target
        || source.starts_with(path_prefix(target).as_str())
        || canonical_prefix_match(Path::new(target), Path::new(source))
}

fn path_prefix(path: &str) -> String {
    if path.ends_with(std::path::MAIN_SEPARATOR) {
        path.to_string()
    } else {
        format!("{path}{}", std::path::MAIN_SEPARATOR)
    }
}

fn canonical_prefix_match(target: &Path, source: &Path) -> bool {
    let Ok(target) = canonicalize_maybe_relative(target) else {
        return false;
    };
    let Ok(source) = canonicalize_maybe_relative(source) else {
        return false;
    };
    source.starts_with(target)
}

fn canonicalize_maybe_relative(path: &Path) -> Result<PathBuf, std::io::Error> {
    if path.is_absolute() {
        path.canonicalize().map(archon_shell::paths::plain)
    } else {
        std::env::current_dir()?
            .join(path)
            .canonicalize()
            .map(archon_shell::paths::plain)
    }
}

fn print_result(
    db: &DbInstance,
    end: ReprocessEnd,
    result: &archon_docs::reprocess::ReprocessDocumentResult,
    vlm_report: &VlmProviderInitReport,
) -> Result<()> {
    let chunks = archon_docs::store::list_chunks_for_doc(db, &result.ingest.document_id)?.len();
    println!("{}", heading(end, &result.ingest.document_id));
    println!("Source: {}", result.source_path);
    println!(
        "Cleared: {} chunk(s), {} page(s), {} artifact(s), {} image description(s)",
        result.cleared.chunks,
        result.cleared.pages,
        result.cleared.artifacts,
        result.cleared.image_descriptions
    );
    println!("Chunks: {chunks}");
    if let Some(coord) = result.ingest.pdf_coord {
        println!("{}", coord_line(coord));
    }
    if result.ingest.vlm_descriptions > 0 {
        println!(
            "VLM descriptions: {} via {}/{}",
            result.ingest.vlm_descriptions, vlm_report.provider, vlm_report.model
        );
    }
    print_pdf_metrics(&result.ingest);
    for warning in &result.ingest.warnings {
        println!("Warning: {warning}");
    }
    Ok(())
}

fn print_pdf_metrics(result: &archon_docs::ingest::IngestFileResult) {
    if result.pdf_embedded_images_extracted == 0 && result.pdf_pages_rendered == 0 {
        return;
    }
    println!(
        "PDF images: {} embedded extracted, {} skipped by filter, {} rendered page(s)",
        result.pdf_embedded_images_extracted,
        result.pdf_embedded_images_skipped_filter,
        result.pdf_pages_rendered
    );
    println!(
        "PDF image OCR: {} run(s), {} failure(s); VLM failures: {}",
        result.pdf_image_ocr_runs, result.pdf_image_ocr_failures, result.pdf_image_vlm_failures
    );
}

/// Where the boxes of one PDF came from, as every command prints it.
pub(crate) fn coord_line(coord: &str) -> String {
    format!("PDF coord: {coord}")
}

/// How many PDFs of one run have their boxes from each source; `docs ingest` of a folder and
/// `docs reprocess` print it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct CoordTally {
    pub(crate) marker: usize,
    pub(crate) native: usize,
    pub(crate) none: usize,
}

impl CoordTally {
    fn add(&mut self, coord: Option<&str>) {
        match coord {
            Some(archon_docs::block_chunking::COORD_MARKER) => self.marker += 1,
            Some(archon_docs::block_chunking::COORD_PDF_NATIVE) => self.native += 1,
            Some(archon_docs::block_chunking::COORD_NONE) => self.none += 1,
            _ => {}
        }
    }

    /// The tally line; `None` when no PDF carried a verdict.
    pub(crate) fn summary(&self) -> Option<String> {
        if self.marker + self.native + self.none == 0 {
            return None;
        }
        Some(coord_line(&format!(
            "{} doc(s) COORD_MARKER, {} COORD_PDF_NATIVE (real bboxes), \
             {} COORD_NONE (text fallback)",
            self.marker, self.native, self.none
        )))
    }
}

fn print_vlm_init_status(report: &VlmProviderInitReport) {
    match report.status {
        VlmProviderInitStatus::Registered => {
            println!("VLM provider: {}/{}", report.provider, report.model);
        }
        VlmProviderInitStatus::Skipped => {
            println!("Warning: VLM provider unavailable: {}", report.message);
        }
        VlmProviderInitStatus::Disabled => {}
    }
}

/// The line that an ingest and a reprocess print before the first PDF: the engine and the policy
/// file that names it, if one does, the interpreter the sidecar will run with and where it came
/// from (the resolver's own order, through `PdfNativeSource::interpreter_for`, so the user's venv is
/// named as the venv), and how many sidecars run at once. When the policy sends no PDF to the
/// extractor, the line names the setting and what reads the PDFs.
pub(crate) fn native_extractor_banner(
    pdf: &archon_policy::PdfPolicy,
    read_ahead_jobs: usize,
) -> String {
    if let Some(setting) = archon_docs::pdf_native_source::native_route_off(pdf) {
        let has_marker = pdf.marker_url.is_some() || pdf.marker_sidecar.is_some();
        let reader = if has_marker && pdf.use_token_aware_chunker() {
            "Marker reads the PDFs"
        } else {
            "pdftotext reads the PDFs, as plain text without boxes"
        };
        return format!("Native extractor: not used ({setting}); {reader}");
    }
    let chosen_by = match &pdf.pdf_native_engine_from {
        Some(file) => file.display().to_string(),
        None => "the default".to_string(),
    };
    let (python, from) = archon_docs::pdf_native_source::PdfNativeSource::interpreter_for(pdf);
    format!(
        "Native extractor: engine {} ({chosen_by}) via {python} ({}); {read_ahead_jobs} sidecar(s) \
         at once",
        pdf.pdf_native_engine.as_str(),
        from.describe(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use archon_docs::block_chunking::{COORD_MARKER, COORD_NONE, COORD_PDF_NATIVE};

    fn workspace_with_policy(text: Option<&str>) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        if let Some(text) = text {
            std::fs::create_dir_all(dir.path().join(".archon")).expect("mkdir .archon");
            std::fs::write(dir.path().join(".archon").join("policy.toml"), text)
                .expect("write policy");
        }
        dir
    }

    /// The banner names the interpreter the resolver runs (policy, environment, the user's venv,
    /// platform default) and where it came from, never a hard-coded `python3`.
    #[test]
    fn the_native_banner_names_the_interpreter_the_resolver_picks() {
        use archon_docs::pdf_native_source::PdfNativeSource;
        let mut pdf = archon_policy::PdfPolicy {
            pdf_native_python: Some("/opt/py/bin/python".into()),
            ..Default::default()
        };
        let line = native_extractor_banner(&pdf, 2);
        assert!(
            line.contains("via /opt/py/bin/python (pdf_native_python in your own policy)"),
            "banner: {line}"
        );
        assert!(line.ends_with("; 2 sidecar(s) at once"), "banner: {line}");

        pdf.pdf_native_python = None;
        let (python, from) = PdfNativeSource::interpreter_for(&pdf);
        let line = native_extractor_banner(&pdf, 1);
        assert!(
            line.contains(&format!("via {python} ({})", from.describe())),
            "banner: {line}"
        );
    }

    #[test]
    fn the_native_banner_says_what_reads_the_pdfs_when_no_engine_does() {
        let default = archon_policy::PdfPolicy::default;
        let plain = "pdftotext reads the PDFs, as plain text without boxes";
        let cases = [
            (
                archon_policy::PdfPolicy {
                    use_pdf_native_extractor: false,
                    ..default()
                },
                format!("use_pdf_native_extractor = false); {plain}"),
            ),
            (
                archon_policy::PdfPolicy {
                    prefer_marker_for_born_digital: true,
                    marker_url: Some("http://127.0.0.1:8001".into()),
                    ..default()
                },
                "prefer_marker_for_born_digital = true); Marker reads the PDFs".to_string(),
            ),
            (
                archon_policy::PdfPolicy {
                    chunker: "page_anchor".into(),
                    marker_url: Some("http://127.0.0.1:8001".into()),
                    ..default()
                },
                format!("chunker = \"page_anchor\"); {plain}"),
            ),
            (
                archon_policy::PdfPolicy {
                    scan_detector: "aspect".into(),
                    ..default()
                },
                format!("scan_detector = \"aspect\"); {plain}"),
            ),
        ];
        for (pdf, said) in cases {
            let line = native_extractor_banner(&pdf, 4);
            assert_eq!(line, format!("Native extractor: not used ({said}"));
        }
    }

    #[test]
    fn policy_load_malformed_file_is_an_error_not_the_default() {
        let ws = workspace_with_policy(Some(
            "[policy.docs.pdf\nprefer_marker_for_born_digital = tru",
        ));
        let err = load_policy_in(ws.path()).expect_err("a malformed policy must not load");
        let msg = format!("{err:#}");
        assert!(msg.contains("refusing to fall back"), "message: {msg}");
        assert!(
            msg.contains("policy.toml"),
            "message must name the file: {msg}"
        );
    }

    #[test]
    fn policy_load_absent_file_gives_the_default() {
        let ws = workspace_with_policy(None);
        let policy = load_policy_in(ws.path()).expect("no policy file is not an error");
        assert!(!policy.docs.pdf.prefer_marker_for_born_digital);
    }

    #[test]
    fn policy_load_prefer_marker_reaches_the_effective_policy() {
        let ws = workspace_with_policy(Some(
            "[policy.docs.pdf]\nprefer_marker_for_born_digital = true\nmarker_device = \"cuda\"\n",
        ));
        let policy = load_policy_in(ws.path()).expect("valid policy loads");
        assert!(policy.docs.pdf.prefer_marker_for_born_digital);
        assert_eq!(policy.docs.pdf.marker_device.as_deref(), Some("cuda"));
    }

    #[test]
    fn reprocess_coord_tally_matches_the_ingest_line() {
        let mut t = CoordTally::default();
        assert_eq!(t.summary(), None, "no PDF verdict -> no line");
        for c in [
            Some(COORD_MARKER),
            Some(COORD_MARKER),
            Some(COORD_PDF_NATIVE),
            Some(COORD_NONE),
            None,
        ] {
            t.add(c);
        }
        assert_eq!(
            t,
            CoordTally {
                marker: 2,
                native: 1,
                none: 1
            }
        );
        assert_eq!(
            t.summary().as_deref(),
            Some(
                "PDF coord: 2 doc(s) COORD_MARKER, 1 COORD_PDF_NATIVE (real bboxes), \
                 1 COORD_NONE (text fallback)"
            )
        );
    }
}
