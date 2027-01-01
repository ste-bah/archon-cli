//! The rule of `pdf_test_gate`, with made-up inputs: the variables' values are passed in, and no
//! test here sets the process environment.

use super::*;

fn declared(tools: Option<&str>, packages: Option<&str>) -> Declared {
    Declared::from_values(tools.map(OsStr::new), packages.map(OsStr::new))
}

fn poppler() -> Lack {
    Lack::new(PdfTool::Poppler, "poppler's pdftotext")
}
fn python() -> Lack {
    Lack::new(PdfTool::Python, "a Python that runs: python3")
}
fn packages() -> Lack {
    Lack::new(
        PdfTool::Packages,
        "the hybrid engine's packages under python3",
    )
}

#[test]
fn only_the_value_1_declares() {
    assert_eq!(declared(None, None), Declared::default());
    for value in ["", "0", "true", " 1", "yes"] {
        assert_eq!(
            declared(Some(value), Some(value)),
            Declared::default(),
            "{value:?}"
        );
    }
    let both = Declared {
        tools: true,
        packages: true,
    };
    assert_eq!(declared(Some("1"), Some("1")), both);
}

#[test]
fn a_test_that_lacks_nothing_runs_whatever_is_declared() {
    for tools in [None, Some("1")] {
        for packages in [None, Some("1")] {
            let gate = decide("t", &[], declared(tools, packages));
            assert_eq!(gate, PdfToolsGate::Run, "{tools:?} {packages:?}");
        }
    }
}

/// Each missing item under each declaration: it fails exactly where its own variable is `1`.
#[test]
fn each_missing_item_fails_only_where_its_variable_declares_it() {
    let cases = [
        (poppler(), REQUIRE_PDF_TOOLS_ENV, [true, false, true, false]),
        (python(), REQUIRE_PDF_TOOLS_ENV, [true, false, true, false]),
        (
            packages(),
            REQUIRE_PDF_PACKAGES_ENV,
            [true, true, false, false],
        ),
    ];
    let declarations = [
        (Some("1"), Some("1")),
        (None, Some("1")),
        (Some("1"), None),
        (None, None),
    ];
    for (lack, variable, fails) in cases {
        for ((tools, packages), fails) in declarations.into_iter().zip(fails) {
            let gate = decide(
                "mod::t",
                std::slice::from_ref(&lack),
                declared(tools, packages),
            );
            let case = format!("{lack:?} under {tools:?}/{packages:?}: {gate:?}");
            if fails {
                let PdfToolsGate::Fail(why) = gate else {
                    panic!("must fail: {case}");
                };
                assert!(why.starts_with("mod::t: "), "{case}");
                assert!(why.contains(&format!("{variable}=1")), "{case}");
                assert!(why.contains(&lack.what), "{case}");
            } else {
                let line = format!("SKIP mod::t: this host lacks {}\n", lack.what);
                assert_eq!(gate, PdfToolsGate::Skip(line), "{case}");
            }
        }
    }
}

/// Packages missing on a runner that declares only poppler and Python: the test skips, so a
/// hosted job that installs poppler alone stays green.
#[test]
fn a_runner_with_poppler_alone_skips_a_test_that_needs_the_packages() {
    let gate = decide("t", &[packages()], declared(Some("1"), None));
    assert!(matches!(gate, PdfToolsGate::Skip(_)), "{gate:?}");
}

#[test]
fn a_declared_missing_item_fails_and_names_only_the_declared_ones() {
    let gate = decide("t", &[poppler(), packages()], declared(Some("1"), None));
    let PdfToolsGate::Fail(why) = gate else {
        panic!("poppler is declared: {gate:?}");
    };
    assert!(why.contains("poppler's pdftotext"), "{why}");
    assert!(!why.contains("hybrid"), "{why}");
}

#[test]
fn several_missing_items_are_all_in_the_skip_line() {
    let gate = decide(
        "t",
        &[poppler(), python(), packages()],
        declared(None, None),
    );
    let line = "SKIP t: this host lacks poppler's pdftotext; a Python that runs: python3; \
                the hybrid engine's packages under python3\n";
    assert_eq!(gate, PdfToolsGate::Skip(line.to_string()));
}

/// Archon's lookup gives each poppler program a path or why there is none; only the missing ones
/// are lacks, each a poppler lack named with its program and why.
#[test]
fn only_the_poppler_programs_not_found_are_missing() {
    let tools = [
        ("pdftotext", Ok(PathBuf::from("/opt/poppler/pdftotext"))),
        ("pdfinfo", Err("not on PATH".to_string())),
        ("pdfimages", Ok(PathBuf::from("/opt/poppler/pdfimages"))),
        (
            "pdftoppm",
            Err("ARCHON_PDFTOPPM_BIN names no file".to_string()),
        ),
    ];
    let lacks = missing_of(tools, |_| None);
    assert_eq!(
        lacks,
        vec![
            Lack::new(PdfTool::Poppler, "poppler's pdfinfo (not on PATH)"),
            Lack::new(
                PdfTool::Poppler,
                "poppler's pdftoppm (ARCHON_PDFTOPPM_BIN names no file)"
            ),
        ]
    );
    let all_found = [("pdftotext", Ok(PathBuf::from("/opt/poppler/pdftotext")))];
    assert!(missing_of(all_found, |_| None).is_empty());
}

/// Only `pdftotext` is checked beyond being found, and what the check says is the lack.
#[test]
fn a_pdftotext_that_is_found_but_no_use_is_missing() {
    let found = |name| (name, Ok(PathBuf::from("/opt/xpdf").join(name)));
    let lack = poppler_lack("pdftotext", "the one found is not poppler's");
    let lacks = missing_of([found("pdftotext"), found("pdfimages")], |path| {
        assert_eq!(path, Path::new("/opt/xpdf/pdftotext"));
        Some(lack.clone())
    });
    assert_eq!(lacks, [lack]);
}

#[test]
fn only_poppler_s_pdftotext_with_the_tsv_option_is_of_use() {
    let poppler = "pdftotext version 24.02.0\n\
                   Copyright 2005-2024 The Poppler Developers - http://poppler.freedesktop.org\n\
                   Copyright 1996-2011, 2022 Glyph & Cog, LLC\n";
    let xpdf = "pdftotext version 4.05 [www.xpdfreader.com]\n\
                Copyright 1996-2024 Glyph & Cog, LLC\n";
    let with_tsv = "  -tsv                 : generate a simple TSV file\n";
    let without = "  -cfg <string>          : configuration file to use in place of .xpdfrc\n";
    assert_eq!(pdftotext_fault(poppler, with_tsv), None);
    assert_eq!(
        pdftotext_fault(poppler, without),
        Some("the one found has no -tsv option")
    );
    for usage in [with_tsv, without] {
        assert_eq!(
            pdftotext_fault(xpdf, usage),
            Some("the one found is not poppler's")
        );
    }
}

#[test]
fn a_pdftotext_that_does_not_start_is_missing() {
    let nowhere = std::env::temp_dir()
        .join("no-such-folder")
        .join("pdftotext");
    let lack = missing_pdftotext(nowhere).expect("a program that is not there");
    assert_eq!(lack.tool, PdfTool::Poppler);
    assert!(
        lack.what.starts_with("poppler's pdftotext ("),
        "{}",
        lack.what
    );
}
