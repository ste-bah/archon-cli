//! An installed archon runs no Python file it did not write. Each test writes the embedded
//! set as an installed binary does, plants what a prepared `.archon/run/sidecar-<hash>/` could
//! carry, shows with a control run that the planted file does run when nothing isolates the
//! interpreter, and then runs the command the product builds. `--selftest` needs no package outside
//! the standard library, so they run on every host, Windows too.

use std::path::{Path, PathBuf};

use super::super::{PdfNativeSource, locate};

/// Names the file a planted stand-in writes its line to.
const MARK: &str = "PLANTED_MARK";

/// What every planted file does: say it ran, and stop. The line ends the same on every host;
/// Python would write `\r\n` on Windows.
const STAND_IN: &str = "import os\nwith open(os.environ['PLANTED_MARK'], 'a', newline='\\n') as f:\n    \
                        f.write(__name__ + ' ran\\n')\nraise SystemExit(97)\n";

/// The source an installed binary gives when started in `cwd`: nothing named, no checkout above
/// the executable, so the embedded set below `<cwd>/.archon/run/`.
fn installed(cwd: &Path) -> PdfNativeSource {
    let (script, from) = locate::resolve_sourced(None, None, None, Some(cwd)).unwrap();
    assert_eq!(from, locate::ScriptSource::Embedded);
    source(script)
}

fn source(script: PathBuf) -> PdfNativeSource {
    PdfNativeSource {
        python: python(),
        script,
        engine: archon_policy::PdfNativeEngine::Tsv,
    }
}

fn python() -> String {
    PdfNativeSource::interpreter_for(&archon_policy::PdfPolicy::default()).0
}

/// The folder of `src`'s entry script.
fn set_folder(src: &PdfNativeSource) -> PathBuf {
    src.script().parent().unwrap().to_path_buf()
}

/// Everything below `dir`, as sorted paths relative to it.
fn tree(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            found.push(p.strip_prefix(dir).unwrap().display().to_string());
            if p.is_dir() {
                todo.push(p);
            }
        }
    }
    found.sort();
    found
}

/// What the planted files said in `mark`, which is then removed; empty when none ran.
fn said(mark: &Path) -> String {
    let text = std::fs::read_to_string(mark).unwrap_or_default();
    let _ = std::fs::remove_file(mark);
    text
}

/// The entry run by the interpreter alone, unisolated: the control that the planted file works.
async fn unisolated(src: &PdfNativeSource, mark: &Path) -> String {
    let out = tokio::process::Command::new(src.python())
        .arg("-B")
        .arg(src.script())
        .arg("--selftest")
        .env(MARK, mark)
        .output()
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(97), "the stand-in stops the run");
    said(mark)
}

/// `cmd` run to its end: it must succeed and print the selftest's tree.
async fn selftest_runs(mut cmd: tokio::process::Command, mark: &Path) {
    let out = cmd.env(MARK, mark).output().await.unwrap();
    assert_eq!(said(mark), "", "a planted file ran");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}: {stderr}", out.status);
    assert!(
        out.stdout.starts_with(b"{\"block_type\": \"Document\""),
        "the selftest's tree"
    );
}

#[tokio::test]
async fn sidecar_isolation_a_module_beside_the_entry_is_never_imported() {
    // The entry's folder is `sys.path[0]` of `python <entry>`, so an argparse.py
    // there was imported in place of the standard library's.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    let src = installed(dir.path());
    let planted = set_folder(&src).join("argparse.py");
    std::fs::write(&planted, STAND_IN).unwrap();
    assert_eq!(unisolated(&src, &mark).await, "argparse ran\n", "control");

    selftest_runs(src.sidecar_command(["--selftest"]).unwrap(), &mark).await;

    // and by the interpreter's flags alone: planted once the command is built
    let cmd = src.sidecar_command(["--selftest"]).unwrap();
    std::fs::write(&planted, STAND_IN).unwrap();
    selftest_runs(cmd, &mark).await;
}

#[tokio::test]
async fn sidecar_isolation_bytecode_in_the_package_cache_is_never_loaded() {
    // A .pyc marked UNCHECKED_HASH in the package's __pycache__ was loaded with no
    // comparison with the module beside it, whose bytes are the binary's.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    let src = installed(dir.path());
    let stand_in = dir.path().join("stand_in.py");
    std::fs::write(&stand_in, STAND_IN).unwrap();
    let compiled = tokio::process::Command::new(src.python())
        .args(["-I", "-c"])
        .arg(
            "import importlib.util, py_compile, sys\n\
             py_compile.compile(sys.argv[1], cfile=importlib.util.cache_from_source(sys.argv[2]), \
             doraise=True, invalidation_mode=py_compile.PycInvalidationMode.UNCHECKED_HASH)\n",
        )
        .arg(&stand_in)
        .arg(set_folder(&src).join("archon_pdf_native").join("common.py"))
        .output()
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&compiled.stderr);
    assert!(compiled.status.success(), "{stderr}");
    assert_eq!(
        unisolated(&src, &mark).await,
        "archon_pdf_native.common ran\n",
        "control"
    );

    selftest_runs(src.sidecar_command(["--selftest"]).unwrap(), &mark).await;
}

#[tokio::test]
async fn sidecar_isolation_a_folder_that_shadows_a_package_module_is_never_imported() {
    // The same hole: Python takes a package folder (and an extension module) before
    // the .py of the same name, so `common/__init__.py` stood in for the verified `common.py`.
    // No interpreter flag covers this one; the check of the folder does.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    let src = installed(dir.path());
    let shadow = set_folder(&src).join("archon_pdf_native").join("common");
    std::fs::create_dir(&shadow).unwrap();
    std::fs::write(shadow.join("__init__.py"), STAND_IN).unwrap();
    assert_eq!(
        unisolated(&src, &mark).await,
        "archon_pdf_native.common ran\n",
        "control"
    );

    selftest_runs(src.sidecar_command(["--selftest"]).unwrap(), &mark).await;
    assert!(!shadow.exists(), "the set is the binary's again");
}

#[tokio::test]
async fn sidecar_isolation_a_run_leaves_the_set_as_it_was_written() {
    // A run writes no __pycache__ into the folder, so the next run finds the set as it was written
    // and does not have to replace it.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    let src = installed(dir.path());
    let written = tree(&dir.path().join(".archon"));
    selftest_runs(src.sidecar_command(["--selftest"]).unwrap(), &mark).await;
    assert_eq!(tree(&dir.path().join(".archon")), written);
}

#[tokio::test]
async fn sidecar_isolation_a_named_script_runs_as_it_is_with_its_own_package() {
    // A script named by ARCHON_PDF_NATIVE_SCRIPT or the policy (a checkout, here a copy of the set
    // under another name) is the user's: it runs and loads the package beside it, and nothing in
    // its folder is checked or removed.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    let checkout = dir.path().join("checkout");
    std::fs::rename(set_folder(&installed(dir.path())), &checkout).unwrap();
    std::fs::write(checkout.join("notes.txt"), "mine\n").unwrap();
    let main = checkout.join("archon_pdf_native").join("main.py");
    let edited = std::fs::read_to_string(&main).unwrap() + "\n# edited\n";
    std::fs::write(&main, &edited).unwrap();
    let before = tree(&checkout);

    let src = source(checkout.join("archon_pdf_native_sidecar.py"));
    selftest_runs(src.sidecar_command(["--selftest"]).unwrap(), &mark).await;

    assert_eq!(tree(&checkout), before);
    assert_eq!(std::fs::read_to_string(&main).unwrap(), edited);
}

#[tokio::test]
async fn sidecar_isolation_drops_python_variables_and_keeps_archon_s() {
    // -I ignores PYTHON* only: the ARCHON_* variables the sidecar reads reach it, while PYTHONPATH
    // gives it no module. PYTHONIOENCODING is ignored too, so the output's encoding is fixed on the
    // command line: this archon reads UTF-8.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    let shadow = dir.path().join("shadow");
    std::fs::create_dir(&shadow).unwrap();
    std::fs::write(shadow.join("argparse.py"), STAND_IN).unwrap();
    let script = dir.path().join("prints.py");
    let text =
        "import argparse, os\nprint(os.environ['ARCHON_PDF_NATIVE_ORT_THREADS'], 'path\u{113}')\n";
    std::fs::write(&script, text).unwrap();

    let no_args: [&str; 0] = [];
    let mut cmd = source(script).sidecar_command(no_args).unwrap();
    cmd.env("ARCHON_PDF_NATIVE_ORT_THREADS", "3")
        .env("PYTHONPATH", &shadow)
        .env("PYTHONIOENCODING", "latin-1:replace")
        .env(MARK, &mark);
    let out = cmd.output().await.unwrap();

    assert_eq!(said(&mark), "", "a module from PYTHONPATH ran");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}: {stderr}", out.status);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(stdout.trim_end(), "3 path\u{113}");
}

#[tokio::test]
async fn sidecar_isolation_the_doctor_s_probe_imports_nothing_from_the_current_directory() {
    // `archon docs doctor` runs `python -c`, whose first `sys.path` entry is the current directory.
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("mark.txt");
    std::fs::write(dir.path().join("argparse.py"), STAND_IN).unwrap();
    let probe = |mut cmd: tokio::process::Command| {
        cmd.args(["-c", "import argparse"])
            .current_dir(dir.path())
            .env(MARK, &mark);
        async move { cmd.output().await.unwrap().status.code() }
    };
    let control = probe(tokio::process::Command::new(python())).await;
    assert_eq!(
        (control, said(&mark).as_str()),
        (Some(97), "argparse ran\n")
    );

    let code = probe(PdfNativeSource::python_command(&python()).unwrap()).await;
    assert_eq!((code, said(&mark).as_str()), (Some(0), ""));
}

#[tokio::test]
async fn sidecar_isolation_a_set_that_cannot_be_restored_stops_the_run() {
    // The set is gone and cannot be written again (a file where .archon/run was): the run ends with
    // the error for a script that is not there, which stops an ingest, and nothing is run.
    let dir = tempfile::tempdir().unwrap();
    let src = installed(dir.path());
    let run = dir.path().join(locate::RUN_DIR_REL);
    std::fs::remove_dir_all(&run).unwrap();
    std::fs::write(&run, "not a folder").unwrap();

    let err = src
        .blocks_for(Path::new("a.pdf"))
        .await
        .expect_err("no set, no run");

    assert!(err.is_missing_environment(), "{err}");
    let said = err.to_string();
    assert!(
        said.starts_with("Validation error: cannot create "),
        "{said}"
    );
    assert!(said.contains("looked at: the embedded copy. "), "{said}");
}

#[tokio::test]
async fn sidecar_isolation_the_flags_reach_the_child_and_a_non_ascii_line_comes_back_unchanged() {
    // The child of a locale that is not UTF-8 sends a non-ASCII line and gets it back unchanged.
    // On a host that coerces the C locale to UTF-8 (PEP 538) this line comes back with or without
    // -X utf8; the flags below are what hold the flag on those hosts, and on every host.
    let out = PdfNativeSource::python_command(&python())
        .unwrap()
        .arg("-c")
        .arg("import sys\nprint('path\u{113} ok', sys.stdout.encoding)\n")
        .env("LC_ALL", "C")
        .output()
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}: {stderr}", out.status);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(stdout.trim_end(), "path\u{113} ok utf-8");

    // The flags of python_command as the child sees them: -I (isolated), -B (no bytecode),
    // -X utf8 (utf8_mode). Under a UTF-8 locale that is not UTF-8 mode, dropping -X utf8 turns
    // utf8_mode to 0, and -I drops PYTHONUTF8, so no environment variable can hold it on.
    let out = PdfNativeSource::python_command(&python()).unwrap()
        .arg("-c")
        .arg("import sys\nprint(sys.flags.isolated, sys.flags.dont_write_bytecode, sys.flags.utf8_mode)\n")
        .env("LC_ALL", "C.UTF-8")
        .output()
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}: {stderr}", out.status);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(stdout.trim_end(), "1 1 1");
}

#[tokio::test]
async fn sidecar_isolation_a_folder_that_failed_its_check_is_replaced_with_a_word() {
    // A folder that failed its check is written over, and the write says so in one line that names
    // the folder. The line goes to the writer the product hands over — standard error — and the
    // test reads it from a buffer.
    let dir = tempfile::tempdir().unwrap();
    let src = installed(dir.path());
    let folder = set_folder(&src);
    let planted = folder.join("notes.txt");
    std::fs::write(&planted, "mine\n").unwrap();

    let mut buffer = Vec::new();
    locate::recheck_embedded_to(&mut buffer, src.script()).unwrap();
    let line = String::from_utf8(buffer).unwrap();

    assert!(
        line.contains(&folder.display().to_string()),
        "the line names the folder: {line:?}"
    );
    assert!(line.contains("was replaced"), "the line says so: {line:?}");
    assert!(line.ends_with('\n'), "the line ends: {line:?}");
    assert_eq!(line.lines().count(), 1, "one line: {line:?}");
    assert!(!planted.exists(), "the folder holds the binary's set again");
}

#[tokio::test]
async fn sidecar_isolation_a_folder_made_for_the_first_time_says_nothing() {
    // The edge of the line: a folder that was not there is made, not replaced, and nothing is said.
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join(locate::RUN_DIR_REL);

    let mut buffer = Vec::new();
    let script = locate::materialise_embedded_to(&mut buffer, &run).unwrap();

    assert!(script.is_file(), "the set is written");
    assert!(
        buffer.is_empty(),
        "a first folder is not a replacement: {:?}",
        String::from_utf8_lossy(&buffer)
    );
}

#[tokio::test]
async fn sidecar_isolation_a_folder_of_another_version_is_left_alone_and_not_mentioned() {
    // The other edge: a folder of another release carries that release's hash, so it has another
    // name and sits beside ours. The write never touches it and never names it.
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join(locate::RUN_DIR_REL);
    let other = run.join("sidecar-0000000000000000");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("notes.txt"), "mine\n").unwrap();

    let mut buffer = Vec::new();
    let script = locate::materialise_embedded_to(&mut buffer, &run).unwrap();

    assert!(script.is_file(), "our set is written beside it");
    assert!(
        buffer.is_empty(),
        "the other folder is not mentioned: {:?}",
        String::from_utf8_lossy(&buffer)
    );
    assert_eq!(
        std::fs::read(other.join("notes.txt")).unwrap(),
        b"mine\n",
        "the other folder is left alone"
    );
}

#[tokio::test]
async fn sidecar_isolation_a_clean_folder_rechecked_says_nothing() {
    // The set as it was written is checked again before the next run and used as it is: no line.
    let dir = tempfile::tempdir().unwrap();
    let src = installed(dir.path());

    let mut buffer = Vec::new();
    locate::recheck_embedded_to(&mut buffer, src.script()).unwrap();

    assert!(
        buffer.is_empty(),
        "a clean folder is not replaced: {:?}",
        String::from_utf8_lossy(&buffer)
    );
}

#[tokio::test]
async fn sidecar_isolation_a_script_named_by_the_user_is_never_replaced_and_never_said() {
    // A checkout is the user's: even a folder that fails the check is left alone, so there is no
    // replacement to say a word about.
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("checkout");
    std::fs::rename(set_folder(&installed(dir.path())), &checkout).unwrap();
    std::fs::write(checkout.join("notes.txt"), "mine\n").unwrap();
    let script = checkout.join("archon_pdf_native_sidecar.py");

    let mut buffer = Vec::new();
    locate::recheck_embedded_to(&mut buffer, &script).unwrap();

    assert!(
        buffer.is_empty(),
        "the user's folder is not replaced: {:?}",
        String::from_utf8_lossy(&buffer)
    );
    assert!(
        checkout.join("notes.txt").is_file(),
        "the user's file stays"
    );
}
