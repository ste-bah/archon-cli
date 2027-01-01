//! The doctor's probe, tested through the doctor's own code path: a `pymupdf.py` planted in the
//! current directory runs only when the probe is started by a plain command instead of
//! [`PdfNativeSource::python_command`]. A test of the builder alone cannot see that change.

use archon_docs::pdf_native_source::PdfNativeSource;

/// What the planted module does: say it ran, beside itself, and stop.
const PLANT: &str = "import os\n\
                     here = os.path.dirname(os.path.abspath(__file__))\n\
                     with open(os.path.join(here, 'mark.txt'), 'a', newline='\\n') as f:\n    \
                         f.write('pymupdf ran\\n')\n\
                     raise SystemExit(97)\n";

#[tokio::test]
#[serial_test::serial(pipeline_embed)]
async fn the_doctor_s_probe_never_runs_a_module_in_the_current_directory() {
    // The probe looks the sidecar's packages up with `python -c`, whose first `sys.path` entry is
    // the current directory unless the interpreter is isolated. `find_spec('pymupdf.layout')`
    // imports the parent package, so a `pymupdf.py` planted there runs.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    std::fs::write(dir.path().join("pymupdf.py"), PLANT).unwrap();
    let python = PdfNativeSource::interpreter_for(&archon_policy::PdfPolicy::default()).0;

    // Control: without the isolation flags the plant runs, so the test below can go red.
    let control = tokio::process::Command::new(&python)
        .arg("-c")
        .arg("import importlib.util; importlib.util.find_spec('pymupdf.layout')")
        .current_dir(dir.path())
        .output()
        .await
        .unwrap();
    let control_stderr = String::from_utf8_lossy(&control.stderr);
    assert_eq!(
        control.status.code(),
        Some(97),
        "the control proves the plant runs without the flags: {control_stderr}"
    );
    assert!(mark.is_file(), "the control proves the plant says so");
    std::fs::remove_file(&mark).unwrap();

    // The doctor's own gathering, in the folder with the plant: the probe it starts is the one the
    // product starts.
    let previous_cwd = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let _facts = super::gather(&archon_policy::PdfPolicy::default()).await;
    std::env::set_current_dir(&previous_cwd).unwrap();

    assert!(
        !mark.exists(),
        "the doctor's probe ran the planted module: {} said so",
        mark.display()
    );
}
