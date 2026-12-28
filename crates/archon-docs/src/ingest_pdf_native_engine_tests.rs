//! The end-to-end tests of the native route on the engines a policy can name with poppler's text:
//! `tsv`, which the default policy runs and which needs a Python without any package, and `hybrid`,
//! which a policy turns on and which needs its packages. Each test body is in the parent module and
//! takes the policy, so both engines answer to the same assertions.

use super::*;
use archon_policy::{EffectivePolicy, PdfNativeEngine};

/// The policy of a workspace without settings, on a host with poppler and a Python; `None` on a
/// host without them (a skip that names the test, or a failure where
/// `ARCHON_TEST_REQUIRE_PDF_TOOLS=1`).
fn default_policy() -> Option<EffectivePolicy> {
    let policy = EffectivePolicy::default();
    assert_eq!(policy.docs.pdf.pdf_native_engine, PdfNativeEngine::Tsv);
    host_has_pdf_tools(PdfNeeds::Python).then_some(policy)
}

/// The same with `hybrid` asked for, on a host that has its packages too (a failure where
/// `ARCHON_TEST_REQUIRE_PDF_PACKAGES=1` and they are missing).
fn hybrid_policy() -> Option<EffectivePolicy> {
    let mut policy = EffectivePolicy::default();
    policy.docs.pdf.pdf_native_engine = PdfNativeEngine::Hybrid;
    host_has_pdf_tools(PdfNeeds::Sidecar).then_some(policy)
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_born_digital_pdf_gets_native_coordinates_end_to_end() {
    let Some(policy) = default_policy() else {
        return;
    };
    born_digital_pdf_gets_native_coordinates(&policy).await;
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_born_digital_pdf_gets_native_coordinates_on_the_hybrid_engine() {
    let Some(policy) = hybrid_policy() else {
        return;
    };
    born_digital_pdf_gets_native_coordinates(&policy).await;
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_reprocess_clears_stale_block_and_page_break_rows() {
    let Some(policy) = default_policy() else {
        return;
    };
    reprocess_clears_stale_block_and_page_break_rows(&policy).await;
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_reprocess_clears_stale_block_and_page_break_rows_on_the_hybrid_engine() {
    let Some(policy) = hybrid_policy() else {
        return;
    };
    reprocess_clears_stale_block_and_page_break_rows(&policy).await;
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_reprocess_removes_orphan_vectors() {
    let Some(policy) = default_policy() else {
        return;
    };
    reprocess_removes_orphan_vectors(&policy).await;
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_reprocess_removes_orphan_vectors_on_the_hybrid_engine() {
    let Some(policy) = hybrid_policy() else {
        return;
    };
    reprocess_removes_orphan_vectors(&policy).await;
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_native_text_matches_flat_pdftotext() {
    let Some(policy) = default_policy() else {
        return;
    };
    native_text_matches_flat_pdftotext(&policy).await;
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_native_text_matches_flat_pdftotext_on_the_hybrid_engine() {
    let Some(policy) = hybrid_policy() else {
        return;
    };
    native_text_matches_flat_pdftotext(&policy).await;
}
