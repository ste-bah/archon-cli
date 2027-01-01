//! The native route's environment at the source: the engine with no policy file, the sidecar's interpreter,
//! and an interpreter that is not there. Its own file because `pdf_native_source_tests.rs` is near
//! the 500-line limit.

use super::super::env::default_interpreter;
use super::*;

#[test]
fn with_no_policy_file_the_sidecar_runs_the_tsv_engine() {
    // With nothing configured the native route runs `tsv`, which needs no package that archon
    // does not ship. The policy is what the loader gives for a workspace with no policy file; the
    // script is named so the test does not depend on where the test binary was built.
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join(".archon").join("policy.toml");
    let load = archon_policy::load_policy_from_sources(&[archon_policy::PolicySource {
        label: "workspace",
        path: absent.clone(),
    }])
    .expect("no policy file loads the defaults");
    assert_eq!(load.missing_sources, vec![absent], "the file is absent");
    let mut pdf = load.policy.docs.pdf;
    pdf.pdf_native_script = Some(repo_script().to_string_lossy().into_owned());
    let src = resolved(&pdf);
    assert_eq!(src.engine_label(), "tsv");
    let args: Vec<String> = src
        .command_args(Path::new("/x/a.pdf"))
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        &args[1..],
        ["/x/a.pdf", "--engine", "tsv"],
        "the engine is passed to the sidecar, not left to its own default"
    );
}

/// `ARCHON_PDF_NATIVE_PYTHON` set for one test and put back as it was on drop (a run that names
/// the native interpreter this way keeps it for the tests after this one); the test is serial
/// with every other docs test.
struct PythonEnv(Option<std::ffi::OsString>);
impl PythonEnv {
    fn set(value: &str) -> Self {
        let before = std::env::var_os(PYTHON_ENV);
        unsafe { std::env::set_var(PYTHON_ENV, value) };
        PythonEnv(before)
    }
}
impl Drop for PythonEnv {
    fn drop(&mut self) {
        match self.0.take() {
            Some(before) => unsafe { std::env::set_var(PYTHON_ENV, before) },
            None => unsafe { std::env::remove_var(PYTHON_ENV) },
        }
    }
}

#[test]
#[serial_test::serial(docs_global_state)]
fn the_interpreter_is_the_policy_s_then_the_environment_s_then_the_platform_default() {
    // The merged policy's contract (archon-policy models_pdf.rs, .archon/policy.example.toml):
    // pdf_native_python, else ARCHON_PDF_NATIVE_PYTHON. Had only the policy key been read, an
    // interpreter named in the environment would never be used. Both win on every platform; the
    // platform default applies only when both are unset.
    let script = repo_script().to_string_lossy().into_owned();
    let mut p = policy_with(Some(script), true);
    // A full path on every system: on Windows one without a drive is none.
    let named = std::env::temp_dir().join("native").join("python");
    let named = named.to_str().unwrap();
    let env = PythonEnv::set(named);
    assert_eq!(resolved(&p).python, named);
    p.pdf_native_python = Some("/policy/bin/python".into());
    assert_eq!(resolved(&p).python, "/policy/bin/python", "the policy wins");
    p.pdf_native_python = None;
    drop(env);
    let _empty = PythonEnv::set("");
    let unset = super::super::env::resolve_interpreter(None, None, dirs::home_dir().as_deref());
    assert_eq!(resolved(&p).python, unset.0, "empty is unset");
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn pdf_native_env_a_relative_path_in_the_variable_is_refused_as_in_the_user_s_policy() {
    let script = repo_script().to_string_lossy().into_owned();
    let mut p = policy_with(Some(script), true);
    for relative in ["tools/python", "./python3"] {
        let _env = PythonEnv::set(relative);
        let refused = archon_policy::relative_program(PYTHON_ENV, relative.as_ref()).unwrap();
        let stopped = PdfNativeSource::from_policy(&p).expect_err(relative);
        assert!(stopped.to_string().contains(&refused), "{stopped}");
        assert!(stopped.is_missing_environment(), "it stops the run");
        // The doctor and the check before a reprocess ask the interpreter; this one is not started.
        let probe = PdfNativeSource::probe_interpreter(relative).await;
        assert_eq!(probe, Err(refused));
    }
    // A command is looked up on the PATH, and what is not used is not refused.
    let _env = PythonEnv::set("python3.12");
    assert_eq!(resolved(&p).python, "python3.12");
    let _env = PythonEnv::set("tools/python");
    p.pdf_native_python = Some("/policy/bin/python".into());
    assert_eq!(resolved(&p).python, "/policy/bin/python");
    p.use_pdf_native_extractor = false;
    p.pdf_native_python = None;
    assert!(PdfNativeSource::from_policy(&p).unwrap().is_none());
}

#[test]
fn the_platform_default_interpreter_is_python_on_windows_and_python3_elsewhere() {
    // A python.org install on Windows provides `python.exe` (and `py`), never `python3.exe`,
    // so the literal `python3` failed the spawn of every sidecar on the Windows runner.
    let want = if cfg!(windows) { "python" } else { "python3" };
    assert_eq!(default_interpreter(), want);
}

#[tokio::test]
async fn an_interpreter_that_is_not_there_is_a_missing_environment() {
    // No interpreter is the same fault as an interpreter without the packages, and
    // it would fail every document: fatal, naming the install step, never the flat-text fallback.
    let src = PdfNativeSource {
        python: "/nonexistent/bin/python3".into(),
        script: repo_script(),
        engine: archon_policy::PdfNativeEngine::Hybrid,
    };
    let err = src
        .blocks_for(Path::new("/x/a.pdf"))
        .await
        .expect_err("no interpreter");
    assert!(err.is_missing_environment(), "{err}");
    let msg = err.to_string();
    assert!(msg.contains("/nonexistent/bin/python3"), "names it: {msg}");
    assert!(
        msg.contains("pip install pymupdf"),
        "names the install step: {msg}"
    );
}

/// A folder whose `.archon/venv-native` holds an interpreter file where the platform puts it
/// (`bin/python`, or `Scripts\python.exe` on Windows); the file need not run, only be there.
fn folder_with_venv() -> (tempfile::TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let rel: &[&str] = if cfg!(windows) {
        &["Scripts", "python.exe"]
    } else {
        &["bin", "python"]
    };
    let mut py = folder.path().join(".archon").join("venv-native");
    for part in rel {
        py = py.join(part);
    }
    std::fs::create_dir_all(py.parent().unwrap()).unwrap();
    std::fs::write(&py, b"").unwrap();
    (folder, py)
}

#[test]
fn pdf_native_env_the_user_s_venv_comes_after_the_environment_and_before_the_default() {
    // With neither the policy nor ARCHON_PDF_NATIVE_PYTHON naming one, the venv the install script
    // creates in the user's archon folder is used, before the platform default.
    use super::super::env::{InterpreterSource, resolve_interpreter};
    let (home, py) = folder_with_venv();
    let got = resolve_interpreter(None, None, Some(home.path()));
    assert_eq!(
        got,
        (py.to_string_lossy().into_owned(), InterpreterSource::Venv),
        "the venv is found"
    );
    let empty = resolve_interpreter(None, Some(""), Some(home.path()));
    assert_eq!(
        empty.1,
        InterpreterSource::Venv,
        "an empty variable is unset"
    );
    let env = resolve_interpreter(None, Some("/opt/py"), Some(home.path()));
    assert_eq!(env, ("/opt/py".into(), InterpreterSource::Environment));
    let pol = resolve_interpreter(Some("/pol/py"), Some("/opt/py"), Some(home.path()));
    assert_eq!(pol, ("/pol/py".into(), InterpreterSource::Policy));
}

#[test]
fn pdf_native_env_a_venv_of_the_workspace_is_named_and_never_the_interpreter() {
    use super::super::env::{workspace_venv, workspace_venv_text};
    let (ws, py) = folder_with_venv();
    let (home, _) = folder_with_venv();
    let venv = ws.path().join(".archon").join("venv-native");
    for home in [None, Some(home.path())] {
        assert_eq!(workspace_venv(ws.path(), home), Some(venv.clone()));
    }
    let said = workspace_venv_text(&venv);
    for part in [
        venv.to_str().unwrap(),
        py.to_str().unwrap(),
        PdfNativeSource::venv().to_str().unwrap(),
        "is not used",
        "--with-pdf-native",
        "-WithPdfNative",
        "your own policy",
        PYTHON_ENV,
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // Started in the home folder, the venv of the workspace is the user's own.
    let by_detour = home.path().join(".");
    assert_eq!(workspace_venv(&by_detour, Some(home.path())), None);
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(workspace_venv(empty.path(), Some(home.path())), None);
}

#[test]
fn pdf_native_env_without_a_venv_interpreter_the_platform_default_is_used() {
    // A home folder with no venv, or a venv directory without its interpreter (a half-finished
    // install), falls to the platform default; a missing package there still fails loudly at
    // the sidecar (exit 4) with the install step named.
    use super::super::env::{InterpreterSource, resolve_interpreter};
    let home = tempfile::tempdir().unwrap();
    let want = (
        default_interpreter().to_string(),
        InterpreterSource::PlatformDefault,
    );
    assert_eq!(resolve_interpreter(None, None, Some(home.path())), want);
    std::fs::create_dir_all(home.path().join(".archon").join("venv-native").join("bin")).unwrap();
    assert_eq!(resolve_interpreter(None, None, Some(home.path())), want);
    assert_eq!(resolve_interpreter(None, None, None), want, "no home");
}

#[test]
fn pdf_native_env_the_missing_environment_error_names_the_install_step_and_the_package() {
    // The error names the interpreter, what is missing (the sidecar's own words,
    // here a module) and the install step that provisions the venv, plus the doctor.
    let err = super::super::env::missing_environment(
        archon_policy::PdfNativeEngine::Hybrid,
        "/opt/py/bin/python",
        "pymupdf.layout (not importable by /opt/py/bin/python)",
    );
    assert!(err.is_missing_environment(), "{err}");
    let msg = err.to_string();
    for want in [
        "/opt/py/bin/python",
        "pymupdf.layout",
        "pymupdf-layout",
        "scripts/install-system-deps.sh --with-pdf-native",
        "install-system-deps.ps1 -WithPdfNative",
        "archon docs doctor",
        "archon docs reprocess",
        "for the hybrid engine",
        "the default, pdf_native_engine = \"tsv\"",
    ] {
        assert!(msg.contains(want), "names {want}: {msg}");
    }
    // A plain re-ingest processes a Failed document again in place; the message used to say it
    // skips it as a duplicate.
    assert!(!msg.contains("skips it as a duplicate"), "{msg}");
    assert!(
        msg.contains("ingesting the file or URL again processes it"),
        "{msg}"
    );
}

#[test]
fn pdf_native_env_the_default_engine_s_error_asks_for_poppler_and_python_only() {
    // Someone on the default engine lacks poppler or a Python 3: the step for them installs
    // these, and the message sends nobody to the packages of the engine they did not ask for.
    let err = super::super::env::missing_environment(
        archon_policy::PdfNativeEngine::Tsv,
        "python3",
        "pdftotext (not on PATH; it comes with poppler-utils)",
    );
    assert!(err.is_missing_environment(), "{err}");
    let msg = err.to_string();
    for want in [
        "for the tsv engine (pdftotext",
        "`scripts/install-system-deps.sh` (on Windows `scripts\\install-system-deps.ps1`)",
        "poppler-utils",
        "Python 3",
        "archon docs doctor",
    ] {
        assert!(msg.contains(want), "names {want}: {msg}");
    }
    for other in ["pymupdf", "--with-pdf-native", "-WithPdfNative", "venv"] {
        assert!(!msg.contains(other), "does not name {other}: {msg}");
    }
}

#[tokio::test]
async fn pdf_native_env_a_missing_venv_interpreter_fails_loudly_with_one_message_shape() {
    // Run on the Windows job too: the venv interpreter where this platform puts it
    // (`Scripts\python.exe` on Windows, `bin/python` elsewhere), named but not there, is the fatal
    // missing-environment error naming the path and both platforms' install steps; the message
    // differs between the platforms only in the interpreter's path.
    use super::super::env::{missing_environment, venv_python};
    let ws = tempfile::tempdir().unwrap();
    let python = venv_python(ws.path()).to_string_lossy().into_owned();
    let src = PdfNativeSource {
        python: python.clone(),
        script: repo_script(),
        engine: archon_policy::PdfNativeEngine::Hybrid,
    };
    let err = src
        .blocks_for(Path::new("a.pdf"))
        .await
        .expect_err("no interpreter");
    assert!(err.is_missing_environment(), "{err}");
    let msg = err.to_string();
    for want in [
        python.as_str(),
        "scripts/install-system-deps.sh --with-pdf-native",
        "scripts\\install-system-deps.ps1 -WithPdfNative",
        "archon docs doctor",
    ] {
        assert!(msg.contains(want), "names {want}: {msg}");
    }
    let shape = |py: &str| {
        let engine = archon_policy::PdfNativeEngine::Hybrid;
        missing_environment(engine, py, "pymupdf (not importable)")
            .to_string()
            .replace(py, "<python>")
    };
    assert_eq!(
        shape(r"C:\ws\.archon\venv-native\Scripts\python.exe"),
        shape("/ws/.archon/venv-native/bin/python")
    );
}

/// `ARCHON_EQUATIONS_DIR` set for one test and put back as it was on drop, like [`PythonEnv`].
struct EquationsEnv(Option<std::ffi::OsString>);
impl EquationsEnv {
    fn set(value: Option<&std::ffi::OsStr>) -> Self {
        let before = std::env::var_os(EQUATIONS_DIR_ENV);
        match value {
            Some(v) => unsafe { std::env::set_var(EQUATIONS_DIR_ENV, v) },
            None => unsafe { std::env::remove_var(EQUATIONS_DIR_ENV) },
        }
        EquationsEnv(before)
    }
}
impl Drop for EquationsEnv {
    fn drop(&mut self) {
        match self.0.take() {
            Some(before) => unsafe { std::env::set_var(EQUATIONS_DIR_ENV, before) },
            None => unsafe { std::env::remove_var(EQUATIONS_DIR_ENV) },
        }
    }
}

#[test]
#[serial_test::serial(docs_global_state)]
fn pdf_native_env_equations_dir_unset_or_empty_changes_nothing_and_a_folder_is_taken() {
    // ARCHON_EQUATIONS_DIR is experimental; unset (or empty, which the sidecar reads
    // as unset) the source is built as before, and a folder that is there is accepted.
    let pdf = policy_with(Some(repo_script().to_string_lossy().into_owned()), true);
    let without = {
        let _env = EquationsEnv::set(None);
        resolved(&pdf)
    };
    let empty = {
        let _env = EquationsEnv::set(Some("".as_ref()));
        resolved(&pdf)
    };
    assert_eq!(
        empty.command_args(Path::new("a.pdf")),
        without.command_args(Path::new("a.pdf"))
    );
    let dir = tempfile::tempdir().unwrap();
    let _env = EquationsEnv::set(Some(dir.path().as_os_str()));
    assert_eq!(resolved(&pdf).python(), without.python());
}

#[test]
#[serial_test::serial(docs_global_state)]
fn pdf_native_env_equations_dir_naming_no_folder_is_an_error_that_names_it() {
    // Set to a folder that is not there, every document's equations would be left out
    // with one stderr line each; the source refuses to start instead, naming the variable and the
    // path. A file where the folder should be is refused the same way.
    let mut pdf = policy_with(Some(repo_script().to_string_lossy().into_owned()), true);
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-equations");
    let file = dir.path().join("a-file.json");
    std::fs::write(&file, "{}").unwrap();
    for named in [&missing, &file] {
        let _env = EquationsEnv::set(Some(named.as_os_str()));
        let err = PdfNativeSource::from_policy(&pdf)
            .expect_err("an equations folder that is not there must be refused");
        let msg = err.to_string();
        assert!(msg.contains(EQUATIONS_DIR_ENV), "names the variable: {msg}");
        assert!(
            msg.contains(&named.display().to_string()),
            "names the path: {msg}"
        );
        assert!(
            !err.is_missing_environment(),
            "not the install-step error: {msg}"
        );
    }
    // With the extractor off nothing reads the variable, and nothing is refused.
    let _env = EquationsEnv::set(Some(missing.as_os_str()));
    pdf.use_pdf_native_extractor = false;
    assert!(PdfNativeSource::from_policy(&pdf).unwrap().is_none());
}
