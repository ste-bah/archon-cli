//! The PDF ingest policy (`EffectivePolicy.docs.pdf`): image extraction, the chunker, the
//! Marker sidecar, the scan detector, and the native-coordinate extractor with its text engine.
//!
//! Split out of `models.rs` to keep both files under the 500-line gate; `models.rs` re-exports
//! both types, so `crate::models::PdfPolicy` and `archon_policy::PdfPolicy` resolve as before.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfPolicy {
    pub extract_embedded_images: bool,
    pub min_image_dimension: u32,
    pub min_image_bytes: u64,
    pub vlm_per_page_image: bool,
    pub render_text_pdf_pages: bool,
    pub image_enrichment_workers: u32,
    /// Chunking strategy: "token_aware" (default — Marker-block / token-budget chunker
    /// carrying bboxes) or "page_anchor" (the legacy naive paragraph splitter, kept for
    /// comparison/fallback). Unknown values fall back to token_aware.
    #[serde(default = "default_chunker")]
    pub chunker: String,
    /// Optional path to the Marker sidecar (`scripts/archon_marker_sidecar.py`). When set
    /// (with token_aware), PDF ingest uses Marker for real bboxes; absent → flat-text blocks.
    /// Like every setting here that names a program, it is taken from the system's and the user's
    /// policy file, and from a project folder's only when the user has approved that folder as it
    /// is (`archon trust add`; `loader/programs.rs`).
    #[serde(default)]
    pub marker_sidecar: Option<String>,
    /// Device override for the Marker sidecar (cuda|mps|cpu); None → sidecar auto-detects.
    #[serde(default)]
    pub marker_device: Option<String>,
    /// Python interpreter for the Marker sidecar (e.g. a venv's python where marker-pdf is
    /// installed). None → "python3" on PATH. Lets the sidecar use an isolated env without
    /// touching the system interpreter. From a project folder's policy only once that folder is
    /// approved.
    #[serde(default)]
    pub marker_python: Option<String>,
    /// Optional hard cap (MiB) on GPU memory the placement planner may use for Marker; clamps
    /// detected free VRAM. None → use detected free VRAM as-is. (archon-accel DeviceOverrides.)
    #[serde(default)]
    pub marker_memory_budget_mb: Option<u64>,
    /// Persistent Marker HTTP server base URL (e.g. "http://127.0.0.1:8010"); when set, PDF
    /// ingest uses the warm server instead of the per-doc subprocess sidecar — models stay
    /// resident, no per-doc reload. Takes precedence over `marker_sidecar`. None (default) →
    /// today's subprocess behavior, unchanged.
    #[serde(default)]
    pub marker_url: Option<String>,
    /// Scanned-book detector for the image-enrichment skip decision: "union" (default — a page is a
    /// scan if the aspect pixel-heuristic OR the coverage % flags it; corpus-validated as strictly
    /// best), "aspect" (shipped pixel-dims heuristic alone), or "coverage" (page-coverage % via
    /// ppi + MediaBox alone). The aspect + coverage verdicts always run for the pre-ingest
    /// report + divergence log; this selects which one is ACTIVE (governs whether page-scan
    /// images are enriched). Unknown values fall back to the default (union).
    #[serde(default = "default_scan_detector")]
    pub scan_detector: String,
    /// Opt-in: VLM-describe Marker's detected FIGURE regions by cropping them from a page render.
    /// For scanned books, figures are baked into the page scans (no discrete embedded image to
    /// describe), so this is the only way to caption them. Default false (adds a render + VLM call
    /// per figure). Requires a Marker sidecar + an enabled VLM.
    #[serde(default)]
    pub figure_region_vlm: bool,
    /// Native-coordinate extraction for born-digital PDFs (an embedded text layer, not a scan):
    /// the native sidecar reads the PDF's own glyph positions (no OCR, no GPU) and yields real
    /// per-block bboxes in the same coordinate space as Marker, recorded as
    /// `coord_space = "pdf-native"`. Default true. Set false to keep born-digital documents on
    /// the flat, bbox-less path. Scanned documents keep the Marker path either way.
    #[serde(default = "default_true")]
    pub use_pdf_native_extractor: bool,
    /// Path to the native sidecar script; when set, it wins over everything below. None
    /// (default) → resolved at ingest: `ARCHON_PDF_NATIVE_SCRIPT`, then, for a development build
    /// only, the checkout the executable sits in (`Cargo.toml` and `scripts/` up to four
    /// directories above it), then the copy embedded in the binary. The current directory is
    /// never searched, and a project folder's policy names the script only once the user has
    /// approved that folder. The loader takes a full path only and does not check that the file is
    /// there.
    #[serde(default)]
    pub pdf_native_script: Option<String>,
    /// Python interpreter for the native sidecar (the counterpart of `marker_python`). None
    /// (default) → resolved at ingest: `ARCHON_PDF_NATIVE_PYTHON`, then the venv
    /// `scripts/install-system-deps.sh --with-pdf-native` creates in the user's home folder at
    /// `.archon/venv-native` (`bin/python`, `Scripts\python.exe` on Windows), then the platform
    /// default (`python` on Windows, `python3` elsewhere), which is enough for the default engine.
    /// Nothing in the project folder is run, and a project folder's policy names one only once the
    /// user has approved that folder.
    /// An interpreter that is not there, or one without the packages of the engine that the policy
    /// names, fails ingestion with an error naming the install step, never a fallback to another
    /// engine; `archon docs doctor` reports which one resolves. The loader takes a full path or the
    /// bare name of a command, without checking that it exists.
    #[serde(default)]
    pub pdf_native_python: Option<String>,
    /// When true, a configured Marker source keeps precedence over the native extractor even for
    /// born-digital documents. Default false: native wins for born-digital documents, since the
    /// PDF's own glyph coordinates are exact where Marker's are a pixel approximation.
    #[serde(default)]
    pub prefer_marker_for_born_digital: bool,
    /// Text engine the native sidecar runs (its `--engine`); see [`PdfNativeEngine`]. Default
    /// `tsv`; `hybrid` finds more and needs packages that archon does not ship, so it is turned on
    /// here. Any value other than the lowercase names fails the policy load.
    #[serde(default)]
    pub pdf_native_engine: PdfNativeEngine,
    /// The policy file that names `pdf_native_engine`, the last one if several do; `None` when no
    /// file names it and the engine is the default. The loader fills it in; it is no setting.
    #[serde(skip)]
    pub pdf_native_engine_from: Option<PathBuf>,
}

/// Text engines of the native sidecar. The lowercase serde names are the policy values; any other
/// value fails the policy load with the allowed values named, so a typo never runs another engine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PdfNativeEngine {
    /// poppler's `pdftotext -tsv` alone, the default: any Python 3 runs the sidecar, with its
    /// standard library.
    #[default]
    Tsv,
    /// poppler's text with PyMuPDF Layout's table and cell boxes, and the font sizes and image
    /// positions that PyMuPDF reads. Needs the native venv (PyMuPDF, pymupdf-layout, pymupdf4llm,
    /// onnxruntime); the first two are under the AGPL-3.0 or a commercial license.
    Hybrid,
    /// MuPDF's text layer with PyMuPDF Layout's tables. Needs the native venv.
    Pymupdf,
}

impl PdfNativeEngine {
    /// The policy value, which is also the sidecar's `--engine` argument.
    pub const fn as_str(self) -> &'static str {
        match self {
            PdfNativeEngine::Hybrid => "hybrid",
            PdfNativeEngine::Tsv => "tsv",
            PdfNativeEngine::Pymupdf => "pymupdf",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_chunker() -> String {
    "token_aware".to_string()
}

fn default_scan_detector() -> String {
    "union".to_string()
}

impl PdfPolicy {
    /// True unless explicitly set to "page_anchor" — so the default and any unknown value
    /// use the token-aware (bbox-carrying) chunker (best-system default).
    pub fn use_token_aware_chunker(&self) -> bool {
        self.chunker != "page_anchor"
    }
}

impl Default for PdfPolicy {
    fn default() -> Self {
        Self {
            extract_embedded_images: true,
            min_image_dimension: 200,
            min_image_bytes: 4096,
            vlm_per_page_image: true,
            render_text_pdf_pages: false,
            image_enrichment_workers: 1,
            chunker: default_chunker(),
            marker_sidecar: None,
            marker_device: None,
            marker_python: None,
            marker_memory_budget_mb: None,
            marker_url: None,
            scan_detector: default_scan_detector(),
            figure_region_vlm: false,
            use_pdf_native_extractor: true,
            pdf_native_script: None,
            pdf_native_python: None,
            prefer_marker_for_born_digital: false,
            pdf_native_engine: PdfNativeEngine::default(),
            pdf_native_engine_from: None,
        }
    }
}

#[cfg(test)]
#[path = "models_pdf_tests.rs"]
mod tests;
