//! What `archon docs` and `archon corpus-index` tell the person or the script that started them:
//! the exit status, the error and the line that says where the boxes of a PDF came from. Each test
//! runs the built binary in a scratch workspace with its own home folder. Nothing is indexed
//! (`--defer-index`), so no embedding model is needed.

use std::path::{Path, PathBuf};
use std::process::Command;

const QUOTE: &str = "The shutter opens for one second and then it closes again.";
const ABSENT: &str = "Nine purple elephants argued about marmalade beneath the frozen harbor.";

struct Workspace {
    tmp: tempfile::TempDir,
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Ran {
    /// The first line of the standard output that starts with `start`.
    fn line(&self, start: &str) -> &str {
        let line = self.stdout.lines().find(|l| l.starts_with(start));
        line.unwrap_or_else(|| panic!("no line `{start}...` in:\n{}", self.stdout))
    }
}

impl Workspace {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(tmp.path().join("home")).expect("home");
        std::fs::create_dir_all(tmp.path().join("ws/.archon")).expect("workspace");
        Self { tmp }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.tmp.path().join("ws").join(relative)
    }

    fn write(&self, relative: &str, content: impl AsRef<[u8]>) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create folder");
        std::fs::write(path, content).expect("write file");
    }

    fn run(&self, args: &[&str]) -> Ran {
        self.run_with(args, &[])
    }

    fn run_with(&self, args: &[&str], envs: &[(&str, &Path)]) -> Ran {
        let home = self.tmp.path().join("home");
        let output = Command::new(env!("CARGO_BIN_EXE_archon"))
            .args(args)
            .current_dir(self.path(""))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env_remove("ARCHON_DOCS_DB_PATH")
            .env_remove("ARCHON_EVIDENCE_DB_PATH")
            .envs(envs.iter().copied())
            .stdin(std::process::Stdio::null())
            .output()
            .expect("run archon");
        Ran {
            ok: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// As [`Self::run`], for a command that has to succeed.
    fn done(&self, args: &[&str]) -> Ran {
        let ran = self.run(args);
        assert!(ran.ok, "archon {args:?}: {}\n{}", ran.stdout, ran.stderr);
        ran
    }

    /// A workspace that holds one text document with [`QUOTE`] in it, and the document's id.
    fn with_note() -> (Self, String) {
        let ws = Self::new();
        ws.write("note.txt", format!("How the camera works.\n\n{QUOTE}\n"));
        let ran = ws.done(&["docs", "ingest", "-y", "--defer-index", "note.txt"]);
        let id = ran.line("Ingested: ")["Ingested: ".len()..].to_string();
        (ws, id)
    }
}

/// One clause of the corpus index, anchored to the document.
fn clause(id: &str, document: &str, quote: &str) -> String {
    serde_json::json!({
        "clause_id": id, "source_id": "src-note", "text_layer_id": format!("archon:{document}"),
        "offset_semantics": "utf8-byte", "quote": quote, "normalized_quote": quote,
        "rights_tier": "public",
    })
    .to_string()
        + "\n"
}

#[test]
fn an_import_that_rejected_a_record_exits_non_zero_after_writing_the_valid_ones() {
    let (ws, doc) = Workspace::with_note();
    let import = ["corpus-index", "import", "clauses", "clauses.jsonl"];
    let dry = [&import[..], &["--dry-run"]].concat();
    ws.write(
        "clauses.jsonl",
        clause("cl-good", &doc, QUOTE) + clause("cl-bad", &doc, ABSENT).as_str(),
    );

    let ran = ws.run(&dry);
    assert_eq!(
        ran.line("DRY RUN"),
        "DRY RUN clauses: 1 valid, 1 would be quarantined (of 2)"
    );
    assert!(!ran.ok, "a dry run with a rejected record exited with 0");
    // Nothing is written that holds the reason, so the error has to.
    assert!(
        ran.stderr.contains("line 2") && ran.stderr.contains("quote-gate"),
        "{}",
        ran.stderr
    );
    let show = ["corpus-index", "show", "clauses", "cl-good"];
    assert!(!ws.run(&show).ok, "the dry run wrote a record");

    let ran = ws.run(&import);
    let counts = ran.line("import clauses: ");
    assert!(
        counts.starts_with("import clauses: 1 written, 1 quarantined (of 2) [imp-clauses-"),
        "{counts}"
    );
    assert!(!ran.ok, "an import with a rejected record exited with 0");
    assert!(
        ran.stderr.contains("clauses.quarantine.jsonl"),
        "{}",
        ran.stderr
    );
    assert!(ws.done(&show).stdout.contains(QUOTE));
    let rejected = std::fs::read_to_string(ws.path("clauses.quarantine.jsonl")).expect("sidecar");
    assert!(rejected.contains("cl-bad") && !rejected.contains("cl-good"));
}

#[test]
fn an_import_of_valid_records_exits_with_zero() {
    let (ws, doc) = Workspace::with_note();
    ws.write("clauses.jsonl", clause("cl-good", &doc, QUOTE));
    let import = ["corpus-index", "import", "clauses", "clauses.jsonl"];
    let ran = ws.done(&[&import[..], &["--dry-run"]].concat());
    assert_eq!(
        ran.line("DRY RUN"),
        "DRY RUN clauses: 1 valid, 0 would be quarantined (of 1)"
    );
    let ran = ws.done(&import);
    assert!(
        ran.line("import ")
            .contains("1 written, 0 quarantined (of 1)")
    );
    assert!(!ws.path("clauses.quarantine.jsonl").exists());
}

#[test]
fn verify_quote_refuses_an_unknown_document_and_answers_for_a_known_one() {
    let (ws, doc) = Workspace::with_note();
    let verify = ["docs", "verify-quote", "--doc"];
    for quote in [QUOTE, ABSENT] {
        for format in [&[][..], &["--json"]] {
            let ran = ws.run(&[&verify[..], &["doc-nope", quote], format].concat());
            assert!(!ran.ok, "an unknown --doc exited with 0: {}", ran.stdout);
            assert!(ran.stderr.contains("doc-nope"), "{}", ran.stderr);
            assert_eq!(ran.stdout, "", "no answer is printed");
        }
    }
    // A document that is there answers, and an absent quote is an answer.
    let ran = ws.done(&[&verify[..], &[&doc, QUOTE]].concat());
    assert!(ran.stdout.contains("EXACT MATCH"), "{}", ran.stdout);
    let ran = ws.done(&[&verify[..], &[&doc, ABSENT]].concat());
    assert!(ran.stdout.contains("NOT FOUND"), "{}", ran.stdout);
    let ran = ws.done(&["docs", "verify-quote", ABSENT]);
    assert!(ran.stdout.contains("NOT FOUND"), "{}", ran.stdout);
    let ran = ws.done(&[&verify[..], &[&doc, ABSENT, "--json"]].concat());
    assert!(ran.stdout.contains("\"found\": false"), "{}", ran.stdout);
}

#[test]
fn probes_creates_its_folder() {
    let (ws, _) = Workspace::with_note();
    let ran = ws.done(&["corpus-index", "probes"]);
    assert!(ran.line("documents: ").starts_with("documents: 1 | chunks"));
    let report = std::fs::read_to_string(ws.path(".archon/corpus-import/corpus-probes.json"))
        .expect("the report is written");
    let report: serde_json::Value = serde_json::from_str(&report).expect("JSON");
    assert_eq!(report["documents"], 1);
}

#[test]
fn probes_prints_the_counts_and_names_the_path_it_cannot_write() {
    let (ws, _) = Workspace::with_note();
    // A file where the folder should be: it can neither be created nor written into.
    ws.write(".archon/corpus-import", "not a folder");
    let ran = ws.run(&["corpus-index", "probes"]);
    assert!(!ran.ok, "{}", ran.stdout);
    assert!(ran.stderr.contains("corpus-import"), "{}", ran.stderr);
    assert!(ran.line("documents: ").starts_with("documents: 1 | chunks"));
}

/// One page with three lines of real text.
fn text_pdf(title: &str) -> Vec<u8> {
    let mut content = String::new();
    for (n, line) in [title, QUOTE, "A third line makes the paragraph longer."]
        .iter()
        .enumerate()
    {
        let y = 720 - 15 * n;
        content.push_str(&format!("BT /F1 11 Tf 72 {y} Td ({line}) Tj ET\n"));
    }
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut pdf = "%PDF-1.4\n".to_string();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (n, object) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
    }
    let start = pdf.len();
    let size = objects.len() + 1;
    pdf.push_str(&format!(
        "{xref}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    ));
    pdf.into_bytes()
}

/// Whether this host has what the `tsv` engine of the workspace's policy needs (poppler and
/// Python). Without it the test says so and stops; where `ARCHON_TEST_REQUIRE_PDF_TOOLS=1` it
/// fails, because a skip proves nothing there (`archon_test_support::pdf_test_gate`). The faults
/// that `archon docs doctor` writes to stderr name what is missing. The doctor asks only whether
/// the programs are there, so that the `pdftotext` is poppler's is asked here.
fn host_reads_pdfs(ws: &Workspace) -> bool {
    let doctor = ws.run(&["docs", "doctor"]);
    // The `tsv` engine needs poppler and Python, which one declaration covers.
    let mut lacks: Vec<_> = (!doctor.ok)
        .then(|| {
            let what = format!("what `archon docs doctor` checks: {}", doctor.stderr.trim());
            archon_test_support::pdf_test_gate::Lack::new(
                archon_test_support::pdf_test_gate::PdfTool::Poppler,
                what,
            )
        })
        .into_iter()
        .collect();
    if doctor.ok {
        lacks = archon_test_support::pdf_test_gate::missing_poppler(archon_docs::poppler_tools());
    }
    let test = archon_test_support::pdf_test_gate::this_test();
    archon_test_support::pdf_test_gate::pdf_tools_present(&test, &lacks)
}

#[test]
fn the_box_source_has_one_label_for_a_file_a_folder_and_a_reprocess() {
    let ws = Workspace::new();
    let policy = Path::new(".archon/policy.toml").to_str().expect("UTF-8");
    ws.write(policy, "[policy.docs.pdf]\npdf_native_engine = \"tsv\"\n");
    if !host_reads_pdfs(&ws) {
        return;
    }
    ws.write("one.pdf", text_pdf("One file on its own."));
    ws.write("folder/two.pdf", text_pdf("The second file, in a folder."));
    ws.write("folder/three.pdf", text_pdf("The third file, beside it."));
    let tally = |n: usize| {
        format!(
            "PDF coord: 0 doc(s) COORD_MARKER, {n} COORD_PDF_NATIVE (real bboxes), \
             0 COORD_NONE (text fallback)"
        )
    };

    let file = ws.done(&["docs", "ingest", "-y", "--defer-index", "one.pdf"]);
    assert_eq!(file.line("PDF coord"), "PDF coord: pdf-native");
    let folder = ws.done(&["docs", "ingest", "-y", "--defer-index", "folder"]);
    assert_eq!(folder.line("PDF coord"), tally(2));
    let again = ws.done(&["docs", "reprocess", "--defer-index", "folder"]);
    let lines: Vec<&str> = again
        .stdout
        .lines()
        .filter(|l| l.starts_with("PDF coord"))
        .collect();
    let one = "PDF coord: pdf-native";
    assert_eq!(lines, [one, one, &tally(2)]);

    // No PDF carries boxes with the extractor off; a folder says so and warns.
    ws.write(
        policy,
        "[policy.docs.pdf]\nuse_pdf_native_extractor = false\n",
    );
    ws.write("flat/four.pdf", text_pdf("The fourth file has no boxes."));
    let flat = ws.done(&["docs", "ingest", "-y", "--defer-index", "flat"]);
    assert_eq!(
        flat.line("PDF coord"),
        "PDF coord: 0 doc(s) COORD_MARKER, 0 COORD_PDF_NATIVE (real bboxes), \
         1 COORD_NONE (text fallback)"
    );
    assert!(flat.line("  WARNING: 1 PDF(s)").contains("NO bboxes"));
    for ran in [file, folder, again, flat] {
        assert!(!ran.stdout.contains("Marker"), "{}", ran.stdout);
    }
}

#[test]
fn a_reprocess_calls_no_document_failed_that_it_left_as_it_was() {
    let ws = Workspace::new();
    let policy = Path::new(".archon/policy.toml").to_str().expect("UTF-8");
    ws.write(policy, "[policy.docs.pdf]\npdf_native_engine = \"tsv\"\n");
    if !host_reads_pdfs(&ws) {
        return;
    }
    for name in ["one", "two", "three"] {
        ws.write(&format!("folder/{name}.pdf"), text_pdf(name));
    }
    ws.done(&["docs", "ingest", "-y", "--defer-index", "folder"]);
    let reprocess = ["docs", "reprocess", "--defer-index", "folder"];
    let count = |ran: &Ran, start: &str| {
        let lines = ran.stdout.lines();
        lines.filter(|l| l.starts_with(start)).count()
    };
    let closing = |ran: &Ran| ran.stdout.lines().last().unwrap_or_default().to_string();

    // The check before the first document cannot write its test PDF.
    let nowhere = ws.path("no-such-folder");
    let temporary = ["TMPDIR", "TMP", "TEMP"].map(|name| (name, nowhere.as_path()));
    let ran = ws.run_with(&reprocess, &temporary);
    let said = format!("{}\n{}", ran.stdout, ran.stderr);
    assert!(!ran.ok, "{said}");
    assert_eq!(count(&ran, "Failed: "), 0, "{said}");
    assert!(ran.line("Stopped: ").ends_with("its status is Ingested"));
    assert_eq!(count(&ran, "Stopped: "), 1, "{said}");
    let folder = nowhere.to_string_lossy();
    let fault = format!("the temporary folder {folder}");
    assert_eq!(said.matches(&fault).count(), 1, "{said}");
    assert!(ran.stderr.contains("2 document(s) not attempted"), "{said}");
    assert_eq!(
        closing(&ran),
        "Pipeline: 0 document(s) reprocessed, 0 failed, 1 left as they were, 2 not attempted; \
         no stage ran"
    );

    // A script that reads the test PDF and none of the documents.
    ws.write(
        "script.py",
        r##"import os, sys
if not os.path.basename(sys.argv[1]).startswith("archon-native-test-"):
    sys.exit(3)
print('''{"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/0/Page/0", "bbox": [0, 0, 612, 792], "children": [{"block_type": "Text", "id": "/page/0/Text/0", "html": "<p>A paragraph.</p>", "bbox": [72, 72, 540, 100], "children": []}]}]}''')
"##,
    );
    let script = ws.path("script.py");
    let ran = ws.run_with(&reprocess, &[("ARCHON_PDF_NATIVE_SCRIPT", &script)]);
    let said = format!("{}\n{}", ran.stdout, ran.stderr);
    assert!(!ran.ok, "{said}");
    assert_eq!(count(&ran, "Reprocessed: "), 0, "{said}");
    assert!(
        ran.line("Failed: ")
            .ends_with("its earlier evidence is gone")
    );
    assert_eq!(count(&ran, "Failed: "), 1, "{said}");
    assert_eq!(count(&ran, "Left as it was: "), 2, "{said}");
    assert_eq!(
        closing(&ran),
        "Pipeline: 0 document(s) reprocessed, 1 failed (earlier evidence gone), \
         2 left as they were; no stage ran"
    );
    // Not the last line: with `RUST_BACKTRACE` set, a backtrace follows the error.
    let error = ran.stderr.lines().find(|l| l.starts_with("Error: "));
    let error = error.unwrap_or_else(|| panic!("{said}"));
    let (failed, left) = error
        .split_once("; 2 document(s) left as they were: doc-")
        .unwrap_or_else(|| panic!("{said}"));
    let start = format!(
        "Error: pipeline: 1 document(s) failed, the earlier evidence is gone: folder{}",
        std::path::MAIN_SEPARATOR
    );
    assert!(failed.starts_with(&start), "{said}");
    let why = " is Failed: bbox-less fallback extraction: ";
    assert_eq!(failed.matches(why).count(), 1, "{said}");
    assert_eq!(left.matches("nothing of it was cleared").count(), 2);

    // Read again, all of them.
    let closed = |counts: &str| {
        format!("Pipeline: {counts}; index and layers deferred (--defer-index); 0 stage failure(s)")
    };
    let ran = ws.done(&reprocess);
    assert_eq!(count(&ran, "Reprocessed: "), 3, "{}", ran.stdout);
    let all = "3 document(s) reprocessed, 0 failed, 0 left as they were";
    assert_eq!(closing(&ran), closed(all));

    // A file that is no longer there costs its document nothing, also when it is every one.
    std::fs::remove_file(ws.path("folder/one.pdf")).expect("remove a source file");
    let ran = ws.run(&reprocess);
    assert!(!ran.ok, "{}", ran.stdout);
    let one = "2 document(s) reprocessed, 0 failed, 1 left as they were";
    assert_eq!(closing(&ran), closed(one));
    std::fs::remove_dir_all(ws.path("folder")).expect("remove the source files");
    let ran = ws.run(&reprocess);
    assert!(!ran.ok, "{}", ran.stdout);
    assert_eq!(count(&ran, "Left as it was: "), 3, "{}", ran.stdout);
    assert_eq!(
        closing(&ran),
        "Pipeline: 0 document(s) reprocessed, 0 failed, 3 left as they were; no stage ran"
    );
}
