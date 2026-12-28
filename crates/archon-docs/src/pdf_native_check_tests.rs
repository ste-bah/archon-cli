//! The check before a reprocess, on the real sidecar: the test PDF is read by every engine, and the
//! run leaves nothing in the equations folder. What a wrong setting costs the documents of a run is
//! tested where the run is (`archon_knowledge::pipeline`, `setting_tests`).

use super::*;

fn source(engine: PdfNativeEngine) -> PdfNativeSource {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/archon_pdf_native_sidecar.py");
    PdfNativeSource {
        python: PdfNativeSource::interpreter_for(&PdfPolicy::default()).0,
        script,
        engine,
    }
}

/// Whether the host has what a check needs: poppler's programs as archon finds them (every check
/// reads the test PDF with `pdftotext`), the interpreter (the `tsv` engine's check asks only for
/// it), and with `packages` the hybrid engine's packages. Without one the test says it is skipped,
/// and where the runner declares it the test fails (`archon_test_support::pdf_test_gate`).
async fn host_can_check(packages: bool) -> bool {
    use archon_test_support::pdf_test_gate::{Lack, PdfTool};
    let mut lacks = archon_test_support::pdf_test_gate::missing_poppler(crate::poppler_tools());
    match source(PdfNativeEngine::Tsv).interpreter_fault().await {
        Some(fault) => lacks.push(Lack::new(PdfTool::Python, fault)),
        None if packages => lacks.extend(
            source(PdfNativeEngine::Hybrid)
                .interpreter_fault()
                .await
                .map(|fault| {
                    Lack::new(
                        PdfTool::Packages,
                        format!("what the hybrid engine needs: {fault}"),
                    )
                }),
        ),
        None => {}
    }
    let test = archon_test_support::pdf_test_gate::this_test();
    archon_test_support::pdf_test_gate::pdf_tools_present(&test, &lacks)
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn pdf_native_check_every_engine_reads_the_test_pdf() {
    if !host_can_check(true).await {
        return;
    }
    for engine in [
        PdfNativeEngine::Hybrid,
        PdfNativeEngine::Pymupdf,
        PdfNativeEngine::Tsv,
    ] {
        let fault = source(engine).fault().await;
        assert_eq!(fault, None, "{engine:?}");
    }
}

/// `ARCHON_EQUATIONS_DIR` set for one test and put back as it was on drop.
struct EquationsDir(Option<std::ffi::OsString>);
impl EquationsDir {
    fn set(folder: &Path) -> Self {
        let before = std::env::var_os(EQUATIONS_DIR_ENV);
        unsafe { std::env::set_var(EQUATIONS_DIR_ENV, folder) };
        EquationsDir(before)
    }
}
impl Drop for EquationsDir {
    fn drop(&mut self) {
        match self.0.take() {
            Some(before) => unsafe { std::env::set_var(EQUATIONS_DIR_ENV, before) },
            None => unsafe { std::env::remove_var(EQUATIONS_DIR_ENV) },
        }
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn pdf_native_check_leaves_nothing_in_the_equations_folder() {
    // The `tsv` engine only: no package is needed.
    if !host_can_check(false).await {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let _env = EquationsDir::set(folder.path());
    let fault = source(PdfNativeEngine::Tsv).fault().await;
    assert_eq!(fault, None);
    let left = std::fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(left, 0, "a listing for the test PDF");
}

#[tokio::test]
async fn pdf_native_check_names_the_interpreter_and_the_script_that_failed() {
    let mut wrong = source(PdfNativeEngine::Tsv);
    let dir = tempfile::tempdir().unwrap();
    wrong.script = dir.path().join("not_a_sidecar.py");
    std::fs::write(&wrong.script, "raise SystemExit(7)\n").unwrap();
    let said = wrong.fault().await.expect("a fault");
    assert!(said.starts_with(SCRIPT_FAULT), "{said}");
    for named in [
        wrong.script.to_str().unwrap(),
        wrong.python.as_str(),
        SCRIPT_ENV,
    ] {
        assert!(said.contains(named), "names {named}: {said}");
    }
    let err = DocsError::Validation { message: said };
    assert!(err.stops_the_run() && !err.is_missing_environment());

    // A folder for an interpreter: not found, or no permission, whichever the platform says.
    wrong.python = dir.path().to_string_lossy().into_owned();
    let said = wrong.fault().await.expect("a fault");
    let err = DocsError::Validation { message: said };
    assert!(err.is_missing_environment(), "{err}");
    assert!(err.to_string().contains(&wrong.python), "{err}");
}

/// A block tree this binary reads: one page with one paragraph.
const TREE: &str = r#"{"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/0/Page/0", "bbox": [0, 0, 612, 792], "children": [{"block_type": "Text", "id": "/page/0/Text/0", "html": "<p>A paragraph.</p>", "bbox": [72, 72, 540, 100], "children": []}]}]}"#;

#[tokio::test]
async fn pdf_native_check_refuses_a_script_that_prints_no_text_block() {
    let dir = tempfile::tempdir().unwrap();
    let mut blank = source(PdfNativeEngine::Tsv);
    blank.script = dir.path().join("blank.py");
    let page = r#"{"block_type": "Page", "id": "/page/0/Page/0", "bbox": [0, 0, 612, 792], "children": []}"#;
    let tree = format!(r#"{{"block_type": "Document", "children": [{page}]}}"#);
    std::fs::write(&blank.script, format!("print({tree:?})\n")).unwrap();
    let said = blank.fault().await.expect("a fault");
    assert!(said.starts_with(SCRIPT_FAULT), "{said}");
    assert!(said.contains("it printed no text block"), "{said}");
}

#[tokio::test]
async fn pdf_native_check_asks_the_interpreter_for_the_packages_of_the_engine() {
    // The stand-in reads the test PDF without a package, so only the question finds them missing.
    let dir = tempfile::tempdir().unwrap();
    let mut bare = source(PdfNativeEngine::Hybrid);
    let python = python_that_notes_its_flags(dir.path(), &dir.path().join("flags.txt"));
    bare.python = python.to_string_lossy().into_owned();
    bare.script = dir.path().join("stand_in.py");
    std::fs::write(&bare.script, format!("print({TREE:?})\n")).unwrap();
    let said = bare.fault().await.expect("a fault");
    let err = DocsError::Validation { message: said };
    assert!(err.is_missing_environment(), "{err}");
    assert!(err.to_string().contains("pymupdf4llm"), "{err}");

    bare.engine = PdfNativeEngine::Tsv;
    assert_eq!(bare.fault().await, None, "tsv needs no package");
}

/// Runs `python` with `args`; its output.
fn python(python: &Path, args: &[&std::ffi::OsStr]) -> String {
    let out = std::process::Command::new(python).args(args).output();
    let out = out.unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A virtual environment in `dir` whose interpreter notes, at every start, the flags it was started
/// with as a line of `log`. Python reads a `.pth` file of its own site-packages when isolated too.
fn python_that_notes_its_flags(dir: &Path, log: &Path) -> PathBuf {
    let venv = dir.join("venv");
    let host = PdfNativeSource::interpreter_for(&PdfPolicy::default()).0;
    let make = ["-m", "venv", "--without-pip"].map(std::ffi::OsStr::new);
    python(Path::new(&host), &[&make[..], &[venv.as_os_str()]].concat());
    let noting = if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    };
    let ask = "import sysconfig; print(sysconfig.get_path('purelib'))";
    let packages = PathBuf::from(python(&noting, &["-c", ask].map(std::ffi::OsStr::new)));
    let body = format!(
        "import sys\nf = sys.flags\nwith open({:?}, 'a') as log:\n    print('isolated', f.isolated, \
         'no bytecode', f.dont_write_bytecode, 'utf8', f.utf8_mode, file=log)\n",
        log.to_str().unwrap()
    );
    std::fs::write(packages.join("note_flags.py"), body).unwrap();
    std::fs::write(packages.join("note_flags.pth"), "import note_flags\n").unwrap();
    noting
}

#[tokio::test]
async fn pdf_native_check_starts_python_as_a_document_s_run_does() {
    // An interpreter started in another way can find other packages, or refuse the flags: the check
    // would then pass or refuse a setting that the documents meet differently.
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("flags.txt");
    let mut source = source(PdfNativeEngine::Tsv);
    source.python = python_that_notes_its_flags(dir.path(), &log)
        .to_string_lossy()
        .into_owned();
    source.script = dir.path().join("stand_in.py");
    std::fs::write(&source.script, format!("print({TREE:?})\n")).unwrap();
    let starts = || {
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        said.lines().map(str::to_string).collect::<Vec<_>>()
    };

    let blocks = source.blocks_for(Path::new("a.pdf")).await.unwrap();
    assert!(blocks.is_some(), "the stand-in's tree is read");
    let document = starts();
    assert_eq!(document, ["isolated 1 no bytecode 1 utf8 1"]);

    let probe = PdfNativeSource::probe_interpreter(&source.python).await;
    assert!(probe.is_ok(), "{probe:?}");
    assert_eq!(starts(), document, "the probe");

    let read = source.run_on_test_pdf(Path::new("test.pdf")).await;
    assert!(matches!(read, Ok(Some(_))), "the test run reads the tree");
    assert_eq!(starts(), document, "the test run before a reprocess");

    assert_eq!(source.fault().await, None);
    let whole = starts();
    assert_eq!(whole, [&document[..], &document[..]].concat(), "the check");
}
