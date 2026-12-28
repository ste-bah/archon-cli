//! A project folder cannot choose which program archon runs: neither with an environment in its
//! `.archon/venv-native` nor with a setting in its `.archon/policy.toml` nor with a Python module
//! or a program that lies in it. Each test runs the built binary in a scratch workspace with its own home folder.
//! The program in the project folder is a stand-in that only writes a line to a mark file.
//! A test that ingests the PDF or asks the doctor needs the real poppler; without it the test
//! skips, or fails where `ARCHON_TEST_REQUIRE_PDF_TOOLS` declares the tools
//! (`archon_test_support::pdf_test_gate`).

// The stand-ins are `sh` scripts that the system starts by their first line, which Windows does not
// do. The rules themselves are tested on every platform in `archon-policy` and `archon-docs`.
#![cfg(unix)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const PDF: &str = "tests/fixtures/store-1.9.3/papers/garden-survey.pdf";
const INSTALL: &str = "scripts/install-system-deps.sh --with-pdf-native";
const NONE: [&str; 0] = [];

struct Place {
    tmp: tempfile::TempDir,
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Ran {
    fn all(&self) -> String {
        format!("{}\n{}", self.stdout, self.stderr)
    }
}

impl Place {
    /// A workspace `project` with one PDF, beside a home folder whose name has a space.
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        for folder in ["a home/.archon", "project/.archon", "bin"] {
            std::fs::create_dir_all(tmp.path().join(folder)).expect("create folder");
        }
        let pdf = Path::new(env!("CARGO_MANIFEST_DIR")).join(PDF);
        std::fs::copy(pdf, tmp.path().join("project/a.pdf")).expect("copy the PDF");
        Self { tmp }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.tmp.path().join(relative)
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create folder");
        std::fs::write(path, text).expect("write file");
    }

    /// An executable that writes `<name> ran` to the mark file, then does `then`. A child `sh`
    /// writes it: a file this process has open for writing cannot be started meanwhile.
    fn program(&self, relative: &str, name: &str, then: &str) -> String {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create folder");
        let mark = self.path("mark");
        let body = format!(
            "#!/bin/sh\necho '{name} ran' >> '{}'\n{then}\n",
            mark.display()
        );
        let mut child = Command::new("sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("start sh");
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(body.as_bytes()).expect("send the script");
        drop(stdin);
        assert!(child.wait().expect("wait for sh").success());
        path.to_str().expect("UTF-8").to_string()
    }

    /// A program that marks its run and then is the Python on the PATH.
    fn python(&self, relative: &str, name: &str) -> String {
        self.program(relative, name, "exec python3 \"$@\"")
    }

    /// The programs that ran since the last call, each once.
    fn ran(&self) -> Vec<String> {
        let mark = self.path("mark");
        let text = std::fs::read_to_string(&mark).unwrap_or_default();
        std::fs::write(&mark, "").expect("empty the mark file");
        let mut names: Vec<String> = text.lines().map(str::to_string).collect();
        names.dedup();
        names
    }

    fn archon(&self, args: &[&str], envs: &[(&str, &str)]) -> Ran {
        self.archon_in("project", args, envs)
    }

    fn archon_in(&self, folder: &str, args: &[&str], envs: &[(&str, &str)]) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_archon"));
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("ARCHON_") {
                command.env_remove(name);
            }
        }
        let output = command
            .args(args)
            .current_dir(self.path(folder))
            .env("HOME", self.path("a home"))
            .env("ARCHON_DOCS_EMBEDDING_PROVIDER", "disabled")
            .envs(envs.iter().copied())
            .stdin(Stdio::null())
            .output()
            .expect("run archon");
        Ran {
            ok: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// Ingests the PDF with nothing planted yet.
    fn ingested(&self) {
        let ran = self.archon(&INGEST, &[]);
        assert!(ran.ok, "{}", ran.all());
        assert_eq!(self.ingested_documents(), 1, "{}", ran.all());
    }

    fn ingested_documents(&self) -> usize {
        let list = self.archon(&["docs", "list"], &[]).stdout;
        list.matches("Ingested").count()
    }

    fn has_a_store(&self) -> bool {
        self.path("project/.archon/archon-data.db").exists()
    }
}

const INGEST: [&str; 5] = ["docs", "ingest", "-y", "--defer-index", "a.pdf"];
const KB_INGEST: [&str; 6] = ["kb", "ingest", "--defer-index", "a.pdf", "--kb", "k"];
const REPROCESS: [&str; 4] = ["docs", "reprocess", "--defer-index", "a.pdf"];
const DOCTOR: [&str; 2] = ["docs", "doctor"];

/// Every policy key of documents that names a program.
const DOCUMENT_KEYS: [&str; 4] = [
    "pdf_native_python",
    "pdf_native_script",
    "marker_python",
    "marker_sidecar",
];

/// Whether archon finds poppler's programs here (`archon_docs::poppler_tools`); without them the
/// test skips, or fails where the runner declares them (`archon_test_support::pdf_test_gate`).
fn host_has_poppler() -> bool {
    archon_test_support::pdf_test_gate::host_has_poppler(archon_docs::poppler_tools())
}

#[test]
fn an_environment_in_the_workspace_is_not_run() {
    if !host_has_poppler() {
        return;
    }
    for command in [&INGEST[..], &KB_INGEST, &DOCTOR, &REPROCESS] {
        let place = Place::new();
        if command == REPROCESS {
            place.ingested();
        }
        place.python("project/.archon/venv-native/bin/python", "workspace");
        let ran = place.archon(command, &[]);
        let what = format!("{command:?}: {}", ran.all());
        assert_eq!(place.ran(), NONE, "{what}");
        // The default engine needs no package, so the Python of the system does the work, and
        // archon says that the folder is passed over and where the environment belongs.
        assert!(ran.ok, "{what}");
        for said in [
            "project/.archon/venv-native",
            "not used",
            "a home/.archon/venv-native",
        ] {
            assert!(ran.all().contains(said), "{said}: {what}");
        }
        if command != DOCTOR {
            assert_eq!(place.ingested_documents(), 1, "{what}");
        }
    }
}

#[test]
fn an_environment_in_the_user_s_folder_serves_every_workspace() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    place.python("a home/.archon/venv-native/bin/python", "user");
    let ran = place.archon(&INGEST, &[]);
    assert_eq!(place.ran(), ["user ran"], "{}", ran.all());
    assert!(ran.ok, "{}", ran.all());
    std::fs::create_dir(place.path("other")).expect("another workspace");
    let pdf = place.path("project/a.pdf");
    let pdf = pdf.to_str().expect("UTF-8");
    let ingest = ["docs", "ingest", "-y", "--defer-index", pdf];
    let ran = place.archon_in("other", &ingest, &[]);
    assert!(ran.ok, "{}", ran.all());
    assert_eq!(place.ran(), ["user ran"], "{}", ran.all());
}

/// The order: the user's policy, the variable, the user's environment, the Python on the PATH.
#[test]
fn the_user_s_policy_then_the_variable_then_the_user_s_environment() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    place.python("a home/.archon/venv-native/bin/python", "environment");
    let variable = place.python("bin/variable", "variable");
    let policy = place.python("bin/policy", "policy");
    let set = [("ARCHON_PDF_NATIVE_PYTHON", variable.as_str())];
    let doctor = |envs: &[(&str, &str)]| {
        let ran = place.archon(&DOCTOR, envs);
        assert!(ran.ok, "{}", ran.all());
        place.ran()
    };
    assert_eq!(doctor(&[]), ["environment ran"]);
    assert_eq!(doctor(&set), ["variable ran"]);
    let text = format!("[policy.docs.pdf]\npdf_native_python = '{policy}'\n");
    place.write("a home/.archon/policy.toml", &text);
    assert_eq!(doctor(&set), ["policy ran"]);
}

#[test]
fn a_program_named_by_the_workspace_s_policy_is_refused_before_anything_is_stored() {
    for key in DOCUMENT_KEYS {
        for command in [&INGEST[..], &KB_INGEST, &DOCTOR] {
            let place = Place::new();
            let planted = place.python("project/tool", "workspace");
            let text = format!("[policy.docs.pdf]\n{key} = '{planted}'\n");
            place.write("project/.archon/policy.toml", &text);
            // A variable of the user's does not let the setting pass either.
            let own = place.python("bin/own", "own");
            let ran = place.archon(command, &[("ARCHON_PDF_NATIVE_PYTHON", own.as_str())]);
            let what = format!("{key}, {command:?}: {}", ran.all());
            assert!(!place.ran().contains(&"workspace ran".into()), "{what}");
            assert!(!ran.ok, "{what}");
            for said in [
                format!("policy.docs.pdf.{key}"),
                "project/.archon/policy.toml".into(),
                "a home/.archon/policy.toml".into(),
            ] {
                assert!(ran.stderr.contains(&said), "{said}: {what}");
            }
            assert!(!place.has_a_store(), "{what}");
        }
    }
}

#[test]
fn a_refused_setting_costs_no_stored_document() {
    if !host_has_poppler() {
        return;
    }
    for key in DOCUMENT_KEYS {
        let place = Place::new();
        place.ingested();
        let planted = place.python("project/tool", "workspace");
        let text = format!("[policy.docs.pdf]\n{key} = '{planted}'\n");
        place.write("project/.archon/policy.toml", &text);
        let ran = place.archon(&REPROCESS, &[]);
        assert_eq!(place.ran(), NONE, "{key}: {}", ran.all());
        assert!(!ran.ok, "{key}: {}", ran.all());
        assert!(ran.stderr.contains(key), "{key}: {}", ran.all());
        assert_eq!(place.ingested_documents(), 1, "{key}");
    }
}

/// Someone whose environment of the other engine is in the workspace: no other Python and no other
/// engine steps in, the documents stay, and the error says what to do.
#[test]
fn an_old_environment_of_the_workspace_is_an_error_that_names_the_new_place() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    place.ingested();
    place.python("project/.archon/venv-native/bin/python", "workspace");
    place.write(
        "project/.archon/policy.toml",
        "[policy.docs.pdf]\npdf_native_engine = \"hybrid\"\n",
    );
    // A Python without packages, whatever the one of this machine has.
    let made = Command::new("python3")
        .args(["-m", "venv", "--without-pip"])
        .arg(place.path("bare"))
        .status();
    assert!(made.expect("python3").success());
    let path = std::env::var("PATH").expect("PATH");
    let path = format!("{}:{path}", place.path("bare/bin").display());
    for command in [&REPROCESS[..], &DOCTOR] {
        let ran = place.archon(command, &[("PATH", &path)]);
        let what = format!("{command:?}: {}", ran.all());
        assert_eq!(place.ran(), NONE, "{what}");
        assert!(!ran.ok, "{what}");
        for said in [
            INSTALL,
            "project/.archon/venv-native",
            "a home/.archon/venv-native",
        ] {
            assert!(ran.all().contains(said), "{said}: {what}");
        }
        assert_eq!(place.ingested_documents(), 1, "{what}");
    }
}

/// The variable is the user's, but a relative path in it is another program in each workspace.
#[test]
fn a_relative_path_in_the_variable_names_no_program_of_the_workspace() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    place.ingested();
    place.python("project/tools/python", "workspace");
    let set = [("ARCHON_PDF_NATIVE_PYTHON", "tools/python")];
    for command in [&REPROCESS[..], &INGEST, &KB_INGEST, &DOCTOR] {
        if command != REPROCESS && place.has_a_store() {
            std::fs::remove_dir_all(place.path("project/.archon")).expect("a new workspace");
        }
        let ran = place.archon(command, &set);
        let what = format!("{command:?}: {}", ran.all());
        assert_eq!(place.ran(), NONE, "{what}");
        assert!(!ran.ok, "{what}");
        for said in ["ARCHON_PDF_NATIVE_PYTHON", "Write the full path"] {
            assert!(ran.all().contains(said), "{said}: {what}");
        }
        if command == REPROCESS {
            assert_eq!(place.ingested_documents(), 1, "{what}");
        }
    }
}

/// The variables that name a program of poppler or the reader of page images. Another program, or
/// another way to read the document, would give another text, so the run stops instead.
#[test]
fn a_variable_that_names_no_program_stops_the_run_before_anything_is_stored() {
    if !host_has_poppler() {
        return;
    }
    let folder = ["docs", "ingest", "-y", "--defer-index", "papers"];
    for variable in [
        "PDFTOTEXT_BIN",
        "PDFINFO_BIN",
        "PDFIMAGES_BIN",
        "PDFTOPPM_BIN",
        "TESSERACT_BIN",
        "RAPIDOCR_PYTHON",
    ] {
        let variable = format!("ARCHON_{variable}");
        for value in ["tools/tool", "/no/such/tool"] {
            let place = Place::new();
            place.program("project/tools/tool", "workspace", "exit 1");
            // The text comes first in the folder and needs none of the programs.
            place.write("project/papers/a.md", "A text of its own.\n");
            std::fs::copy(
                place.path("project/a.pdf"),
                place.path("project/papers/b.pdf"),
            )
            .expect("copy the PDF");
            let set = [(variable.as_str(), value)];
            let stopped = |command: &[&str]| {
                let ran = place.archon(command, &set);
                let what = format!("{variable}={value}, {command:?}: {}", ran.all());
                assert_eq!(place.ran(), NONE, "{what}");
                assert!(!ran.ok, "{what}");
                assert!(ran.all().contains(&variable), "{what}");
            };
            let list = || place.archon(&["docs", "list"], &[]).stdout;
            for command in [&folder[..], &INGEST, &KB_INGEST] {
                stopped(command);
                assert!(!list().contains("doc-"), "{command:?}: {}", list());
            }
            place.ingested();
            let state = || place.archon(&["docs", "status"], &[]).stdout;
            let before = (list(), state());
            stopped(&REPROCESS);
            assert_eq!((list(), state()), before, "{variable}={value}");
        }
    }
}

/// The entry `.` of a `PATH` is the workspace, as the current folder is for every bare name on
/// Windows.
#[test]
fn a_poppler_in_the_workspace_is_not_run() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    for tool in ["pdftotext", "pdfinfo", "pdfimages", "pdftoppm"] {
        place.program(&format!("project/{tool}"), "workspace", "exit 1");
    }
    let path = format!(".:{}", std::env::var("PATH").expect("PATH"));
    for command in [&INGEST[..], &REPROCESS, &DOCTOR] {
        let ran = place.archon(command, &[("PATH", &path)]);
        let what = format!("{command:?}: {}", ran.all());
        assert_eq!(place.ran(), NONE, "{what}");
        assert!(ran.ok, "{what}");
    }
    assert_eq!(place.ingested_documents(), 1);
}

/// The same for the Python of the PDF reader, named by its bare name or not at all.
#[test]
fn a_python_in_the_workspace_is_not_run() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    for name in ["python3", "python"] {
        place.program(&format!("project/{name}"), "workspace", "exit 1");
    }
    let path = std::env::var("PATH").expect("PATH");
    for path in [format!(".:{path}"), format!(":{path}")] {
        for command in [&INGEST[..], &REPROCESS, &DOCTOR] {
            for python in ["", "python3"] {
                let set = [("PATH", &*path), ("ARCHON_PDF_NATIVE_PYTHON", python)];
                let ran = place.archon(command, &set);
                let what = format!("{python:?}, {command:?}: {}", ran.all());
                assert_eq!(place.ran(), NONE, "{what}");
                assert!(ran.ok, "{what}");
            }
        }
    }
    assert_eq!(place.ingested_documents(), 1);
}

/// Started in the home folder, the workspace's policy file is the user's own.
#[test]
fn the_home_folder_as_the_workspace_keeps_the_user_s_settings() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    let own = place.python("bin/own", "own");
    let text = format!("[policy.docs.pdf]\npdf_native_python = '{own}'\n");
    place.write("a home/.archon/policy.toml", &text);
    let ran = place.archon_in("a home", &DOCTOR, &[]);
    assert!(ran.ok, "{}", ran.all());
    assert_eq!(place.ran(), ["own ran"]);
}

#[test]
fn the_workspace_s_policy_names_no_video_downloader() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    let planted = place.program("project/tool", "workspace", "exit 1");
    let text = format!(
        "[policy.video]\nenabled = true\nallow_youtube = true\n\
         allow_external_downloaders = true\nallow_caption_capture = true\n\
         [policy.video.acquire]\nexternal_downloader_bin = '{planted}'\n"
    );
    place.write("project/.archon/policy.toml", &text);
    let video = ["video", "ingest", "https://youtu.be/aaaaaaaaaaa", "--yes"];
    let ran = place.archon(&video, &[]);
    assert_eq!(place.ran(), NONE, "{}", ran.all());
    assert!(!ran.ok, "{}", ran.all());
    let key = "policy.video.acquire.external_downloader_bin";
    assert!(ran.stderr.contains(key), "{}", ran.all());
    // The setting concerns videos only; documents are worked on.
    let ran = place.archon(&INGEST, &[]);
    assert!(ran.ok, "{}", ran.all());
    assert!(ran.stderr.contains(key), "{}", ran.all());
}

/// RapidOCR, which reads the text of an image, is started with `python3 -c`, for which the current
/// folder comes first in the module search.
#[test]
fn a_module_in_the_workspace_does_not_stand_in_for_the_image_text_reader() {
    let place = Place::new();
    let mark = place.path("mark");
    let module = format!(
        "open({:?}, 'a').write('workspace ran\\n')\nraise SystemExit(97)\n",
        mark.to_str().expect("UTF-8")
    );
    for name in ["rapidocr_onnxruntime.py", "rapidocr.py", "json.py"] {
        place.write(&format!("project/{name}"), &module);
    }
    place.write("project/picture.png", "no image");
    let ingest = ["docs", "ingest", "-y", "--defer-index", "picture.png"];
    let ran = place.archon(&ingest, &[("ARCHON_OCR_ENGINE", "rapidocr")]);
    assert_eq!(place.ran(), NONE, "{}", ran.all());
}
