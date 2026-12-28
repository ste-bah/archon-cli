//! Local OCR provider — direct text passthrough for native-text PDFs,
//! plain-text files, and image OCR through a local `tesseract` binary.

use async_trait::async_trait;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::provider::{OcrExtractResult, OcrProvider, OcrRequest, ocr_timeout, pdf_render_timeout};
use super::rapid;
use crate::errors::DocsError;
use crate::models::PageOffset;
use crate::tool_path::{PDFTOTEXT_ENV, TESSERACT, output_of};

/// A local-first OCR provider that extracts native text from PDFs via
/// `pdftotext`, falls back to rendering scanned pages via `pdftoppm`, OCRs
/// images with `tesseract`, and treats plain-text files as single-page docs.
pub struct LocalOcrProvider;

#[async_trait]
impl OcrProvider for LocalOcrProvider {
    fn name(&self) -> &'static str {
        "local"
    }

    async fn extract(&self, request: OcrRequest) -> Result<OcrExtractResult, DocsError> {
        let path = Path::new(&request.file_path);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        match ext.as_str() {
            "txt" | "md" | "markdown" | "html" | "htm" | "json" | "jsonl" | "ndjson" | "xml"
            | "yaml" | "yml" | "toml" => extract_text_file(path),
            "pdf" => extract_pdf_native(path).await,
            "png" | "jpg" | "jpeg" | "tif" | "tiff" => {
                extract_image_local(path, request.language_hint.as_deref()).await
            }
            _ => Err(DocsError::UnsupportedMediaType { media_type: ext }),
        }
    }
}

async fn run_image_engine(
    engine: &str,
    path: &Path,
    language_hint: Option<&str>,
) -> Result<OcrExtractResult, DocsError> {
    match engine {
        "rapidocr" => rapid::extract_image_with_rapidocr(path).await,
        _ => extract_image_with_tesseract(path, language_hint).await,
    }
}

/// S8 arbiter: the second engine fires not only when the first FAILS but also
/// when it succeeds with low-quality text; the higher-scoring result wins and
/// every success carries engine + score provenance.
async fn extract_image_local(
    path: &Path,
    language_hint: Option<&str>,
) -> Result<OcrExtractResult, DocsError> {
    use super::provider::OcrQualityMeta;
    use super::quality;

    let (primary, secondary) = if rapid::prefer_rapidocr() {
        ("rapidocr", "tesseract")
    } else {
        ("tesseract", "rapidocr")
    };
    // tesseract is always a valid fallback for rapidocr; the reverse is policy-gated.
    let secondary_allowed = secondary != "rapidocr" || rapid::allow_rapidocr_fallback();

    match run_image_engine(primary, path, language_hint).await {
        Ok(mut result) => {
            let q = quality::score_text(&result.full_text);
            let floor = quality::quality_floor();
            if q.score >= floor || !secondary_allowed || !quality::arbiter_enabled() {
                result.quality = Some(OcrQualityMeta {
                    engine: primary.to_string(),
                    score: q.score,
                    escalated: false,
                    note: (!q.reasons.is_empty()).then(|| q.reasons.join(", ")),
                });
                return Ok(result);
            }
            match run_image_engine(secondary, path, language_hint).await {
                Ok(mut alt) => {
                    let q2 = quality::score_text(&alt.full_text);
                    let note = Some(format!(
                        "arbiter {primary}={:.2} {secondary}={:.2}",
                        q.score, q2.score
                    ));
                    if q2.score > q.score {
                        alt.quality = Some(OcrQualityMeta {
                            engine: secondary.to_string(),
                            score: q2.score,
                            escalated: true,
                            note,
                        });
                        Ok(alt)
                    } else {
                        result.quality = Some(OcrQualityMeta {
                            engine: primary.to_string(),
                            score: q.score,
                            escalated: true,
                            note,
                        });
                        Ok(result)
                    }
                }
                Err(second_error) => {
                    result.quality = Some(OcrQualityMeta {
                        engine: primary.to_string(),
                        score: q.score,
                        escalated: true,
                        note: Some(format!(
                            "low quality ({:.2} < {floor:.2}) but {secondary} failed: {second_error}",
                            q.score
                        )),
                    });
                    Ok(result)
                }
            }
        }
        Err(primary_error) if secondary_allowed => {
            let primary_error = primary_error.to_string();
            match run_image_engine(secondary, path, language_hint).await {
                Ok(mut alt) => {
                    let q2 = quality::score_text(&alt.full_text);
                    alt.quality = Some(OcrQualityMeta {
                        engine: secondary.to_string(),
                        score: q2.score,
                        escalated: true,
                        note: Some(format!("{primary} failed: {primary_error}")),
                    });
                    Ok(alt)
                }
                Err(second_error) => Err(DocsError::OcrApi {
                    message: format!(
                        "{primary_error}; {secondary} fallback also failed: {second_error}"
                    ),
                    status_code: None,
                }),
            }
        }
        Err(error) => Err(error),
    }
}

async fn extract_image_with_tesseract(
    path: &Path,
    language_hint: Option<&str>,
) -> Result<OcrExtractResult, DocsError> {
    let started = Instant::now();
    let mut args: Vec<&std::ffi::OsStr> = vec![path.as_os_str(), "stdout".as_ref()];
    if let Some(language) = language_hint.filter(|s| !s.trim().is_empty()) {
        args.push("-l".as_ref());
        args.push(language.as_ref());
    }
    let run = output_of(TESSERACT.0, TESSERACT.1, args);

    let output = tokio::time::timeout(ocr_timeout(), run)
        .await
        .map_err(|_elapsed| DocsError::OcrApi {
            message: format!(
                "tesseract image OCR timed out after {}s",
                ocr_timeout().as_secs()
            ),
            status_code: None,
        })?
        .map_err(|e| DocsError::OcrApi {
            message: format!(
                "tesseract not found or failed to start for image OCR. Install tesseract-ocr. ({e})"
            ),
            status_code: None,
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(DocsError::OcrApi {
            message: format!("tesseract image OCR failed: {}", stderr.trim()),
            status_code: Some(output.status.code().unwrap_or(1) as u16),
        });
    }

    let text = String::from_utf8_lossy(&output.stdout).to_string();
    if text.trim().is_empty() {
        return Err(DocsError::OcrApi {
            message: "tesseract image OCR produced no text".into(),
            status_code: None,
        });
    }

    Ok(OcrExtractResult {
        page_count: 1,
        page_offsets: vec![PageOffset {
            page: 1,
            char_start: 0,
            char_end: text.len(),
        }],
        full_text: text,
        processing_duration_ms: started.elapsed().as_millis() as u64,
        quality: None,
    })
}

fn extract_text_file(path: &Path) -> Result<OcrExtractResult, DocsError> {
    let content = fs::read_to_string(path)?;
    let offsets = compute_pdf_page_offsets(&content);
    let page_count = offsets.len() as u32;
    Ok(OcrExtractResult {
        page_count,
        page_offsets: offsets,
        full_text: content,
        processing_duration_ms: 0,
        quality: None,
    })
}

/// Attempt native extraction first, then render image/scanned pages and OCR
/// each rendered page when native text is empty or unavailable.
async fn extract_pdf_native(path: &Path) -> Result<OcrExtractResult, DocsError> {
    let path_str = path.to_string_lossy().to_string();

    // Try pdftotext (from poppler-utils) first — bounded like the other OCR-path subprocesses.
    let args = ["-layout".as_ref(), path_str.as_ref(), "-".as_ref()];
    let run = output_of("pdftotext", PDFTOTEXT_ENV, args);
    let output = match tokio::time::timeout(ocr_timeout(), run).await {
        Ok(output) => output,
        Err(_elapsed) => {
            return Err(DocsError::OcrApi {
                message: format!("pdftotext timed out after {}s", ocr_timeout().as_secs()),
                status_code: None,
            });
        }
    };

    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            if text.trim().is_empty() {
                return extract_scanned_pdf(path, None).await;
            }
            let _text_len = text.len();
            // Parse pdftotext -layout output to find page boundaries (form feed chars)
            let offsets = compute_pdf_page_offsets(&text);
            let page_count = offsets.len() as u32;
            Ok(OcrExtractResult {
                full_text: text,
                page_count,
                page_offsets: offsets,
                processing_duration_ms: 0,
                quality: None,
            })
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let native_error = format!("pdftotext failed: {}", stderr.trim());
            extract_scanned_pdf(path, Some(native_error)).await
        }
        Err(e) => Err(DocsError::OcrApi {
            message: format!(
                "pdftotext not found. Install poppler-utils or configure an OCR provider. ({e})"
            ),
            status_code: None,
        }),
    }
}

async fn extract_scanned_pdf(
    path: &Path,
    native_error: Option<String>,
) -> Result<OcrExtractResult, DocsError> {
    let started = Instant::now();
    let render_dir = std::env::temp_dir().join(format!("archon-pdf-ocr-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&render_dir)?;
    let render_result = render_pdf_pages(path, &render_dir).await;
    let page_images = match render_result {
        Ok(page_images) => page_images,
        Err(e) => {
            let _ = fs::remove_dir_all(&render_dir);
            return Err(e);
        }
    };

    if page_images.is_empty() {
        let _ = fs::remove_dir_all(&render_dir);
        return Err(DocsError::OcrApi {
            message: with_native_error("PDF page rendering produced no images", native_error),
            status_code: None,
        });
    }

    let mut pages = Vec::with_capacity(page_images.len());
    for image in &page_images {
        match extract_image_local(image, None).await {
            Ok(page) => pages.push(page.full_text),
            Err(e) => {
                let _ = fs::remove_dir_all(&render_dir);
                return Err(e);
            }
        }
    }
    let _ = fs::remove_dir_all(&render_dir);

    let full_text = pages.join("\x0C");
    if full_text.trim().is_empty() {
        return Err(DocsError::OcrApi {
            message: with_native_error("scanned PDF OCR produced no text", native_error),
            status_code: None,
        });
    }
    let offsets = compute_pdf_page_offsets(&full_text);
    Ok(OcrExtractResult {
        page_count: offsets.len() as u32,
        page_offsets: offsets,
        full_text,
        processing_duration_ms: started.elapsed().as_millis() as u64,
        quality: None,
    })
}

async fn render_pdf_pages(path: &Path, render_dir: &Path) -> Result<Vec<PathBuf>, DocsError> {
    let prefix = render_dir.join("page");
    let args = ["-png".as_ref(), path.as_os_str(), prefix.as_os_str()];
    let run = output_of("pdftoppm", "ARCHON_PDFTOPPM_BIN", args);
    let output = tokio::time::timeout(pdf_render_timeout(), run)
        .await
        .map_err(|_elapsed| DocsError::OcrApi {
            message: format!(
                "pdftoppm PDF render timed out after {}s",
                pdf_render_timeout().as_secs()
            ),
            status_code: None,
        })?
        .map_err(|e| DocsError::OcrApi {
            message: format!(
                "pdftoppm not found or failed to start for scanned PDF OCR. \
             Install poppler-utils. ({e})"
            ),
            status_code: None,
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(DocsError::OcrApi {
            message: format!("pdftoppm PDF render failed: {}", stderr.trim()),
            status_code: Some(output.status.code().unwrap_or(1) as u16),
        });
    }

    let mut images = fs::read_dir(render_dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect::<Vec<_>>();
    images.sort();
    Ok(images)
}

fn with_native_error(message: &str, native_error: Option<String>) -> String {
    match native_error {
        Some(error) if !error.trim().is_empty() => format!("{message}; native extraction: {error}"),
        _ => message.to_string(),
    }
}

/// Split text at form-feed characters (\x0C) to determine page boundaries.
fn compute_pdf_page_offsets(text: &str) -> Vec<PageOffset> {
    let mut offsets = Vec::new();
    let mut page = 1u32;
    let mut char_start = 0usize;

    for (i, ch) in text.char_indices() {
        if ch == '\x0C' {
            offsets.push(PageOffset {
                page,
                char_start,
                char_end: i,
            });
            page += 1;
            char_start = i + 1;
        }
    }

    // Final page (or entire document if no form feeds)
    let text_len = text.len();
    if char_start < text_len || offsets.is_empty() {
        offsets.push(PageOffset {
            page,
            char_start,
            char_end: text_len,
        });
    }

    offsets
}

// Unix-gated: the OCR command mocks are `#!/bin/sh` scripts made executable
// with `chmod 0755`, which has no Windows equivalent.
#[cfg(all(test, unix))]
#[path = "local_tests.rs"]
mod tests;
