//! What a user is told about the engine that reads PDFs: the line before the first PDF of an
//! ingest, the engine of a stored document in `docs show`, the count in `docs status`, and the exit
//! of `docs doctor` when the engine of the policy lacks a package. Each test runs the built binary
//! in a scratch workspace with its own home folder. Nothing is indexed, so no embedding model is
//! needed. A test that reads a PDF or asks the doctor needs poppler; without it the test skips,
//! or fails where `ARCHON_TEST_REQUIRE_PDF_TOOLS` declares the tools
//! (`archon_test_support::pdf_test_gate`).

// The stand-in for Python is an `sh` script that the system starts by its first line, which Windows
// does not do.
#![cfg(unix)]

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const STORE: &str = "tests/fixtures/store-1.9.3/archon-data.db";
const PDF: &str = "tests/fixtures/store-1.9.3/papers/garden-survey.pdf";
const LINE: &str = "Native extractor: ";

struct Place {
    tmp: tempfile::TempDir,
}

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Ran {
    /// The lines of the standard output that start with `start`.
    fn lines(&self, start: &str) -> Vec<&str> {
        let starts = |line: &&str| line.trim_start().starts_with(start);
        self.stdout.lines().filter(starts).collect()
    }

    fn all(&self) -> String {
        format!("{}\n{}", self.stdout, self.stderr)
    }
}

impl Place {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        for folder in ["home/.archon", "ws/.archon", "ws/papers", "bin"] {
            std::fs::create_dir_all(tmp.path().join(folder)).expect("create folder");
        }
        Self { tmp }
    }

    /// A place with two PDFs of different bytes and a note in `papers`.
    fn with_papers() -> Self {
        let place = Self::new();
        let pdf = std::fs::read(fixture(PDF)).expect("read the PDF");
        place.write("ws/papers/a.pdf", &pdf);
        // What follows the end mark of a PDF is not part of it, but it is of the file.
        place.write("ws/papers/b.pdf", &[&pdf[..], b"\n"].concat());
        place.write(
            "ws/papers/note.txt",
            b"The roof garden is on the north side.\n",
        );
        place
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.tmp.path().join(relative)
    }

    fn write(&self, relative: &str, content: &[u8]) {
        std::fs::write(self.path(relative), content).expect("write file");
    }

    fn run(&self, args: &[&str], envs: &[(&str, &Path)]) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_archon"));
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("ARCHON_") {
                command.env_remove(name);
            }
        }
        let output = command
            .args(args)
            .current_dir(self.path("ws"))
            .env("HOME", self.path("home"))
            .env("ARCHON_DOCS_EMBEDDING_PROVIDER", "disabled")
            .envs(envs.iter().copied())
            .stdin(Stdio::null())
            .output()
            .expect("run archon");
        Ran {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// As [`Self::run`], for a command that has to succeed.
    fn done(&self, args: &[&str]) -> Ran {
        let ran = self.run(args, &[]);
        assert_eq!(ran.code, Some(0), "archon {args:?}: {}", ran.all());
        ran
    }

    /// The id of the stored document whose path ends in `name`.
    fn id_of(&self, name: &str) -> String {
        let list = self.done(&["docs", "list"]).stdout;
        let row = list.lines().find(|line| line.contains(name));
        let row = row.unwrap_or_else(|| panic!("no {name} in {list}"));
        let id = row.split_whitespace().next();
        id.expect("an id").to_string()
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

fn ingest<'a>(command: &'a str, source: &'a str) -> [&'a str; 4] {
    [command, "ingest", "--defer-index", source]
}

/// Whether archon finds poppler's programs here (`archon_docs::poppler_tools`); without them the
/// test skips, or fails where the runner declares them (`archon_test_support::pdf_test_gate`).
fn host_has_poppler() -> bool {
    archon_test_support::pdf_test_gate::host_has_poppler(archon_docs::poppler_tools())
}

/// `docs ingest` and `kb ingest` name the engine once for the run, above everything that the
/// PDFs gave, and say where the choice comes from: no file, or the last file that names one.
#[test]
fn an_ingest_says_once_which_engine_reads_the_pdfs_and_who_chose_it() {
    if !host_has_poppler() {
        return;
    }
    let setting = b"[policy.docs.pdf]\npdf_native_engine = \"tsv\"\n";
    for command in ["docs", "kb"] {
        for (file, source) in [
            (None, "papers"),
            (Some("home/.archon/policy.toml"), "papers"),
            (Some("ws/.archon/policy.toml"), "papers/a.pdf"),
        ] {
            let place = Place::with_papers();
            if let Some(file) = file {
                place.write(file, setting);
            }
            let ran = place.done(&ingest(command, source));
            let said = ran.lines(LINE);
            let what = format!("{command} {source}: {}", ran.all());
            assert_eq!(said.len(), 1, "{what}");
            let who = said[0].strip_prefix("Native extractor: engine tsv (");
            let who = who.and_then(|rest| rest.split_once(") via "));
            let (who, _) = who.unwrap_or_else(|| panic!("{what}"));
            match file {
                None => assert_eq!(who, "the default", "{what}"),
                Some(file) => assert_eq!(
                    Path::new(who).canonicalize().expect("a file"),
                    place.path(file).canonicalize().expect("the file"),
                    "{what}"
                ),
            }
            let at = |start| ran.stdout.lines().position(|l| l.starts_with(start));
            assert!(at(LINE) < at("Ingested"), "{what}");
        }
    }
}

/// A reprocess says the same of the engine, in the same words.
#[test]
fn a_reprocess_names_the_engine_in_the_words_of_the_ingest() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::with_papers();
    let ingested = place.done(&ingest("docs", "papers/a.pdf"));
    let id = place.id_of("a.pdf");
    let again = place.done(&["docs", "reprocess", "--defer-index", &id]);
    assert_eq!(again.lines(LINE).len(), 1, "{}", again.all());
    // One document runs one sidecar in an ingest; a reprocess states its limit.
    let engine = |ran: &Ran| ran.lines(LINE)[0].split(';').next().map(str::to_string);
    assert_eq!(engine(&again), engine(&ingested));

    let id = {
        place.done(&ingest("docs", "papers/note.txt"));
        place.id_of("note.txt")
    };
    let note = place.done(&["docs", "reprocess", "--defer-index", &id]);
    assert_eq!(note.lines(LINE), [""; 0], "{}", note.all());
}

/// A PDF of the web is stored by another path, and the line is the same.
#[test]
fn kb_ingest_of_a_url_names_the_engine_for_a_pdf() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    let server = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/a.pdf", server.local_addr().expect("address"));
    let pdf = std::fs::read(fixture(PDF)).expect("read the PDF");
    std::thread::spawn(move || {
        let (mut stream, _) = server.accept().expect("a request");
        let mut request = [0; 4096];
        let _ = stream.read(&mut request);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            pdf.len()
        );
        stream.write_all(head.as_bytes()).expect("the head");
        stream.write_all(&pdf).expect("the PDF");
    });
    let ran = place.done(&ingest("kb", &url));
    assert_eq!(ran.lines(LINE).len(), 1, "{}", ran.all());
    let start = "Native extractor: engine tsv (the default) via ";
    assert!(ran.lines(LINE)[0].starts_with(start), "{}", ran.all());
}

#[test]
fn a_run_without_a_pdf_says_nothing_of_an_engine() {
    let place = Place::with_papers();
    for pdf in ["ws/papers/a.pdf", "ws/papers/b.pdf"] {
        std::fs::remove_file(place.path(pdf)).expect("remove the PDF");
    }
    for source in ["papers", "papers/note.txt"] {
        let ran = place.done(&ingest("docs", source));
        assert_eq!(ran.lines(LINE), [""; 0], "{}", ran.all());
    }
    let status = place.done(&["docs", "status"]);
    assert_eq!(status.lines("PDF engines:"), [""; 0], "{}", status.all());
}

/// With the native extractor turned off, no engine is named as if it read the PDFs.
#[test]
fn an_extractor_that_is_turned_off_is_called_so() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::with_papers();
    place.write(
        "ws/.archon/policy.toml",
        b"[policy.docs.pdf]\nuse_pdf_native_extractor = false\n",
    );
    let ran = place.done(&ingest("docs", "papers"));
    let said = ran.lines(LINE);
    assert_eq!(said.len(), 1, "{}", ran.all());
    assert!(
        said[0].starts_with("Native extractor: not used ("),
        "{said:?}"
    );
    assert!(!said[0].contains("tsv"), "{said:?}");
    let shown = place.done(&["docs", "show", &place.id_of("a.pdf")]);
    let engine = shown.lines("PDF Engine:");
    assert_eq!(engine.len(), 1, "{}", shown.all());
    assert!(engine[0].contains("none"), "{engine:?}");
}

#[test]
fn a_stored_document_names_the_engine_that_read_it() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::with_papers();
    place.done(&ingest("docs", "papers"));
    let shown = place.done(&["docs", "show", &place.id_of("a.pdf")]);
    assert_eq!(shown.lines("PDF Engine:"), ["  PDF Engine:   tsv"]);
    let note = place.done(&["docs", "show", &place.id_of("note.txt")]);
    assert_eq!(note.lines("PDF Engine:"), [""; 0], "{}", note.all());
    let status = place.done(&["docs", "status"]);
    assert_eq!(status.lines("PDF engines:"), ["PDF engines:     2 tsv"]);
}

/// The store of archon 1.9.3 opens as it is, and its PDF, which no engine read, is called so beside
/// one that an engine reads now.
#[test]
fn an_older_store_opens_as_it_is_and_says_what_it_holds() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::with_papers();
    std::fs::copy(fixture(STORE), place.path("ws/.archon/archon-data.db")).expect("copy the store");
    let shown = place.done(&["docs", "show", &place.id_of("garden-survey.pdf")]);
    let engine = shown.lines("PDF Engine:");
    assert_eq!(engine.len(), 1, "{}", shown.all());
    assert!(engine[0].contains("none (plain text"), "{engine:?}");
    place.done(&ingest("docs", "papers/b.pdf"));
    let status = place.done(&["docs", "status"]);
    assert_eq!(
        status.lines("PDF engines:"),
        ["PDF engines:     1 tsv, 1 none (plain text of pdftotext, without boxes)"]
    );
}

/// `docs doctor` exits with 1, and not only with a line that says `missing`, when the engine of the
/// policy needs packages that its Python does not have. With the default engine the same Python is
/// enough.
#[test]
fn docs_doctor_exits_with_one_when_the_engine_lacks_a_package() {
    if !host_has_poppler() {
        return;
    }
    let place = Place::new();
    // Python without its folder of packages: the standard library works and nothing else is there.
    let python = place.path("bin/python");
    std::fs::write(&python, "#!/bin/sh\nexec python3 -S \"$@\"\n").expect("write the stand-in");
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let doctor = || {
        let python: &[(&str, &Path)] = &[("ARCHON_PDF_NATIVE_PYTHON", &python)];
        place.run(&["docs", "doctor"], python)
    };
    let ran = doctor();
    assert_eq!(ran.code, Some(0), "{}", ran.all());
    for engine in ["hybrid", "pymupdf"] {
        let setting = format!("[policy.docs.pdf]\npdf_native_engine = \"{engine}\"\n");
        place.write("ws/.archon/policy.toml", setting.as_bytes());
        let ran = doctor();
        assert_eq!(ran.code, Some(1), "{engine}: {}", ran.all());
        assert!(
            ran.stderr.contains("4 required dependencies are missing"),
            "{engine}: {}",
            ran.all()
        );
    }
}
