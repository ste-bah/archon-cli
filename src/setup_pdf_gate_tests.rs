//! The PDF test declarations `crate::setup` registers, held to the names the PDF tests read
//! (`archon_test_support::pdf_test_gate`). In a file of its own so that `src/setup.rs` stays
//! under the 500-line ceiling (`archon-tui`'s `preserve_file_size_ceiling_gate`).

/// The names a test runner declares its PDF tools with are the names the PDF tests read, and
/// an archon started with them set warns about neither.
#[test]
fn the_pdf_test_declarations_are_the_gate_s_names_and_are_recognized() {
    use archon_test_support::pdf_test_gate::{REQUIRE_PDF_PACKAGES_ENV, REQUIRE_PDF_TOOLS_ENV};
    assert_eq!(
        crate::setup::TEST_REQUIRE_PDF_TOOLS_ENV,
        REQUIRE_PDF_TOOLS_ENV
    );
    assert_eq!(
        crate::setup::TEST_REQUIRE_PDF_PACKAGES_ENV,
        REQUIRE_PDF_PACKAGES_ENV
    );
    for name in [REQUIRE_PDF_TOOLS_ENV, REQUIRE_PDF_PACKAGES_ENV] {
        let env = [(name.to_string(), "1".to_string())].into();
        let unrecognized = archon_core::env_vars::warn_unrecognized_archon_vars(
            &env,
            &crate::setup::extra_known_env_vars(),
        );
        assert!(unrecognized.is_empty(), "{name} was reported unrecognized");
    }
}
