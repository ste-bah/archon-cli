use super::env::default_interpreter;
use super::*;
use archon_ingest_ext::chunk::BlockType;
use archon_ingest_ext::marker::parse_native_str;

fn policy_with(script: Option<String>, enabled: bool) -> PdfPolicy {
    PdfPolicy {
        use_pdf_native_extractor: enabled,
        pdf_native_script: script,
        ..PdfPolicy::default()
    }
}

/// `from_policy` for a policy that must give a source.
fn resolved(p: &PdfPolicy) -> PdfNativeSource {
    match PdfNativeSource::from_policy(p) {
        Ok(Some(src)) => src,
        other => panic!("the policy must give a source: {other:?}"),
    }
}

#[test]
fn from_policy_none_when_disabled() {
    // Even with a valid script configured, the kill switch wins.
    let script = repo_script();
    let p = policy_with(Some(script.to_string_lossy().into_owned()), false);
    assert!(matches!(PdfNativeSource::from_policy(&p), Ok(None)));
}

#[test]
fn from_policy_off_is_silent_even_without_a_script() {
    // Off means off, silently: a missing script is no error while the extractor is off.
    let p = policy_with(Some("/nonexistent/sidecar.py".into()), false);
    assert!(matches!(PdfNativeSource::from_policy(&p), Ok(None)));
}

#[test]
#[serial_test::serial(docs_global_state)] // reads what others set
fn from_policy_errors_naming_a_missing_script() {
    // On with the named script absent returning None, the same value as off, would send
    // born-digital PDFs to flat text with no word; it is an error naming the path instead.
    let p = policy_with(Some("/nonexistent/sidecar.py".into()), true);
    let err = PdfNativeSource::from_policy(&p).expect_err("on, no script: an error");
    let msg = err.to_string();
    assert!(
        msg.contains("pdf_native_script = /nonexistent/sidecar.py (not found)"),
        "names the path looked at: {msg}"
    );
    assert!(
        msg.contains("use_pdf_native_extractor = false"),
        "names the way to turn it off: {msg}"
    );
}

#[test]
#[serial_test::serial(docs_global_state)] // reads what others set
fn from_policy_errors_on_a_policy_path_that_is_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let named = dir.path().to_string_lossy().into_owned();
    let p = policy_with(Some(named.clone()), true);
    let err = PdfNativeSource::from_policy(&p).expect_err("a directory is no script");
    let msg = err.to_string();
    let want = format!("pdf_native_script = {named} (is a directory)");
    assert!(msg.contains(&want), "got: {msg}");
}

#[test]
fn find_script_lists_every_place_looked_when_nothing_is_there() {
    // Nothing named and no development checkout above the executable. The error lists the
    // variable and the four directories above the executable, each with what was there; the
    // current directory is not an input.
    let dir = tempfile::tempdir().unwrap();
    let exe_path = dir.path().join("w/target/debug/deps/test-bin");
    let exe = Some(exe_path.as_path());
    let found = locate::find_script(None, None, exe);
    let searched = found.expect_err("nothing to find");
    assert_eq!(searched.len(), 5, "{searched:#?}");
    assert_eq!(searched[0], "ARCHON_PDF_NATIVE_SCRIPT (unset)");
    let deps = exe_path.parent().unwrap().join(locate::SCRIPT_REL);
    assert_eq!(searched[1], format!("{} (not found)", deps.display()));
    let top = dir.path().join("w").join(locate::SCRIPT_REL);
    assert_eq!(searched[4], format!("{} (not found)", top.display()));
}

#[test]
fn find_script_finds_the_checkout_above_the_executable() {
    // target/debug/archon two levels below a checkout holding Cargo.toml and scripts/: a
    // development build, found, no error.
    let dir = tempfile::tempdir().unwrap();
    let script = stand_in_checkout(dir.path());
    let exe_path = dir.path().join("target/debug/archon");
    let exe = Some(exe_path.as_path());
    let found = locate::find_script(None, None, exe);
    assert_eq!(
        found,
        Ok((script, locate::ScriptSource::DevelopmentCheckout))
    );
}

/// A stand-in script at `<root>/scripts/archon_pdf_native_sidecar.py`; its path.
fn stand_in_script(root: &Path) -> PathBuf {
    let script = root.join(locate::SCRIPT_REL);
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "# stand-in\n").unwrap();
    script
}

/// A stand-in development checkout at `root` (a `Cargo.toml` and the script); the script's path.
fn stand_in_checkout(root: &Path) -> PathBuf {
    let script = stand_in_script(root);
    std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
    script
}

#[test]
fn find_script_walk_above_the_executable_is_bounded_and_needs_a_manifest() {
    // The walk looks at most four directories above the executable: a checkout five up is not
    // found, four up is; each directory is named once. A directory holding the script without a
    // Cargo.toml is named as not a development checkout and passed over.
    let dir = tempfile::tempdir().unwrap();
    let script = stand_in_checkout(dir.path());
    let exe_path = dir.path().join("a/b/c/d/archon");
    let searched = locate::find_script(None, None, Some(&exe_path)).expect_err("out of reach");
    let want: Vec<String> = std::iter::once("ARCHON_PDF_NATIVE_SCRIPT (unset)".to_string())
        .chain(
            exe_path
                .ancestors()
                .skip(1)
                .take(4)
                .map(|d| format!("{} (not found)", d.join(locate::SCRIPT_REL).display())),
        )
        .collect();
    assert_eq!(searched, want);
    let four_up = dir.path().join("a/b/c/archon");
    let found = locate::find_script(None, None, Some(&four_up));
    assert_eq!(
        found,
        Ok((script, locate::ScriptSource::DevelopmentCheckout))
    );

    let other = tempfile::tempdir().unwrap();
    let install = other.path().join("install");
    let shipped = stand_in_script(&install);
    let exe = install.join("bin/archon");
    let searched = locate::find_script(None, None, Some(&exe)).expect_err("no manifest");
    let want = format!(
        "{} (no Cargo.toml beside it: not a development checkout)",
        shipped.display()
    );
    assert!(searched.contains(&want), "{searched:#?}");
}

#[test]
fn the_script_lookup_reads_no_build_time_path() {
    // A build-time path (the crate's manifest directory) would bake the build host's home path
    // into the binary; the lookup is the executable's only.
    let src = include_str!("pdf_native_script.rs");
    for baked in ["CARGO_MANIFEST_DIR", "env!(", "file!("] {
        assert!(!src.contains(baked), "pdf_native_script.rs reads {baked}");
    }
}

#[test]
fn find_script_reports_a_named_path_that_is_wrong() {
    // A path named in the environment is the only place looked: a wrong one is reported, never
    // passed over for the development checkout's script. The policy's path comes before it.
    let dir = tempfile::tempdir().unwrap();
    let script = stand_in_checkout(dir.path());
    let exe_path = dir.path().join("target/debug/archon");
    let exe = Some(exe_path.as_path());
    let found = locate::find_script(None, None, exe);
    let dev = locate::ScriptSource::DevelopmentCheckout;
    assert_eq!(found, Ok((script.clone(), dev)));
    let gone = dir.path().join("gone.py");
    let found = locate::find_script(None, Some(gone.clone()), exe);
    let want = format!("ARCHON_PDF_NATIVE_SCRIPT={} (not found)", gone.display());
    assert_eq!(found, Err(vec![want]));
    let policy = dir.path().to_str().unwrap();
    let found = locate::find_script(Some(policy), Some(script.clone()), exe);
    let want = format!("pdf_native_script = {policy} (is a directory)");
    assert_eq!(found, Err(vec![want]));
    let found = locate::find_script(None, Some(script.clone()), None);
    assert_eq!(found, Ok((script, locate::ScriptSource::Environment)));
}

/// The checked-in sidecar, located relative to this crate (works under `cargo test`
/// from any workspace member).
fn repo_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/archon_pdf_native_sidecar.py")
}

#[tokio::test]
async fn sidecar_failure_surfaces_as_error() {
    let src = PdfNativeSource {
        python: default_interpreter().into(),
        script: PathBuf::from("/nonexistent/archon_pdf_native_sidecar.py"),
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    assert!(src.blocks_for(Path::new("x.pdf")).await.is_err());
}

#[tokio::test]
async fn sidecar_nonzero_exit_surfaces_as_error() {
    // A real sidecar pointed at a missing PDF exits 3 → Err (caller falls back).
    let script = repo_script();
    assert!(script.is_file(), "sidecar script missing from scripts/");
    let src = PdfNativeSource {
        python: default_interpreter().into(),
        script,
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    let err = src
        .blocks_for(Path::new("/nonexistent/document.pdf"))
        .await
        .expect_err("missing pdf must error");
    let msg = format!("{err}");
    assert!(msg.contains("pdf-native"), "got: {msg}");
}

#[tokio::test]
async fn fake_sidecar_output_parses_to_blocks() {
    // Contract test without a PDF: a stand-in "sidecar" that prints a Marker-format
    // tree exercises the spawn → stdout → parse_native_str pipeline end to end.
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake_native.py");
    std::fs::write(
        &script,
        r#"import json, sys
tree = {"block_type": "Document", "children": [{
    "block_type": "Page", "id": "/page/0/Page/0", "bbox": [0, 0, 612, 792],
    "children": [
        {"block_type": "SectionHeader", "id": "/page/0/SectionHeader/0",
         "html": "<h2>Intro</h2>", "bbox": [70.65, 87.39, 272.83, 106.14], "children": []},
        {"block_type": "Text", "id": "/page/0/Text/1",
         "html": "<p>A native-coordinate paragraph.</p>",
         "bbox": [70.65, 113.47, 496.58, 215.62], "children": []}
    ]}]}
print(json.dumps(tree))
"#,
    )
    .unwrap();
    let src = PdfNativeSource {
        python: default_interpreter().into(),
        script,
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    let blocks = src
        .blocks_for(Path::new("ignored.pdf"))
        .await
        .unwrap()
        .expect("blocks present");
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].block_type, BlockType::SectionHeader);
    assert_eq!(blocks[0].text, "Intro");
    assert_eq!(blocks[0].page, 1, "/page/0/ → 1-indexed page 1");
    assert_eq!(blocks[1].bbox, [70.65, 113.47, 496.58, 215.62]);
}

#[tokio::test]
async fn empty_tree_yields_none() {
    // An image-only PDF produces pages but no leaf blocks → Ok(None), caller falls back.
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("empty_native.py");
    std::fs::write(
        &script,
        r#"print('{"block_type": "Document", "children": []}')"#,
    )
    .unwrap();
    let src = PdfNativeSource {
        python: default_interpreter().into(),
        script,
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    assert!(
        src.blocks_for(Path::new("ignored.pdf"))
            .await
            .unwrap()
            .is_none()
    );
}

/// A stand-in sidecar that prints `tree` whatever PDF it is given.
fn printing(dir: &Path, tree: &str) -> PdfNativeSource {
    let script = dir.join("printing_native.py");
    std::fs::write(&script, format!("print({tree:?})\n")).unwrap();
    PdfNativeSource {
        python: default_interpreter().into(),
        script,
        engine: archon_policy::PdfNativeEngine::Tsv,
    }
}

#[tokio::test]
async fn a_tree_with_a_kind_this_binary_does_not_know_is_refused_not_a_fallback() {
    // The block was passed over with its words; now the error is a Validation (the
    // caller fails the document), naming the PDF, the kind and the block. Malformed output stays a
    // Storage error (the caller falls back), as before.
    let dir = tempfile::tempdir().unwrap();
    let tree = r#"{"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/1/Page/1", "children": [
        {"block_type": "Text", "id": "/page/1/Text/0", "html": "<p>Kept.</p>", "bbox": [1, 2, 3, 4]},
        {"block_type": "MadeUpKind", "id": "/page/1/MadeUpKind/1", "html": "<p>Lost words.</p>", "bbox": [1, 5, 3, 8]}]}]}"#;
    let err = printing(dir.path(), tree)
        .blocks_for(Path::new("some.pdf"))
        .await
        .expect_err("refused");
    let DocsError::Validation { message } = err else {
        panic!("not a Validation error: {err:?}");
    };
    assert_eq!(
        message,
        "pdf-native sidecar: the output is not what this archon reads: some.pdf: pdf-native \
         sidecar wrote a block of kind \"MadeUpKind\" that this archon does not know (block /page/1/MadeUpKind/1, page 2: \"Lost words.\"); its words are not dropped, the \
         document fails: build archon from the sidecar's commit, or teach \
         crates/archon-ingest-ext/src/marker.rs the kind"
    );
    let err = printing(dir.path(), "{not json")
        .blocks_for(Path::new("some.pdf"))
        .await
        .expect_err("not json");
    assert!(
        matches!(&err, DocsError::Storage { message } if message.starts_with("pdf-native json parse failed")),
        "{err:?}"
    );
}

#[tokio::test]
async fn real_sidecar_selftest_fixture_roundtrip() {
    // Gate: the REAL sidecar's --selftest output parses to ≥ 1 block with a
    // non-zero bbox. Runs the actual python script with the platform's default interpreter
    // (`python` on Windows, `python3` elsewhere); no interpreter is a failure, never a skip.
    let script = repo_script();
    assert!(script.is_file(), "sidecar script missing from scripts/");
    let out = tokio::process::Command::new(default_interpreter())
        .arg(&script)
        .arg("--selftest")
        .output()
        .await
        .expect("the default interpreter runs");
    assert!(
        out.status.success(),
        "selftest failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // the walk the native route uses: every kind of the selftest tree is known
    let blocks = parse_native_str(&String::from_utf8(out.stdout).unwrap()).unwrap();
    assert!(!blocks.is_empty(), "selftest emits blocks");
    assert!(
        blocks
            .iter()
            .all(|b| b.bbox[2] > b.bbox[0] && b.bbox[3] > b.bbox[1]),
        "all selftest bboxes non-degenerate"
    );
    // The selftest's known landmarks survive the full pipeline into Rust blocks.
    assert!(
        blocks
            .iter()
            .any(|b| b.block_type == BlockType::SectionHeader
                && b.text.contains("Native Extraction"))
    );
    assert!(
        blocks
            .iter()
            .any(|b| b.text.contains("analysis of position")),
        "de-hyphenation visible from Rust"
    );
    assert!(
        blocks.iter().any(|b| b.text.starts_with("[TABLE]")),
        "grid detected and gated into a [TABLE] chunk by is_real_table"
    );
}

#[test]
fn command_args_carry_the_policy_engine() {
    // the policy's pdf_native_engine reaches the sidecar as --engine. Unset is
    // `tsv`, and `hybrid` and `pymupdf` are selectable by policy.
    let script = repo_script();
    let mut p = policy_with(Some(script.to_string_lossy().into_owned()), true);
    for (engine, name) in [
        (archon_policy::PdfNativeEngine::Hybrid, "hybrid"),
        (archon_policy::PdfNativeEngine::Tsv, "tsv"),
        (archon_policy::PdfNativeEngine::Pymupdf, "pymupdf"),
    ] {
        p.pdf_native_engine = engine;
        let src = resolved(&p);
        let args: Vec<String> = src
            .command_args(Path::new("/x/a.pdf"))
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[1..], ["/x/a.pdf", "--engine", name]);
        assert_eq!(src.engine_label(), name);
    }
}

// unix-only: Windows has no signals (`killed_by_signal` is false there, so nothing is
// retried), and the stand-in sidecar is a `sh` script.
#[cfg(unix)]
#[tokio::test]
async fn a_sidecar_killed_by_a_signal_is_retried_once() {
    // first run segfaults (the shell kills itself with SIGSEGV), second run succeeds.
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran-once");
    let script = dir.path().join("flaky.sh");
    let tree = r#"{"block_type":"Document","children":[{"block_type":"Page","id":"/page/0/Page/0","bbox":[0,0,612,792],"children":[{"block_type":"Text","id":"/page/0/Text/0","bbox":[72,72,540,100],"html":"<p>Recovered on the retry.</p>","children":[]}]}]}"#;
    std::fs::write(
        &script,
        format!(
            "if [ -e '{m}' ]; then printf '%s' '{tree}'; exit 0; fi\ntouch '{m}'\nkill -SEGV $$\n",
            m = marker.display()
        ),
    )
    .unwrap();
    let src = PdfNativeSource {
        python: crate::test_exec::sh_interpreter(dir.path()),
        script: script.clone(),
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    let blocks = src
        .blocks_for(Path::new("ignored.pdf"))
        .await
        .expect("the retry succeeds");
    assert!(marker.exists(), "the first run happened");
    assert_eq!(blocks.expect("blocks").len(), 1);

    // a plain non-zero exit is a real failure: no retry, the error is immediate
    let fail = dir.path().join("fail.sh");
    let count = dir.path().join("count");
    std::fs::write(
        &fail,
        format!("echo x >> '{c}'\nexit 3\n", c = count.display()),
    )
    .unwrap();
    let src = PdfNativeSource {
        python: crate::test_exec::sh_interpreter(dir.path()),
        script: fail,
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    assert!(src.blocks_for(Path::new("ignored.pdf")).await.is_err());
    assert_eq!(
        std::fs::read_to_string(&count).unwrap().lines().count(),
        1,
        "no retry on a plain exit"
    );

    // a signal on both attempts reports both
    let always = dir.path().join("always.sh");
    std::fs::write(&always, "kill -SEGV $$\n").unwrap();
    let src = PdfNativeSource {
        python: crate::test_exec::sh_interpreter(dir.path()),
        script: always,
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    let err = src
        .blocks_for(Path::new("ignored.pdf"))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("retry:"), "both attempts named: {err}");
}

#[test]
fn only_the_clipped_text_record_lines_are_relayed_each_whole() {
    // a successful run's stderr is otherwise dropped; its record lines (and nothing else) reach the run's log.
    let fan = r#"pdf-native clipped-text record: {"pdf": "./corpus/Fan (2021).pdf", "filtered": [], "glyphs": 0, "words": 0, "fallbacks": [{"reason": "clip_copy_differs", "pages": [8]}]}"#;
    let dewi = r#"pdf-native clipped-text record: {"pdf": "./corpus/Dewi, Hyönä (2022).pdf", "filtered": [3, 8], "glyphs": 912, "words": 140, "fallbacks": []}"#;
    let stderr = format!(
        "pdf-native: layout tables: {{'tables': 2}}\n\
         pdf-native: clipped text: {{'clip_copy_differs': 1}}\n\
         {fan}\n\
         pdf-native: engine=hybrid\n\
         {dewi}\r\n\
         pdf-native clipped-text record:no space, no record\n  {fan}\n"
    );
    let mut sink = Vec::new();
    assert_eq!(relay_lines(stderr.as_bytes(), &mut sink), 2);
    assert_eq!(String::from_utf8(sink).unwrap(), format!("{fan}\n{dewi}\n"));

    // a PDF with neither clipped text nor a fallback: its sidecar writes no record, and nothing is relayed
    let mut sink = Vec::new();
    assert_eq!(relay_lines(b"pdf-native: engine=hybrid\n", &mut sink), 0);
    assert!(sink.is_empty());
}

#[test]
fn the_sidecar_writes_the_record_lines_rust_relays() {
    // the prefix is one string on both sides of the pipe; a change to either fails here, not in a rebuild's gate.
    // It is defined in the sidecar package's clipped_text module.
    let module = repo_script()
        .with_file_name("archon_pdf_native")
        .join("clipped_text.py");
    let script = std::fs::read_to_string(module).expect("the sidecar's clipped_text module");
    let want = format!("CLIP_RECORD = \"{CLIPPED_TEXT_RECORD}\"");
    assert!(script.contains(&want), "the sidecar defines {want}");
}

#[path = "pdf_native_source_env_tests.rs"]
mod env;
