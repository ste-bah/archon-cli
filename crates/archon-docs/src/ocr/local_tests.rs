use super::*;
use crate::test_exec::write_executable;

fn set_ocr_command_env(pdftotext: &Path, pdftoppm: &Path, tesseract: &Path, log: &Path) {
    unsafe {
        std::env::set_var("ARCHON_PDFTOTEXT_BIN", pdftotext);
        std::env::set_var("ARCHON_PDFTOPPM_BIN", pdftoppm);
        std::env::set_var("ARCHON_TESSERACT_BIN", tesseract);
        std::env::set_var("ARCHON_OCR_TEST_LOG", log);
    }
}

struct OcrEnvGuard;

impl Drop for OcrEnvGuard {
    fn drop(&mut self) {
        unsafe {
            std::env::remove_var("ARCHON_PDFTOTEXT_BIN");
            std::env::remove_var("ARCHON_PDFTOPPM_BIN");
            std::env::remove_var("ARCHON_TESSERACT_BIN");
            std::env::remove_var("ARCHON_OCR_TEST_LOG");
        }
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_scanned_pdf_fallback_renders_pages_and_ocr_source_of_truth() {
    let temp = tempfile::tempdir().unwrap();
    let log = temp.path().join("commands.log");
    let pdftotext = temp.path().join("pdftotext");
    let pdftoppm = temp.path().join("pdftoppm");
    let tesseract = temp.path().join("tesseract");
    let pdf = temp.path().join("scan.pdf");
    fs::write(&pdf, b"%PDF fake scanned fixture").unwrap();

    write_executable(
        &pdftotext,
        r#"#!/usr/bin/env bash
echo "pdftotext:$*" >> "$ARCHON_OCR_TEST_LOG"
exit 0
"#,
    );
    write_executable(
        &pdftoppm,
        r#"#!/usr/bin/env bash
echo "pdftoppm:$*" >> "$ARCHON_OCR_TEST_LOG"
prefix="${@: -1}"
printf 'png-one' > "${prefix}-1.png"
printf 'png-two' > "${prefix}-2.png"
"#,
    );
    write_executable(
        &tesseract,
        r#"#!/usr/bin/env bash
echo "tesseract:$*" >> "$ARCHON_OCR_TEST_LOG"
case "$1" in
  *-1.png) echo "alpha page OCR" ;;
  *) echo "beta page OCR" ;;
esac
"#,
    );
    set_ocr_command_env(&pdftotext, &pdftoppm, &tesseract, &log);
    let _env_guard = OcrEnvGuard;

    let result = LocalOcrProvider
        .extract(OcrRequest {
            file_path: pdf.to_string_lossy().to_string(),
            document_id: "doc-scan".into(),
            ocr_run_id: "ocr-scan".into(),
            page_range: None,
            language_hint: None,
        })
        .await
        .unwrap();

    assert_eq!(result.page_count, 2);
    assert!(result.full_text.contains("alpha page OCR"));
    assert!(result.full_text.contains("beta page OCR"));
    assert_eq!(result.page_offsets.len(), 2);

    let command_log = fs::read_to_string(log).unwrap();
    assert!(command_log.contains("pdftotext:-layout"));
    assert!(command_log.contains("pdftoppm:-png"));
    assert_eq!(command_log.matches("tesseract:").count(), 2);
}
