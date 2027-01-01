//! The tests of `annotations.rs` (moved out of it to keep that file under the 500-line FileSizeGuard).

use super::*;

fn input(pid: &str, sha: &str, summary: &str, tags: &[&str]) -> AnnotationInput {
    AnnotationInput {
        para_id: pid.into(),
        text_sha256: sha.into(),
        summary: summary.into(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        ..Default::default()
    }
}

#[test]
fn records_are_checked_against_the_body_paragraphs() {
    let mut body = BTreeMap::new();
    body.insert("para-a".to_string(), "aaaaaaaa1111".to_string());
    body.insert("para-b".to_string(), "bbbbbbbb2222".to_string());
    let inputs = vec![
        input("para-a", "aaaaaaaa", "Fine summary.", &["metric-x"]),
        input("para-b", "deadbeef", "Hash mismatch.", &[]),
        input("para-c", "cccccccc", "Unknown paragraph.", &[]),
        input("para-a", "aaaaaaaa", "Duplicate.", &[]),
        input("para-b", "bbbbbbbb", "   ", &[]),
    ];
    let (ok, refused) = check_records(&inputs, &body);
    assert_eq!(ok.len(), 1);
    assert_eq!(ok[0].para_id, "para-a");
    assert_eq!(refused.len(), 4);
    assert!(refused.iter().any(|r| r.contains("does not match")));
    assert!(
        refused
            .iter()
            .any(|r| r.contains("not an annotatable paragraph"))
    );
    assert!(refused.iter().any(|r| r.contains("duplicate")));
    assert!(refused.iter().any(|r| r.contains("empty summary")));
    // A short prefix is refused too (an 8-char prefix is the minimum the annotator sends).
    let (ok, refused) = check_records(&[input("para-a", "aaa", "x", &[])], &body);
    assert!(ok.is_empty() && refused.len() == 1);
}

#[test]
fn the_import_takes_every_annotatable_role_and_no_other() {
    let db = DbInstance::new("mem", "", "").unwrap();
    paragraphs::ensure_paragraph_schema(&db).unwrap();
    let roles = [
        ("p-body", "body"),
        ("p-abs", "abstract"),
        ("p-cap", "caption"),
        ("p-note", "table-note"),
        ("p-list", "list"),
        ("p-foot", "footnote"),
        ("p-table", "table-text"),
        ("p-ref", "reference"),
        ("p-head", "heading"),
        ("p-fig", "figure-text"),
    ];
    for (i, (pid, role)) in roles.iter().enumerate() {
        db.run_script(
            &format!(
                "?[para_id, document_id, chunk_id, block_idx, page, page_printed, ordinal, byte_start, byte_end, \
                 text_sha256, bbox_json, role, section_path, word_count, derivation_version] <- \
                 [['{pid}', 'doc-1', 'c', {i}, 2, '', {i}, 0, 1, '{i}{i}{i}{i}{i}{i}{i}{i}aa', '', '{role}', '', 20, 't']] \
                 :put doc_paragraphs {{ para_id => document_id, chunk_id, block_idx, page, page_printed, ordinal, \
                 byte_start, byte_end, text_sha256, bbox_json, role, section_path, word_count, derivation_version }}"
            ),
            Default::default(),
            ScriptMutability::Mutable,
        )
        .unwrap();
    }
    let inputs: Vec<AnnotationInput> = roles
        .iter()
        .enumerate()
        .map(|(i, (pid, _))| input(pid, &format!("{i}").repeat(8), "A summary.", &[]))
        .collect();
    let prov = Provenance {
        model: "m".into(),
        prompt_sha256: "p".into(),
        vocab_sha256: "v".into(),
        vocab_status: "provisional".into(),
        run_id: "r".into(),
    };
    let st = import_document(&db, None, "doc-1", &inputs, &prov).unwrap();
    assert_eq!(st.rows_written, 7);
    assert_eq!(st.refused.len(), 3, "{:?}", st.refused);
    assert!(
        st.refused
            .iter()
            .all(|r| r.contains("not an annotatable paragraph"))
    );
}

/// A file holding records of two runs (the original run's, described by the file's
/// top level, and a later pass's, each carrying its own `provenance`) stores each row with the
/// provenance of the record it came from.
#[test]
fn a_records_own_provenance_goes_on_its_row_and_the_others_take_the_files() {
    let db = DbInstance::new("mem", "", "").unwrap();
    paragraphs::ensure_paragraph_schema(&db).unwrap();
    for (i, pid) in ["p-old", "p-new"].iter().enumerate() {
        db.run_script(
            &format!(
                "?[para_id, document_id, chunk_id, block_idx, page, page_printed, ordinal, byte_start, byte_end, \
                 text_sha256, bbox_json, role, section_path, word_count, derivation_version] <- \
                 [['{pid}', 'doc-2', 'c', {i}, 2, '', {i}, 0, 1, '{i}{i}{i}{i}{i}{i}{i}{i}aa', '', 'body', '', 20, 't']] \
                 :put doc_paragraphs {{ para_id => document_id, chunk_id, block_idx, page, page_printed, ordinal, \
                 byte_start, byte_end, text_sha256, bbox_json, role, section_path, word_count, derivation_version }}"
            ),
            Default::default(),
            ScriptMutability::Mutable,
        )
        .unwrap();
    }
    let file_prov = Provenance {
        model: "claude-opus-5-5".into(),
        prompt_sha256: "2fe5d657".into(),
        vocab_sha256: "f115d0ef".into(),
        vocab_status: "locked".into(),
        run_id: "2fe5d657:claude-opus-5-5".into(),
    };
    let pass_prov = Provenance {
        model: "claude-sonnet-5-5".into(),
        prompt_sha256: "aaaa1111".into(),
        vocab_sha256: "bbbb2222".into(),
        vocab_status: "locked".into(),
        run_id: "aaaa1111:claude-sonnet-5-5:retag 2026-10-20T10:00:00Z".into(),
    };
    let inputs = vec![
        input(
            "p-old",
            "00000000",
            "The original run's record.",
            &["metric-x"],
        ),
        AnnotationInput {
            provenance: Some(pass_prov.clone()),
            ..input("p-new", "11111111", "The pass's record.", &["topic-y"])
        },
    ];
    let st = import_document(&db, None, "doc-2", &inputs, &file_prov).unwrap();
    assert_eq!(
        (st.rows_written, st.refused.len(), st.own_provenance),
        (2, 0, 1)
    );
    let out = db
        .run_script(
            "?[para_id, model, prompt_sha256, vocab_sha256, vocab_status, run_id] := \
             *para_annotations{para_id, model, prompt_sha256, vocab_sha256, vocab_status, run_id}",
            Default::default(),
            ScriptMutability::Immutable,
        )
        .unwrap();
    let rows: BTreeMap<String, Provenance> = out
        .rows
        .iter()
        .map(|r| {
            let s = |i: usize| r[i].get_str().unwrap_or("").to_string();
            (
                s(0),
                Provenance {
                    model: s(1),
                    prompt_sha256: s(2),
                    vocab_sha256: s(3),
                    vocab_status: s(4),
                    run_id: s(5),
                },
            )
        })
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows["p-old"], file_prov);
    assert_eq!(rows["p-new"], pass_prov);
}
