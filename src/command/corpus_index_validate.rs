//! The line that `corpus-index validate` prints after a clean run, and which kinds have a further
//! check that only the import makes.

use std::path::Path;

/// Whether records of `kind` carry quotes. The import checks a clause's quote against its
/// document, and no other kind has quotes to check: `import_file` refuses `--verify-quotes` on
/// any kind but `clauses`. The import and the `validate` line both ask this function and the next,
/// so the line cannot say something else than the import does.
pub(crate) fn kind_goes_through_the_quote_gate(kind: &str) -> bool {
    kind == "clauses"
}

/// Whether the import compares records of `kind` with those of the store: one whose id names
/// another work there, or whose document has another id there, is rejected.
pub(crate) fn kind_goes_through_the_source_gate(kind: &str) -> bool {
    kind == "sources"
}

/// The line `validate` prints after a clean run over `records` records: that each has the fields of
/// the relation, and for a kind with a further check, that it was not made here and the command
/// that makes it, last and ready to be pasted. `validate` makes neither check, so the line says no
/// more than the run did.
pub(crate) fn validate_said(kind: &str, file: &Path, records: usize) -> String {
    let at = file.display();
    if records == 0 {
        return format!("validate: no record in {at} ({kind})");
    }
    let fields = format!("validate: all records have the fields of the relation ({kind}, {at})");
    let not_checked = if kind_goes_through_the_quote_gate(kind) {
        "quotes were not checked"
    } else if kind_goes_through_the_source_gate(kind) {
        "sources were not compared with the store"
    } else {
        return fields;
    };
    let file = for_a_shell(&at.to_string(), cfg!(windows));
    format!("{fields}; {not_checked}; to do so: archon corpus-index import {kind} --dry-run {file}")
}

/// `path` as one argument of a command that is pasted into a shell: `sh` and its kin, or on Windows
/// `cmd` and PowerShell. A path that starts with `-` would be read as an option.
fn for_a_shell(path: &str, windows: bool) -> String {
    let path = match path.strip_prefix('-') {
        Some(_) if windows => format!(r".\{path}"),
        Some(_) => format!("./{path}"),
        None => path.to_string(),
    };
    let is_plain =
        |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c) || (windows && r"\:".contains(c));
    if !path.is_empty() && path.chars().all(is_plain) {
        path
    } else if !windows {
        format!("'{}'", path.replace('\'', r"'\''"))
    } else if path.contains(['$', '`']) {
        // Only PowerShell reads these in double quotes, and only it knows single quotes.
        format!("'{}'", path.replace('\'', "''"))
    } else {
        format!("\"{path}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::super::corpus_index_import::validate_file;
    use super::*;

    #[test]
    fn corpus_index_the_validate_line_ends_with_the_command_for_what_was_not_checked() {
        for (kind, not_checked) in [
            ("clauses", "quotes were not checked"),
            ("sources", "sources were not compared with the store"),
        ] {
            assert_eq!(
                validate_said(kind, Path::new("a.jsonl"), 2),
                format!(
                    "validate: all records have the fields of the relation ({kind}, a.jsonl); \
                     {not_checked}; to do so: archon corpus-index import {kind} --dry-run a.jsonl"
                )
            );
        }
    }

    #[test]
    fn corpus_index_the_validate_line_for_a_kind_without_a_further_check_names_none() {
        for kind in ["claims", "edges", "tensions", "terms", "groups"] {
            assert!(!kind_goes_through_the_quote_gate(kind), "{kind}");
            assert!(!kind_goes_through_the_source_gate(kind), "{kind}");
            assert_eq!(
                validate_said(kind, Path::new("a.jsonl"), 1),
                format!("validate: all records have the fields of the relation ({kind}, a.jsonl)")
            );
        }
    }

    #[test]
    fn corpus_index_the_validate_line_for_a_file_without_a_record_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("empty.jsonl");
        std::fs::write(&file, "").unwrap();
        for kind in archon_knowledge::corpus::ALL_KINDS {
            let (records, errs) = validate_file(kind, &file).unwrap();
            assert_eq!((records, errs.len()), (0, 0), "{kind}: {errs:?}");
            assert_eq!(
                validate_said(kind, &file, records),
                format!("validate: no record in {} ({kind})", file.display())
            );
        }
    }

    #[test]
    fn corpus_index_a_record_that_fails_the_shape_still_fails_validate() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bad.jsonl");
        std::fs::write(&file, "{}\n").unwrap();
        let (_n, errs) = validate_file("clauses", &file).unwrap();
        assert_eq!(errs.len(), 1, "{errs:?}");
    }

    #[test]
    fn corpus_index_a_path_is_one_argument_in_a_shell_of_either_system() {
        for (path, sh, windows) in [
            ("a/b-1.jsonl", "a/b-1.jsonl", "a/b-1.jsonl"),
            (r"C:\a\b.jsonl", r"'C:\a\b.jsonl'", r"C:\a\b.jsonl"),
            ("my notes.jsonl", "'my notes.jsonl'", "\"my notes.jsonl\""),
            ("it's.jsonl", r"'it'\''s.jsonl'", "\"it's.jsonl\""),
            ("a;b.jsonl", "'a;b.jsonl'", "\"a;b.jsonl\""),
            ("it's $a.jsonl", r"'it'\''s $a.jsonl'", "'it''s $a.jsonl'"),
            ("~/a.jsonl", "'~/a.jsonl'", "\"~/a.jsonl\""),
            ("-n.jsonl", "./-n.jsonl", r".\-n.jsonl"),
        ] {
            assert_eq!(for_a_shell(path, false), sh);
            assert_eq!(for_a_shell(path, true), windows);
        }
    }
}
