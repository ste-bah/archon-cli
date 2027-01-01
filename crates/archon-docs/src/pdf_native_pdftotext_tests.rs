//! Which `pdftotext` the PDF reader starts: the one that archon found, by its full path, and never
//! one that lies in the folder archon was started in.

use std::path::{Path, PathBuf};

use super::super::PdfNativeSource;
use crate::tool_path::{PDFTOTEXT_ENV, command_path};

/// The exit code of libtest for options it does not know, and so of the planted program.
const PLANTED_EXIT: i32 = 101;

fn source(python: String) -> PdfNativeSource {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/archon_pdf_native_sidecar.py");
    PdfNativeSource {
        python,
        script,
        engine: archon_policy::PdfNativeEngine::Tsv,
    }
}

/// The interpreter by its full path, so that a run can have another `PATH`.
fn python() -> String {
    let (named, _) = PdfNativeSource::interpreter_for(&archon_policy::PdfPolicy::default());
    let out = std::process::Command::new(named)
        .args(["-c", "import sys; print(sys.executable)"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Puts a program named `pdftotext` (`pdftotext.exe` on Windows) into `folder`. It is this test
/// binary under another name, the one program that every system has here; pdftotext's options mean
/// nothing to it, so it ends with [`PLANTED_EXIT`].
fn plant(folder: &Path) -> PathBuf {
    let planted = folder.join(format!("pdftotext{}", std::env::consts::EXE_SUFFIX));
    let this = std::env::current_exe().unwrap();
    if std::fs::hard_link(&this, &planted).is_err() {
        std::fs::copy(&this, &planted).unwrap();
    }
    planted
}

fn test_pdf(folder: &Path) -> PathBuf {
    let pdf = folder.join("a.pdf");
    std::fs::write(&pdf, super::super::check::test_pdf()).unwrap();
    pdf
}

/// Whether the `pdftotext` that archon finds here is one the reader cannot use: xpdf's has the same
/// name and no `-tsv` option (`archon_test_support::pdf_test_gate`).
fn host_has_another_pdftotext() -> bool {
    command_path("pdftotext", PDFTOTEXT_ENV)
        .is_ok_and(|found| archon_test_support::pdf_test_gate::missing_pdftotext(found).is_some())
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn pdf_native_a_pdftotext_in_the_working_directory_is_never_run() {
    let project = tempfile::tempdir().unwrap();
    plant(project.path());
    let pdf = test_pdf(project.path());
    // Windows looks for a bare name in the working directory before the PATH. Elsewhere a `.` on
    // the PATH does the same, so the planted program is in reach on every system.
    let in_the_project = |cmd: &mut tokio::process::Command| {
        cmd.current_dir(project.path()).env("PATH", ".");
    };
    let python = python();

    let mut by_name = PdfNativeSource::python_command(&python).unwrap();
    by_name.args([
        "-c",
        "import subprocess, sys; sys.exit(subprocess.run(['pdftotext', '-tsv']).returncode)",
    ]);
    in_the_project(&mut by_name);
    let control = by_name.output().await.unwrap();
    assert_eq!(control.status.code(), Some(PLANTED_EXIT), "{control:?}");

    let source = source(python);
    let mut cmd = source.sidecar_command(source.run_args(&pdf)).unwrap();
    in_the_project(&mut cmd);
    let out = cmd.output().await.unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let planted_ran = said.contains(&format!("pdftotext -tsv exited {PLANTED_EXIT}"));
    assert!(!planted_ran, "{}: {said}", out.status);
    if host_has_another_pdftotext() {
        // That one ran, by its full path, and refused the option.
        assert_eq!(out.status.code(), Some(3), "{said}");
        assert!(said.contains("pdftotext -tsv exited"), "{said}");
        return;
    }
    // Read by the pdftotext of this host, or a missing dependency where the host has none.
    assert!(
        matches!(out.status.code(), Some(0 | 4)),
        "{}: {said}",
        out.status
    );
}

/// [`PDFTOTEXT_ENV`] set for one test and put back as it was on drop.
struct Named(Option<std::ffi::OsString>);
impl Named {
    fn set(value: &Path) -> Self {
        let before = std::env::var_os(PDFTOTEXT_ENV);
        unsafe { std::env::set_var(PDFTOTEXT_ENV, value) };
        Named(before)
    }
}
impl Drop for Named {
    fn drop(&mut self) {
        match self.0.take() {
            Some(before) => unsafe { std::env::set_var(PDFTOTEXT_ENV, before) },
            None => unsafe { std::env::remove_var(PDFTOTEXT_ENV) },
        }
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn pdf_native_the_reader_starts_the_pdftotext_that_archon_found() {
    // A folder with a blank and with letters that are not ASCII.
    let dir = tempfile::tempdir().unwrap();
    let tools = dir.path().join("my t\u{f6}\u{f6}ls \u{6587}");
    std::fs::create_dir(&tools).unwrap();
    let program = plant(&tools);
    let _named = Named::set(&program);
    let pdf = test_pdf(dir.path());

    let source = source(python());
    let mut cmd = source.sidecar_command(source.run_args(&pdf)).unwrap();
    let handed = cmd
        .as_std()
        .get_envs()
        .find(|(name, _)| *name == PDFTOTEXT_ENV)
        .and_then(|(_, value)| value)
        .map(PathBuf::from);
    assert_eq!(handed, Some(program), "what archon hands over");

    let out = cmd.output().await.unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let exit = format!("pdftotext -tsv exited {PLANTED_EXIT}");
    assert!(said.contains(&exit), "the named program ran: {said}");
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn pdf_native_the_reader_refuses_a_pdftotext_named_by_a_relative_path_as_archon_does() {
    let _named = Named::set(&Path::new("tools").join("pdftotext"));
    let source = source(python());
    let mut cmd = source
        .sidecar_command(source.run_args(Path::new("a.pdf")))
        .unwrap();
    let out = cmd.output().await.unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(4), "{said}");
    let refused = archon_policy::relative_program(PDFTOTEXT_ENV, "tools/pdftotext".as_ref());
    assert!(said.contains(&refused.unwrap()), "{said}");
}
