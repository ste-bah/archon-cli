//! What a user sees when a policy file has a setting that archon does not read: one line on
//! standard error, the command's own output unchanged, and the setting again in `docs doctor`. And
//! when a policy file does not load at all: every command that reads it stops, with one sentence.

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const HINT: &str = "[docs.pdf] (did you mean [policy.docs.pdf]?)";

/// Runs archon in `root` with a home of its own, so no policy of this machine's user is read
/// (except on Windows, where the home directory does not come from the environment).
fn command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_archon"));
    command
        .args(args)
        .current_dir(root)
        .env("HOME", root.join("home"))
        .env("USERPROFILE", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("home").join("config"))
        .env("XDG_DATA_HOME", root.join("home").join("data"))
        .env("ARCHON_LOG_DIR", root.join("logs"));
    command
}

fn archon(root: &Path, args: &[&str]) -> Output {
    command(root, args).output().expect("run archon")
}

fn workspace(policy: &str) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(root.path().join("home")).expect("home");
    std::fs::create_dir_all(root.path().join(".archon")).expect(".archon");
    std::fs::write(root.path().join(".archon").join("policy.toml"), policy).expect("policy");
    root
}

fn lines_with(output: &[u8], text: &str) -> Vec<String> {
    let output = String::from_utf8_lossy(output);
    let lines = output.lines().filter(|l| l.contains(text));
    lines.map(str::to_string).collect()
}

#[test]
fn docs_doctor_warns_once_and_lists_the_setting_in_its_report() {
    let root = workspace("[docs.pdf]\npdf_native_engine = \"pymupdf\"\n");
    let output = archon(root.path(), &["docs", "doctor"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let warnings = lines_with(&output.stderr, HINT);
    assert_eq!(warnings.len(), 1, "warnings on stderr: {stderr}");
    assert!(warnings[0].starts_with("warning: "), "{warnings:?}");
    assert!(warnings[0].contains("policy.toml"), "{warnings:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report = lines_with(&output.stdout, HINT);
    assert_eq!(report.len(), 1, "lines of the report: {stdout}");
    assert!(report[0].contains("policy.toml"), "{report:?}");
}

#[test]
fn docs_doctor_says_nothing_of_a_policy_it_reads_whole() {
    let root = workspace("[policy.docs.pdf]\npdf_native_engine = \"tsv\"\n");
    let output = archon(root.path(), &["docs", "doctor"]);
    let this = root.path().file_name().and_then(|n| n.to_str());
    for stream in [&output.stdout, &output.stderr] {
        let lines = lines_with(stream, "does not read");
        let ours = lines.iter().find(|l| l.contains(this.expect("a name")));
        assert_eq!(ours, None);
    }
}

#[test]
fn a_json_command_keeps_its_standard_output() {
    let root = workspace("[cognitive]\nenabled = true\n");
    let output = archon(root.path(), &["cognitive", "tick", "--json"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    serde_json::from_str::<serde_json::Value>(&stdout)
        .unwrap_or_else(|e| panic!("{e}: stdout {stdout}; stderr {stderr}"));
    let hint = "[cognitive] (did you mean [policy.cognitive]?)";
    let warnings = lines_with(&output.stderr, hint);
    assert_eq!(warnings.len(), 1, "warnings on stderr: {stderr}");
}

/// Each file asks for the engine `hybrid` and has one fault. An ingest that went on with the default
/// policy would write another engine's text into the store and say nothing.
#[test]
fn docs_ingest_refuses_a_policy_that_does_not_load() {
    let engine = |value: &str| format!("[policy.docs.pdf]\npdf_native_engine = {value}\n");
    let faults = [
        (
            "a line that does not parse",
            engine("\"hybrid\"") + "marker_url =\n",
        ),
        (
            "a value of the wrong kind",
            engine("\"hybrid\"") + "image_enrichment_workers = \"two\"\n",
        ),
        ("a capital in the engine's name", engine("\"Hybrid\"")),
    ];
    for (fault, policy) in faults {
        let root = workspace(&policy);
        std::fs::write(root.path().join("note.txt"), "A sentence to store.").expect("note");
        let output = archon(root.path(), &["docs", "ingest", "note.txt"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{fault}: {stderr}");
        assert!(
            stderr.contains("policy failed to load"),
            "{fault}: {stderr}"
        );
        assert!(stderr.contains("policy.toml"), "{fault}: {stderr}");
        let store = root.path().join(".archon").join("archon-data.db");
        assert!(!store.exists(), "{fault}: a store was made");
    }
}

/// A command of archon that must end by itself: one that still runs after 60 seconds, as a web
/// server does, is stopped and the test fails.
fn archon_that_ends(root: &Path, args: &[&str]) -> Output {
    let mut child = command(root, args)
        // A stack trace after the sentence, where the environment of the test asks for one,
        // is a different one for each command.
        .env_remove("RUST_BACKTRACE")
        .env_remove("RUST_LIB_BACKTRACE")
        // Without a key, `archon web` ends for want of one before it starts its server.
        .env("ANTHROPIC_API_KEY", "not-a-key")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start archon");
    let started = Instant::now();
    while child.try_wait().expect("ask for the exit").is_none() {
        if started.elapsed() > Duration::from_secs(60) {
            child.kill().expect("stop archon");
            let output = child.wait_with_output().expect("its output");
            let said = String::from_utf8_lossy(&output.stdout);
            panic!("archon {args:?} went on with the policy that does not load: {said}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().expect("its output")
}

/// The policy allows web actions nowhere and asks for the engine `hybrid`; its last line does not
/// parse. Whatever reads the policy stops, opens no store and starts no server, and gives the one
/// sentence.
#[test]
fn every_command_that_reads_the_policy_stops_with_the_same_sentence() {
    let policy = "[policy.web]\nallow_mutating_actions = false\n[policy.docs.pdf]\n\
                  pdf_native_engine = \"hybrid\"\nmarker_url =\n";
    let root = workspace(policy);
    std::fs::write(root.path().join("note.txt"), "A sentence to store.").expect("note");
    let commands: [&[&str]; 7] = [
        &["docs", "ingest", "note.txt"],
        &["docs", "reprocess", "doc-1"],
        &["kb", "ingest", "note.txt"],
        &["docs", "search", "--mode", "exact", "sentence"],
        &["docs", "doctor"],
        &["video", "ingest", "film.mp4"],
        &["web", "--no-open", "--port", "0"],
    ];
    let mut sentences = Vec::new();
    for args in commands {
        let output = archon_that_ends(root.path(), args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{args:?}: {stderr}");
        let at = stderr.find("policy failed to load for workspace ");
        let at = at.unwrap_or_else(|| panic!("{args:?}: {stderr}"));
        sentences.push(stderr[at..].trim().to_string());
        let store = root.path().join(".archon").join("archon-data.db");
        assert!(!store.exists(), "{args:?}: a store was made");
    }
    assert!(sentences[0].contains("policy.toml"), "{}", sentences[0]);
    sentences.dedup();
    assert_eq!(sentences.len(), 1, "{sentences:#?}");
}
