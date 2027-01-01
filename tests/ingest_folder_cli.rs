//! What `docs ingest` and `kb ingest` tell about the files of a folder that they do not read, and
//! that the spelling of an extension makes no difference.
//!
//! Each test runs the built binary in a scratch workspace with its own home folder. The index is
//! deferred, so no embedding model is needed.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const DEFERRED: &str =
    "Pipeline: 1 document(s); index and layers deferred (--defer-index); 0 stage failure(s)";
const NOTHING: &str =
    "Pipeline: 0 document(s); index and layers deferred (--defer-index); 0 stage failure(s)";
/// A video has a type that archon knows, so it is not counted with the files of unknown type.
const ONE_VIDEO: &str = "1 video(s) passed over (archon docs ingest <video> reads one)";

struct Workspace {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Workspace {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().to_path_buf();
        for folder in ["home", "ws/papers"] {
            std::fs::create_dir_all(root.join(folder)).expect("create folder");
        }
        Self { _tmp: tmp, root }
    }

    /// Writes `papers/<name>`.
    fn write(&self, name: &str, content: &str) {
        let path = self.root.join("ws/papers").join(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("create folder");
        std::fs::write(path, content).expect("write the file");
    }

    fn ingest(&self, command: &str, source: &str) -> Output {
        let home = self.root.join("home");
        Command::new(env!("CARGO_BIN_EXE_archon"))
            .args([command, "ingest", "--defer-index", source])
            .current_dir(self.root.join("ws"))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env_remove("ARCHON_DOCS_DB_PATH")
            .env_remove("ARCHON_KB_DB_PATH")
            .env_remove("ARCHON_EVIDENCE_DB_PATH")
            .env_remove("ARCHON_DOC_VECTOR_STORE_DIR")
            .env("ARCHON_DOCS_EMBEDDING_PROVIDER", "disabled")
            .stdin(std::process::Stdio::null())
            .output()
            .expect("run archon")
    }

    /// The last line of a successful run.
    fn last_line(&self, command: &str, source: &str) -> String {
        let output = self.ingest(command, source);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{command}: {stdout}\n{stderr}");
        stdout.lines().last().expect("a last line").to_string()
    }
}

#[test]
fn the_last_line_counts_the_files_that_were_passed_over() {
    for command in ["docs", "kb"] {
        let ws = Workspace::new();
        ws.write(
            "Report.Md",
            "# Roof\n\nThe roof garden is on the north side.\n",
        );
        ws.write("README", "no extension");
        ws.write("sub/film.mp4", "a film");
        ws.write(".DS_Store", "hidden");
        ws.write(".git/config", "in a hidden folder");
        assert_eq!(
            ws.last_line(command, "papers"),
            format!("{DEFERRED}; 1 file(s) passed over for their type; {ONE_VIDEO}"),
            "{command}"
        );
    }
}

#[test]
fn a_folder_with_nothing_to_read_says_so_and_is_no_error() {
    let ws = Workspace::new();
    assert_eq!(ws.last_line("docs", "papers"), NOTHING, "an empty folder");
    ws.write("film.mp4", "a film");
    assert_eq!(
        ws.last_line("docs", "papers"),
        format!("{NOTHING}; {ONE_VIDEO}")
    );
}

#[test]
fn a_run_that_passes_nothing_over_ends_as_before() {
    let ws = Workspace::new();
    ws.write("TABLE.CSV", "plant,height\nmoss,2\n");
    ws.write(".hidden.xyz", "hidden");
    assert_eq!(ws.last_line("docs", "papers"), DEFERRED);

    // One file named by itself, also one that archon does not read.
    let one = Path::new("papers").join("NOTES.TXT");
    ws.write("NOTES.TXT", "The roof garden is on the north side.\n");
    assert_eq!(ws.last_line("docs", &one.to_string_lossy()), DEFERRED);
    ws.write("film.xyz", "a film");
    let output = ws.ingest("docs", "papers/film.xyz");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unsupported media type"), "{stderr}");
}

/// A link to a file of the folder is read as the file is when it is named by itself. One that leads
/// out of the folder, nowhere, in a circle or to a folder is not, and the run says so and is no
/// error.
#[cfg(unix)]
#[test]
fn a_link_in_a_folder_is_read_or_named() {
    use std::os::unix::fs::symlink;
    let notes = "The roof garden is on the north side.\n";
    for command in ["docs", "kb"] {
        let ws = Workspace::new();
        let papers = ws.root.join("ws/papers");
        std::fs::write(ws.root.join("ws/outside.txt"), notes).expect("write the file");
        std::fs::create_dir(ws.root.join("ws/more")).expect("create folder");
        std::fs::write(papers.join("notes"), notes).expect("write the file");
        symlink("notes", papers.join("LINKED.TXT")).expect("link to a file");
        assert_eq!(
            ws.last_line(command, "papers"),
            format!("{DEFERRED}; 1 file(s) passed over for their type"),
            "{command}"
        );

        symlink("../outside.txt", papers.join("out.txt")).expect("link out of the folder");
        symlink("nowhere.txt", papers.join("lost.txt")).expect("link to nothing");
        symlink("circle.txt", papers.join("circle.txt")).expect("link to itself");
        symlink("../more", papers.join("more")).expect("link to a folder");
        symlink("lost.txt", papers.join(".hidden.txt")).expect("hidden link");
        let output = ws.ingest(command, "papers");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{command}: {stdout}");
        assert_eq!(
            stdout.lines().last(),
            Some(
                format!("{NOTHING}; 1 file(s) passed over for their type; 4 link(s) not followed")
                    .as_str()
            ),
            "{command}"
        );
        for name in ["out.txt", "lost.txt", "circle.txt", "more"] {
            let path = Path::new("papers").join(name).display().to_string();
            let named = |line: &&str| line.contains("link not followed") && line.contains(&path);
            assert_eq!(stdout.lines().filter(named).count(), 1, "{name}: {stdout}");
        }
    }
}
