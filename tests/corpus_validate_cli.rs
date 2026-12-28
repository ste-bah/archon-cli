//! What `archon corpus-index validate` says after a clean run, and that the command it names runs as
//! it stands when it is pasted into a shell. The built binary runs in a scratch folder.

// The command is pasted into `sh`. The form for Windows is tested with the line itself.
#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Place {
    tmp: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        for folder in ["home", "ws", "bin"] {
            std::fs::create_dir(tmp.path().join(folder)).expect("create folder");
        }
        let archon = env!("CARGO_BIN_EXE_archon");
        std::os::unix::fs::symlink(archon, tmp.path().join("bin/archon")).expect("link archon");
        Self { tmp }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.tmp.path().join(relative)
    }

    /// Runs `line` in `sh`, where `archon` is the built one: whether it succeeded, the standard
    /// output and the standard error.
    fn sh(&self, line: &str) -> (bool, String, String) {
        let path = std::env::var("PATH").expect("PATH");
        let path = format!("{}:{path}", self.path("bin").display());
        let out = Command::new("sh")
            .args(["-c", line])
            .current_dir(self.path("ws"))
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env_remove("ARCHON_DOCS_DB_PATH")
            .env_remove("ARCHON_EVIDENCE_DB_PATH")
            .stdin(Stdio::null())
            .output()
            .expect("run sh");
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (out.status.success(), text(&out.stdout), text(&out.stderr))
    }

    /// What `validate` says of `records` in a file named `name`.
    fn validated(&self, kind: &str, name: &str, records: &str) -> String {
        std::fs::write(self.path("ws").join(name), records).expect("write the records");
        let quoted = name.replace('\'', r"'\''");
        let line = format!("archon corpus-index validate {kind} -- '{quoted}'");
        let (ok, said, err) = self.sh(&line);
        assert!(ok, "{line}: {said}\n{err}");
        assert_eq!(said.lines().count(), 1, "one line: {said}");
        said.trim_end().to_string()
    }
}

/// A record with the fields that `kind` needs.
fn record(kind: &str) -> &'static str {
    match kind {
        "sources" => r#"{"source_id": "s", "doc_id": "d", "rights_tier": "public"}"#,
        "clauses" => {
            r#"{"clause_id": "c", "source_id": "s", "offset_semantics": "utf8-byte", "rights_tier": "public"}"#
        }
        "claims" => {
            r#"{"claim_id": "c", "entry_id": "e", "claim_text": "t", "provenance": "p", "derivation": "d"}"#
        }
        "edges" => {
            r#"{"edge_id": "g", "entry_id": "e", "subject_id": "s", "relation": "r", "object_id": "o"}"#
        }
        "tensions" => r#"{"tension_id": "t", "entry_id": "e", "node_a_label": "a"}"#,
        "terms" => r#"{"term_id": "t", "canonical": "c"}"#,
        "groups" => r#"{"group_id": "g", "kind": "k"}"#,
        other => panic!("no record for {other}"),
    }
}

const KINDS: [&str; 7] = [
    "sources", "clauses", "claims", "edges", "tensions", "terms", "groups",
];

/// The command at the end of the line, if it names one.
fn command(said: &str) -> Option<&str> {
    said.find("archon corpus-index").map(|at| &said[at..])
}

#[test]
fn the_command_of_the_line_runs_as_it_stands() {
    let place = Place::new();
    for name in [
        "a.jsonl",
        "my notes.jsonl",
        "it's; echo pasted $HOME `id`.jsonl",
        "töne.jsonl",
        "-n.jsonl",
    ] {
        for kind in ["clauses", "sources"] {
            let said = place.validated(kind, name, record(kind));
            let line = command(&said).unwrap_or_else(|| panic!("no command: {said}"));
            let (ok, out, err) = place.sh(line);
            assert!(ok, "{line}: {out}\n{err}");
            let dry = format!("DRY RUN {kind}: 1 valid, 0 would be quarantined (of 1)");
            assert!(out.lines().any(|l| l == dry), "{line}: {out}");
            assert!(!out.contains("pasted"), "{line}: {out}");
        }
    }
}

#[test]
fn the_line_says_what_only_the_import_checks() {
    let place = Place::new();
    for kind in KINDS {
        let said = place.validated(kind, "a.jsonl", record(kind));
        let fields =
            format!("validate: all records have the fields of the relation ({kind}, a.jsonl)");
        assert!(said.starts_with(&fields), "{said}");
        let not_checked = match kind {
            "clauses" => Some("quotes were not checked"),
            "sources" => Some("sources were not compared with the store"),
            _ => None,
        };
        assert_eq!(command(&said).is_some(), not_checked.is_some(), "{said}");
        match not_checked {
            Some(words) => assert!(said.contains(words), "{said}"),
            None => assert_eq!(said, fields),
        }
    }
}

#[test]
fn a_file_without_a_record_is_said_to_have_none() {
    let place = Place::new();
    for kind in KINDS {
        for empty in ["", "\n \n", "[]"] {
            let said = place.validated(kind, "a.jsonl", empty);
            assert_eq!(said, format!("validate: no record in a.jsonl ({kind})"));
        }
    }
}
