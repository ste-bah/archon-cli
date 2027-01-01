//! What a reprocess asks before it clears a document: can the native route, as it is set up, read a
//! PDF at all? The interpreter is asked for the engine's packages, and the script is run once on a
//! one-page test PDF, whose output must be what this binary reads. A wrong interpreter or script
//! would fail every document of the run, and by then each has lost its earlier chunks and vectors.
//!
//! A script can read the test PDF and still fail on every document. So once a document has ended
//! Failed because the sidecar did not read it, the sidecar is run on each later one before that one
//! is cleared, until it reads one. A document that it does not read either keeps what it has. The
//! run goes on: the next document may be a good one, and one that needs no sidecar is worked on in
//! any case. So a run loses one document to a sidecar that reads none, and of damaged PDFs among
//! good ones the first of each row.
//!
//! The same fault is here: the sidecar ran and gave no text blocks, whether it exited with an error,
//! was killed, took too long or printed nothing to use. What it said is not compared, because it can
//! name the document, and one cause can end in an error on one document and in a timeout on another.
//! Where Marker is set up it reads what the sidecar does not, and nothing is asked.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use archon_policy::{PdfNativeEngine, PdfPolicy};
use tokio::sync::OnceCell;

use super::env::{
    EQUATIONS_DIR_ENV, LEFT_FAILED, NOTHING_CLEARED, left_before_clearing, missing_before_clearing,
};
use super::{PdfNativeSource, SCRIPT_ENV, SidecarFailure, take_read_ahead, takes_native_route};
use crate::block_chunking::COORD_PDF_NATIVE;
use crate::errors::DocsError;
use crate::ingest::PipelineOutcome;
use crate::models::SourceDocument;

/// The start of the error for a script that did not read the test PDF; see
/// `DocsError::stops_the_run`.
pub(crate) const SCRIPT_FAULT: &str =
    "pdf-native sidecar: the script failed on a one-page test PDF";

/// The start of the error for a test PDF that could not be written; see `DocsError::stops_the_run`.
pub(crate) const TEST_PDF_FAULT: &str =
    "pdf-native sidecar: the one-page test PDF could not be written to the temporary folder";

/// The check of one reprocess run, under one policy. The interpreter and the script are tried once,
/// at the run's first PDF that the policy lets take the native route; the answer holds for the rest.
#[derive(Debug, Default)]
pub struct NativeRouteCheck {
    /// The fault, when there is one.
    tried: OnceCell<Option<String>>,
    /// The sidecar did not read the last document it was run on, and that document is Failed.
    last_not_read: AtomicBool,
}

impl NativeRouteCheck {
    /// The fault of the run that shows before `doc` is cleared: no script, an equations folder that
    /// is not there, an interpreter or a script that does not work. A document of another route
    /// never meets it, so it is not refused; its route is looked up only when there is a fault.
    pub(crate) async fn before_clearing(
        &self,
        doc: &SourceDocument,
        pdf: &PdfPolicy,
    ) -> Result<(), DocsError> {
        if doc.media_type != "application/pdf" || !policy_has_native_route(pdf) {
            return Ok(());
        }
        let fault = match PdfNativeSource::from_policy(pdf) {
            Ok(None) => return Ok(()),
            Err(fault) => fault,
            Ok(Some(source)) => match self.tried.get_or_init(|| source.fault()).await {
                None => return self.after_one_not_read(&source, doc, pdf).await,
                Some(message) => DocsError::Validation {
                    message: message.clone(),
                },
            },
        };
        let path = PathBuf::from(&doc.source_path);
        if no_pdftotext(&path).await || takes_native_route(path, pdf.clone()).await {
            return Err(fault);
        }
        Ok(())
    }

    /// Once the sidecar did not read a document: the refusal of `doc` if it does not read this one
    /// either. One that it reads is read again by the pipeline.
    async fn after_one_not_read(
        &self,
        source: &PdfNativeSource,
        doc: &SourceDocument,
        pdf: &PdfPolicy,
    ) -> Result<(), DocsError> {
        let path = Path::new(&doc.source_path);
        if !self.last_not_read.load(Ordering::Relaxed)
            || pdf.marker_url.is_some()
            || pdf.marker_sidecar.is_some()
            || !takes_native_route(path.to_path_buf(), pdf.clone()).await
        {
            return Ok(());
        }
        let run = match take_read_ahead(source, path).await {
            Some(run) => run,
            None => source.blocks_for(path).await,
        };
        let why = match run {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => NO_TEXT_BLOCK.to_string(),
            // A fault of the run after all, worded for a document that was cleared.
            Err(DocsError::Validation { message }) => {
                let message = message.replace(LEFT_FAILED, &left_before_clearing());
                return Err(DocsError::Validation { message });
            }
            Err(e) => e.to_string(),
        };
        Err(DocsError::Validation {
            message: format!(
                "pdf-native sidecar: it does not read this PDF either ({why}), so nothing of it was cleared. If it reads none of your \
                 PDFs, the fault is in the extractor and not in them: see `archon docs doctor`"
            ),
        })
    }

    /// Takes note of what the pipeline made of a document of the run: `failed` when it is Failed.
    pub(crate) fn document_done(&self, outcome: &PipelineOutcome, failed: bool) {
        if outcome.pdf_coord == Some(COORD_PDF_NATIVE) {
            self.last_not_read.store(false, Ordering::Relaxed);
        } else if failed && outcome.pdf_bbox_fallback {
            self.last_not_read.store(true, Ordering::Relaxed);
        }
    }
}

const NO_TEXT_BLOCK: &str = "it printed no text block";

/// The setting of the policy that keeps every PDF from the native route; `None` when PDFs can take
/// it.
pub fn native_route_off(pdf: &PdfPolicy) -> Option<&'static str> {
    use crate::pdf_scan::ScanDetector;
    if !pdf.use_pdf_native_extractor {
        Some("use_pdf_native_extractor = false")
    } else if pdf.prefer_marker_for_born_digital {
        Some("prefer_marker_for_born_digital = true")
    } else if !pdf.use_token_aware_chunker() {
        Some("chunker = \"page_anchor\"")
    } else if ScanDetector::parse(&pdf.scan_detector) == ScanDetector::Aspect {
        Some("scan_detector = \"aspect\"")
    } else {
        None
    }
}

/// The part of the route test that is the policy's alone: whether any PDF can take the native route.
pub(super) fn policy_has_native_route(pdf: &PdfPolicy) -> bool {
    native_route_off(pdf).is_none()
}

/// True when the route cannot be told because pdftotext does not start: such a document has no
/// other route either.
async fn no_pdftotext(path: &Path) -> bool {
    matches!(
        crate::pdf::extract_text_layer(path).await,
        Err(DocsError::OcrApi {
            status_code: None,
            ..
        })
    )
}

impl PdfNativeSource {
    /// Why this interpreter and script cannot read a PDF, or why that cannot be told; `None` when
    /// they can.
    async fn fault(&self) -> Option<String> {
        if let Some(what) = self.interpreter_fault().await {
            return Some(self.missing(&what));
        }
        let written = tempfile::Builder::new()
            .prefix("archon-native-test-")
            .suffix(".pdf")
            .tempfile()
            .and_then(|mut file| file.write_all(&test_pdf()).map(|()| file));
        let pdf = match written {
            // Closed, so that the sidecar opens a file nobody holds (Windows).
            Ok(file) => file.into_temp_path(),
            Err(e) => {
                return Some(format!(
                    "{TEST_PDF_FAULT} {}: {}. Make it a folder that archon can write to, or name \
                     another one with TMPDIR (on Windows TMP). {NOTHING_CLEARED}",
                    std::env::temp_dir().display(),
                    e
                ));
            }
        };
        let mut outcome = self.run_on_test_pdf(&pdf).await;
        // A crash of the native libraries is rare and does not recur: once more, as for a document.
        if matches!(outcome, Err(SidecarFailure::Signal(_))) {
            outcome = self.run_on_test_pdf(&pdf).await;
        }
        let why = match outcome {
            Ok(Some(_)) => return None,
            Ok(None) => NO_TEXT_BLOCK.to_string(),
            Err(SidecarFailure::Missing(stderr)) => return Some(self.missing(&stderr)),
            Err(
                SidecarFailure::Signal(why)
                | SidecarFailure::Refused(why)
                | SidecarFailure::Other(why),
            ) => why,
        };
        // a script that fails without a word leaves the message at its colon
        let why = why.trim_end_matches([' ', ':', '.']);
        Some(format!(
            "{SCRIPT_FAULT}: {}, run by {}: {why}. When {SCRIPT_ENV} or pdf_native_script names the \
             script, name the sidecar of this archon's own commit, or unset it to run the built-in \
             one. {NOTHING_CLEARED}",
            self.script.display(),
            self.python
        ))
    }

    /// Why the interpreter cannot run the engine: it does not start, is no Python, or lacks a
    /// package the engine needs.
    async fn interpreter_fault(&self) -> Option<String> {
        let probe = match Self::probe_interpreter(&self.python).await {
            Ok(probe) => probe,
            Err(why) => return Some(format!("the interpreter {why}")),
        };
        if self.engine == PdfNativeEngine::Tsv {
            return None;
        }
        let lacks: Vec<_> = probe
            .modules
            .into_iter()
            .filter_map(|(module, found)| (!found).then_some(module))
            .collect();
        (!lacks.is_empty())
            .then(|| format!("{} (not importable by {})", lacks.join(", "), self.python))
    }

    fn missing(&self, what: &str) -> String {
        missing_before_clearing(self.engine, &self.python, what)
    }

    /// One sidecar run on the test PDF, as for a document but without the equations folder, where
    /// the sidecar would leave a listing for a PDF that is nobody's.
    async fn run_on_test_pdf(
        &self,
        pdf: &Path,
    ) -> Result<Option<super::NativeRun>, SidecarFailure> {
        self.run_placed(pdf, |cmd| {
            cmd.env_remove(EQUATIONS_DIR_ENV);
        })
        .await
    }
}

/// One page with one paragraph of three lines, in a standard font: text every engine reads.
pub(super) fn test_pdf() -> Vec<u8> {
    let mut content = String::new();
    for (k, line) in [
        "This page checks that the native extractor reads a born-digital PDF.",
        "Its paragraph has three lines of plain text in one of the standard fonts,",
        "long enough for every engine to take it for the body of the page.",
    ]
    .iter()
    .enumerate()
    {
        let y = 640 - 15 * k;
        content.push_str(&format!("BT /F1 11 Tf 72 {y} Td ({line}) Tj ET\n"));
    }
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (k, object) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", k + 1));
    }
    let xref_at = out.len();
    out.push_str(&xref);
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

#[cfg(test)]
#[path = "pdf_native_check_tests.rs"]
mod tests;
