use super::*;

fn probe_with(missing: &[&str]) -> Result<InterpreterProbe, String> {
    Ok(InterpreterProbe {
        version: "3.12.3".into(),
        modules: PdfNativeSource::PACKAGES
            .iter()
            .map(|(m, _)| (m.to_string(), !missing.contains(m)))
            .collect(),
    })
}

fn facts(engine: PdfNativeEngine, probe: Result<InterpreterProbe, String>) -> Facts {
    Facts {
        extractor_on: true,
        engine,
        tools: ["pdftotext", "pdfinfo", "pdfimages", "pdftoppm"]
            .map(|t| (t, Ok(PathBuf::from(format!("/usr/bin/{t}")))))
            .to_vec(),
        python: "/ws/py".into(),
        python_from: "ARCHON_PDF_NATIVE_PYTHON",
        probe,
        script: Ok(Some((
            PathBuf::from("/ws/scripts/archon_pdf_native_sidecar.py"),
            "the development checkout this archon was built in",
        ))),
        venv: PathBuf::from("/nonexistent-home/.archon/venv-native"),
        workspace_venv: None,
    }
}

fn status_of<'a>(lines: &'a [Line], what: &str) -> &'a Line {
    lines.iter().find(|l| l.what == what).expect(what)
}

#[test]
fn everything_found_reports_found_and_nothing_missing() {
    let (lines, missing) = report(&facts(PdfNativeEngine::Hybrid, probe_with(&[])));
    assert!(missing.is_empty(), "{missing:?}");
    for what in [
        "poppler pdftotext",
        "python",
        "package pymupdf-layout",
        "sidecar script",
    ] {
        assert_eq!(status_of(&lines, what).status, "found", "{what}");
    }
    assert!(
        status_of(&lines, "python")
            .detail
            .contains("ARCHON_PDF_NATIVE_PYTHON")
    );
    assert_eq!(
        status_of(&lines, "sidecar script").detail,
        "/ws/scripts/archon_pdf_native_sidecar.py (from the development checkout this archon \
         was built in)"
    );
}

#[test]
fn the_sidecar_script_and_its_reason_come_from_the_resolver() {
    // The doctor's script and reason are the resolver's, not worked out again
    // here. A policy path is reported as the policy's; the extractor off gives no script.
    // (The embedded and development-checkout reasons are the resolver's own tests; the
    // embedded one is also read from a built binary in the issue's evidence.)
    let pdf = PdfPolicy::default();
    assert!(pdf.use_pdf_native_extractor);
    let named = tempfile::tempdir().unwrap();
    let script = named.path().join("mine.py");
    std::fs::write(&script, "# named\n").unwrap();
    let mut policy = pdf.clone();
    policy.pdf_native_script = Some(script.to_string_lossy().into_owned());
    let got = PdfNativeSource::script_for(&policy).unwrap().unwrap();
    assert_eq!(got, (script, "pdf_native_script in the policy"));
    let off = PdfPolicy {
        use_pdf_native_extractor: false,
        ..PdfPolicy::default()
    };
    assert_eq!(PdfNativeSource::script_for(&off).unwrap(), None);
}

#[test]
fn a_venv_without_pymupdf_layout_names_the_package() {
    let (lines, missing) = report(&facts(
        PdfNativeEngine::Hybrid,
        probe_with(&["pymupdf.layout"]),
    ));
    assert_eq!(missing, ["pymupdf-layout"]);
    let l = status_of(&lines, "package pymupdf-layout");
    assert_eq!(l.status, "missing");
    assert!(
        l.detail.contains("pymupdf.layout not importable by /ws/py"),
        "{l:?}"
    );
    assert_eq!(status_of(&lines, "package pymupdf").status, "found");
}

#[test]
fn an_interpreter_that_is_not_there_is_missing_with_every_package() {
    let (lines, missing) = report(&facts(
        PdfNativeEngine::Hybrid,
        Err("not found (No such file or directory)".into()),
    ));
    assert_eq!(status_of(&lines, "python").status, "missing");
    assert!(
        missing.contains(&"the interpreter /ws/py".to_string()),
        "{missing:?}"
    );
    for (_, pip) in PdfNativeSource::PACKAGES {
        assert!(missing.contains(&pip.to_string()), "{pip}: {missing:?}");
    }
}

#[test]
fn the_tsv_engine_does_not_require_the_venv() {
    let (lines, missing) = report(&facts(
        PdfNativeEngine::Tsv,
        probe_with(&["pymupdf", "pymupdf.layout", "pymupdf4llm", "onnxruntime"]),
    ));
    assert!(missing.is_empty(), "{missing:?}");
    let l = status_of(&lines, "package pymupdf");
    assert_eq!(l.status, "n/a");
    assert!(l.detail.contains("pdf_native_engine = tsv"), "{l:?}");
    let hybrid = status_of(&lines, "hybrid route unavailable");
    assert_eq!(hybrid.status, "n/a");
    for named in [
        "pymupdf, pymupdf-layout, pymupdf4llm, onnxruntime",
        "/ws/py",
        "install-system-deps.sh --with-pdf-native",
        "install-system-deps.ps1 -WithPdfNative",
        "pdf_native_engine = \"hybrid\"",
    ] {
        assert!(hybrid.detail.contains(named), "{named}: {hybrid:?}");
    }
    let venv = status_of(&lines, PdfNativeSource::VENV);
    assert!(venv.detail.contains("the venv is not required"), "{venv:?}");
}

fn route_lines(f: &Facts) -> Vec<(&'static str, String)> {
    let (lines, _) = report(f);
    let route = lines.into_iter().filter(|l| l.what.starts_with("hybrid"));
    route.map(|l| (l.status, l.what)).collect()
}

#[test]
fn the_hybrid_route_has_a_line_on_the_tsv_engine_only() {
    let with_all = facts(PdfNativeEngine::Tsv, probe_with(&[]));
    assert_eq!(
        route_lines(&with_all),
        [("found", "hybrid route available".to_string())]
    );
    let without_one = facts(PdfNativeEngine::Tsv, probe_with(&["pymupdf.layout"]));
    assert_eq!(
        route_lines(&without_one),
        [("n/a", "hybrid route unavailable".to_string())]
    );
    // Asked for, the packages are required and have their own lines; switched off, no engine runs.
    for engine in [PdfNativeEngine::Hybrid, PdfNativeEngine::Pymupdf] {
        let asked = facts(engine, probe_with(&["pymupdf"]));
        assert_eq!(report(&asked).1, ["pymupdf"], "{engine:?}");
        assert!(route_lines(&asked).is_empty(), "{engine:?}");
    }
    let mut off = facts(PdfNativeEngine::Tsv, probe_with(&["pymupdf"]));
    off.extractor_on = false;
    assert!(route_lines(&off).is_empty());
}

#[test]
fn on_the_tsv_engine_poppler_and_python_stay_required_and_their_step_installs_no_package() {
    let mut f = facts(PdfNativeEngine::Tsv, Err("not found".into()));
    f.tools[0].1 = Err("pdftotext is not on the PATH".into());
    let (lines, missing) = report(&f);
    assert_eq!(missing, ["pdftotext", "the interpreter /ws/py"]);
    assert_eq!(status_of(&lines, "python").status, "missing");
    let said = missing_message(f.engine, &missing);
    let tells = |said: &str, named: &str| assert!(said.contains(named), "{named}: {said}");
    tells(&said, "2 required dependencies are missing");
    tells(&said, "`scripts/install-system-deps.sh` (on");
    assert!(!said.contains("pdf-native"), "{said}");
    let hybrid = missing_message(PdfNativeEngine::Hybrid, &["pymupdf".into()]);
    tells(&hybrid, "1 required dependency is missing");
    tells(&hybrid, "--with-pdf-native");
    tells(&hybrid, "the default, \"tsv\"");
}

#[test]
fn a_missing_poppler_tool_and_a_missing_script_are_required() {
    let mut f = facts(PdfNativeEngine::Hybrid, probe_with(&[]));
    f.tools[0].1 = Err("pdftotext is not on the PATH".into());
    f.script = Err("sidecar script was not found; looked at: x".into());
    let (lines, missing) = report(&f);
    assert_eq!(missing, ["pdftotext", "the sidecar script"]);
    assert_eq!(
        status_of(&lines, "poppler pdftotext").detail,
        "pdftotext is not on the PATH (poppler-utils)"
    );
}

/// The doctor and the ingest look a program up in one way, so a `pdftotext` that the user names is
/// the one reported, and one that is not there is not passed over for another.
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn the_doctor_reports_the_pdftotext_that_the_ingest_runs() {
    let variable = "ARCHON_PDFTOTEXT_BIN";
    let before = std::env::var_os(variable);
    let gone = std::env::temp_dir()
        .join("no such folder")
        .join("pdftotext");
    unsafe { std::env::set_var(variable, &gone) };
    let facts = gather(&PdfPolicy::default()).await;
    match before {
        Some(value) => unsafe { std::env::set_var(variable, value) },
        None => unsafe { std::env::remove_var(variable) },
    }
    let (lines, missing) = report(&facts);
    assert!(missing.contains(&"pdftotext".to_string()), "{missing:?}");
    let line = status_of(&lines, "poppler pdftotext");
    assert!(line.detail.contains(variable), "{line:?}");
    assert!(line.detail.contains(gone.to_str().unwrap()), "{line:?}");
}

#[test]
fn an_environment_of_the_project_folder_is_listed_as_ignored_with_the_new_place() {
    let mut f = facts(PdfNativeEngine::Tsv, probe_with(&[]));
    f.workspace_venv = Some(PathBuf::from("/ws/.archon/venv-native"));
    let (lines, missing) = report(&f);
    assert!(missing.is_empty(), "{missing:?}");
    let line = status_of(&lines, "venv of the project folder");
    assert_eq!(line.status, "ignored");
    for named in ["/ws/.archon/venv-native is not used", "--with-pdf-native"] {
        assert!(line.detail.contains(named), "{named}: {line:?}");
    }
}
