use serde::Deserialize;

use crate::models::*;

#[derive(Debug, Default, Deserialize)]
pub(super) struct RawDocsPolicy {
    vlm: Option<RawVlmPolicy>,
    pdf: Option<RawPdfPolicy>,
    retrieval: Option<RawRetrievalPolicy>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct RawVlmPolicy {
    enabled: Option<bool>,
    mode: Option<String>,
    provider: Option<String>,
    allow_cloud: Option<bool>,
    require_user_confirmation_for_cloud: Option<bool>,
    ollama: Option<RawOllamaVlmPolicy>,
    gemini: Option<RawGeminiVlmPolicy>,
    anthropic: Option<RawAnthropicVlmPolicy>,
    openai_compat: Option<RawOpenAiCompatVlmPolicy>,
}

#[derive(Debug, Default, Deserialize)]
struct RawOllamaVlmPolicy {
    endpoint: Option<String>,
    model: Option<String>,
    timeout_secs: Option<u64>,
    num_ctx: Option<u32>,
    keep_alive: Option<String>,
    num_gpu: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
struct RawGeminiVlmPolicy {
    api_key_env: Option<String>,
    model: Option<String>,
    endpoint_base: Option<String>,
    rpm_limit: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
struct RawAnthropicVlmPolicy {
    model: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawOpenAiCompatVlmPolicy {
    endpoint: Option<String>,
    model: Option<String>,
    api_key_env: Option<String>,
    timeout_secs: Option<u64>,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
}

#[derive(Debug, Default, Deserialize)]
struct RawPdfPolicy {
    extract_embedded_images: Option<bool>,
    min_image_dimension: Option<u32>,
    min_image_bytes: Option<u64>,
    vlm_per_page_image: Option<bool>,
    render_text_pdf_pages: Option<bool>,
    image_enrichment_workers: Option<u32>,
    chunker: Option<String>,
    marker_sidecar: Option<String>,
    marker_device: Option<String>,
    marker_python: Option<String>,
    marker_memory_budget_mb: Option<u64>,
    marker_url: Option<String>,
    scan_detector: Option<String>,
    figure_region_vlm: Option<bool>,
    // The native-extractor keys. Every key of `[policy.docs.pdf]` must be listed here: a key
    // missing from this struct has no effect, and its user is warned that it is not read.
    use_pdf_native_extractor: Option<bool>,
    pdf_native_script: Option<String>,
    pdf_native_python: Option<String>,
    prefer_marker_for_born_digital: Option<bool>,
    // Typed, so a misspelt or differently cased engine fails the load with the allowed values
    // named instead of silently keeping the default engine.
    pdf_native_engine: Option<PdfNativeEngine>,
}

#[derive(Debug, Default, Deserialize)]
struct RawRetrievalPolicy {
    exact_weight: Option<f64>,
    semantic_weight: Option<f64>,
}

impl RawDocsPolicy {
    pub(super) fn names_pdf_engine(&self) -> bool {
        let pdf = self.pdf.as_ref();
        pdf.is_some_and(|pdf| pdf.pdf_native_engine.is_some())
    }

    /// The settings that name a program, for `programs.rs`: the interpreter and the script of the
    /// native extractor, then those of Marker.
    pub(super) fn programs_mut(&mut self) -> Option<[&mut Option<String>; 4]> {
        let pdf = self.pdf.as_mut()?;
        Some([
            &mut pdf.pdf_native_python,
            &mut pdf.pdf_native_script,
            &mut pdf.marker_python,
            &mut pdf.marker_sidecar,
        ])
    }

    /// What a project folder that is not approved may not set: the VLM provider, Marker, and the
    /// interpreter and script of the native extractor.
    pub(super) fn restrict_workspace(&mut self) {
        self.vlm = None;
        if let Some(pdf) = &mut self.pdf {
            pdf.marker_python = None;
            pdf.marker_sidecar = None;
            pdf.marker_url = None;
            pdf.pdf_native_python = None;
            pdf.pdf_native_script = None;
        }
    }
}

pub(super) fn apply_docs(policy: &mut DocsPolicy, raw: RawDocsPolicy) {
    if let Some(vlm) = raw.vlm {
        apply_legacy_vlm(&mut policy.vlm, vlm);
    }
    if let Some(pdf) = raw.pdf {
        apply_pdf(&mut policy.pdf, pdf);
    }
    if let Some(retrieval) = raw.retrieval {
        apply_retrieval(&mut policy.retrieval, retrieval);
    }
}

pub(super) fn apply_legacy_vlm(policy: &mut VlmPolicy, raw: RawVlmPolicy) {
    if let Some(value) = raw.enabled {
        policy.enabled = value;
    }
    if let Some(value) = raw.mode {
        policy.mode = value;
    }
    if let Some(value) = raw.provider {
        policy.provider = value;
    }
    if let Some(value) = raw.allow_cloud {
        policy.allow_cloud = value;
    }
    if let Some(value) = raw.require_user_confirmation_for_cloud {
        policy.require_user_confirmation_for_cloud = value;
    }
    if let Some(value) = raw.ollama {
        apply_ollama_vlm(&mut policy.ollama, value);
    }
    if let Some(value) = raw.gemini {
        apply_gemini_vlm(&mut policy.gemini, value);
    }
    if let Some(value) = raw.anthropic {
        apply_anthropic_vlm(&mut policy.anthropic, value);
    }
    if let Some(value) = raw.openai_compat {
        apply_openai_compat_vlm(&mut policy.openai_compat, value);
    }
}

fn apply_ollama_vlm(policy: &mut OllamaVlmPolicy, raw: RawOllamaVlmPolicy) {
    if let Some(value) = raw.endpoint {
        policy.endpoint = value;
    }
    if let Some(value) = raw.model {
        policy.model = value;
    }
    if let Some(value) = raw.timeout_secs {
        policy.timeout_secs = value;
    }
    if raw.num_ctx.is_some() {
        policy.num_ctx = raw.num_ctx;
    }
    if raw.keep_alive.is_some() {
        policy.keep_alive = raw.keep_alive;
    }
    if raw.num_gpu.is_some() {
        policy.num_gpu = raw.num_gpu;
    }
}

fn apply_gemini_vlm(policy: &mut GeminiVlmPolicy, raw: RawGeminiVlmPolicy) {
    if let Some(value) = raw.api_key_env {
        policy.api_key_env = value;
    }
    if let Some(value) = raw.model {
        policy.model = value;
    }
    if let Some(value) = raw.endpoint_base {
        policy.endpoint_base = value;
    }
    if let Some(value) = raw.rpm_limit {
        policy.rpm_limit = value;
    }
}

fn apply_anthropic_vlm(policy: &mut AnthropicVlmPolicy, raw: RawAnthropicVlmPolicy) {
    if let Some(value) = raw.model {
        policy.model = value;
    }
}

fn apply_openai_compat_vlm(policy: &mut OpenAiCompatVlmPolicy, raw: RawOpenAiCompatVlmPolicy) {
    if let Some(value) = raw.endpoint {
        policy.endpoint = value;
    }
    if let Some(value) = raw.model {
        policy.model = value;
    }
    if let Some(value) = raw.api_key_env {
        policy.api_key_env = value;
    }
    if let Some(value) = raw.timeout_secs {
        policy.timeout_secs = value;
    }
    if let Some(value) = raw.max_tokens {
        policy.max_tokens = value;
    }
    if let Some(value) = raw.temperature {
        policy.temperature = value;
    }
}

fn apply_pdf(policy: &mut PdfPolicy, raw: RawPdfPolicy) {
    if let Some(value) = raw.extract_embedded_images {
        policy.extract_embedded_images = value;
    }
    if let Some(value) = raw.min_image_dimension {
        policy.min_image_dimension = value;
    }
    if let Some(value) = raw.min_image_bytes {
        policy.min_image_bytes = value;
    }
    if let Some(value) = raw.vlm_per_page_image {
        policy.vlm_per_page_image = value;
    }
    if let Some(value) = raw.render_text_pdf_pages {
        policy.render_text_pdf_pages = value;
    }
    if let Some(value) = raw.image_enrichment_workers {
        policy.image_enrichment_workers = value.clamp(1, 16);
    }
    if let Some(value) = raw.chunker {
        // Only accept known strategies; anything else keeps the default (token_aware).
        if value == "page_anchor" || value == "token_aware" {
            policy.chunker = value;
        }
    }
    if raw.marker_sidecar.is_some() {
        policy.marker_sidecar = raw.marker_sidecar;
    }
    if raw.marker_device.is_some() {
        policy.marker_device = raw.marker_device;
    }
    if raw.marker_python.is_some() {
        policy.marker_python = raw.marker_python;
    }
    if raw.marker_memory_budget_mb.is_some() {
        policy.marker_memory_budget_mb = raw.marker_memory_budget_mb;
    }
    if raw.marker_url.is_some() {
        policy.marker_url = raw.marker_url;
    }
    if let Some(value) = raw.scan_detector {
        // Only accept known detectors; anything else keeps the default (union).
        if value == "aspect" || value == "coverage" || value == "union" {
            policy.scan_detector = value;
        }
    }
    if let Some(value) = raw.figure_region_vlm {
        policy.figure_region_vlm = value;
    }
    if let Some(value) = raw.use_pdf_native_extractor {
        policy.use_pdf_native_extractor = value;
    }
    if raw.pdf_native_script.is_some() {
        policy.pdf_native_script = raw.pdf_native_script;
    }
    if raw.pdf_native_python.is_some() {
        policy.pdf_native_python = raw.pdf_native_python;
    }
    if let Some(value) = raw.prefer_marker_for_born_digital {
        policy.prefer_marker_for_born_digital = value;
    }
    if let Some(value) = raw.pdf_native_engine {
        policy.pdf_native_engine = value;
    }
}

fn apply_retrieval(policy: &mut RetrievalPolicy, raw: RawRetrievalPolicy) {
    if let Some(value) = raw.exact_weight {
        policy.exact_weight = value;
    }
    if let Some(value) = raw.semantic_weight {
        policy.semantic_weight = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_native_engine_is_applied_and_validated() {
        let raw: RawPdfPolicy =
            toml::from_str("pdf_native_engine = \"pymupdf\"").expect("pymupdf parses");
        let mut pdf = PdfPolicy::default();
        assert_eq!(pdf.pdf_native_engine, PdfNativeEngine::Tsv, "default: tsv");
        apply_pdf(&mut pdf, raw);
        assert_eq!(pdf.pdf_native_engine, PdfNativeEngine::Pymupdf);
        assert_eq!(pdf.pdf_native_engine.as_str(), "pymupdf");
        let raw: RawPdfPolicy =
            toml::from_str("pdf_native_engine = \"hybrid\"").expect("hybrid parses");
        apply_pdf(&mut pdf, raw);
        assert_eq!(pdf.pdf_native_engine, PdfNativeEngine::Hybrid);
        apply_pdf(&mut pdf, RawPdfPolicy::default());
        assert_eq!(
            pdf.pdf_native_engine,
            PdfNativeEngine::Hybrid,
            "a raw policy without the key leaves the engine as it was"
        );
        let raw: RawPdfPolicy = toml::from_str("pdf_native_engine = \"tsv\"").expect("tsv parses");
        apply_pdf(&mut pdf, raw);
        assert_eq!(pdf.pdf_native_engine.as_str(), "tsv");
        for bad in ["PyMuPDF", "Hybrid", "fitz", "", "marker"] {
            let r: std::result::Result<RawPdfPolicy, _> =
                toml::from_str(&format!("pdf_native_engine = \"{bad}\""));
            assert!(r.is_err(), "pdf_native_engine = {bad:?} must fail the load");
        }
    }

    #[test]
    fn scan_detector_coverage_is_applied() {
        let mut pdf = PdfPolicy::default();
        assert_eq!(pdf.scan_detector, "union", "default guard");
        apply_pdf(
            &mut pdf,
            RawPdfPolicy {
                scan_detector: Some("coverage".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(pdf.scan_detector, "coverage");
    }

    #[test]
    fn prefer_marker_and_native_keys_flow_through_raw_pdf() {
        let mut pdf = PdfPolicy::default();
        assert!(!pdf.prefer_marker_for_born_digital, "default guard");
        assert!(pdf.use_pdf_native_extractor, "default guard");
        apply_pdf(
            &mut pdf,
            RawPdfPolicy {
                prefer_marker_for_born_digital: Some(true),
                use_pdf_native_extractor: Some(false),
                pdf_native_python: Some("/opt/py/bin/python3".to_string()),
                pdf_native_script: Some("scripts/native_sidecar.py".to_string()),
                ..Default::default()
            },
        );
        assert!(pdf.prefer_marker_for_born_digital);
        assert!(!pdf.use_pdf_native_extractor);
        assert_eq!(
            pdf.pdf_native_python.as_deref(),
            Some("/opt/py/bin/python3")
        );
        assert_eq!(
            pdf.pdf_native_script.as_deref(),
            Some("scripts/native_sidecar.py")
        );
    }

    #[test]
    fn native_keys_from_toml_flow_through_raw_docs() {
        let raw: RawDocsPolicy = toml::from_str(
            "[pdf]\nuse_pdf_native_extractor = false\npdf_native_engine = \"tsv\"\n\
             prefer_marker_for_born_digital = true\n",
        )
        .expect("parse");
        let mut docs = DocsPolicy::default();
        apply_docs(&mut docs, raw);
        assert!(!docs.pdf.use_pdf_native_extractor);
        assert_eq!(docs.pdf.pdf_native_engine, PdfNativeEngine::Tsv);
        assert!(docs.pdf.prefer_marker_for_born_digital);
    }

    #[test]
    fn scan_detector_unknown_value_keeps_default() {
        let mut pdf = PdfPolicy::default();
        apply_pdf(
            &mut pdf,
            RawPdfPolicy {
                scan_detector: Some("nonsense".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(
            pdf.scan_detector, "union",
            "unknown detectors are rejected → default kept"
        );
    }

    #[test]
    fn marker_url_from_toml_flows_through_raw_docs() {
        let raw: RawDocsPolicy =
            toml::from_str("[pdf]\nmarker_url = \"http://127.0.0.1:8010\"\n").expect("parse");
        let mut docs = DocsPolicy::default();
        assert_eq!(docs.pdf.marker_url, None, "default guard");
        apply_docs(&mut docs, raw);
        assert_eq!(
            docs.pdf.marker_url,
            Some("http://127.0.0.1:8010".to_string())
        );
    }

    #[test]
    fn scan_detector_from_toml_flows_through_raw_docs() {
        // The toml → Raw → apply path must carry scan_detector (the field was previously dropped
        // because the loader layers through Raw structs, not PdfPolicy directly).
        let raw: RawDocsPolicy =
            toml::from_str("[pdf]\nscan_detector = \"coverage\"\n").expect("parse");
        let mut docs = DocsPolicy::default();
        apply_docs(&mut docs, raw);
        assert_eq!(docs.pdf.scan_detector, "coverage");
    }
}
