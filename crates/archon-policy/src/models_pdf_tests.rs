//! Tests of the native-extraction keys of `[policy.docs.pdf]`: the defaults, the engine's typed
//! values, and the loader's behaviour on the edge policies (keys absent, an unknown engine, an
//! interpreter path that does not exist, the shipped example policy).

use std::path::{Path, PathBuf};

use crate::{
    PdfNativeEngine, PdfPolicy, PolicyError, PolicyLoad, PolicySource, load_policy_from_sources,
};

fn load_one(path: &Path) -> crate::Result<PolicyLoad> {
    load_as("workspace", path)
}

fn load_as(label: &'static str, path: &Path) -> crate::Result<PolicyLoad> {
    load_policy_from_sources(&[PolicySource {
        label,
        path: path.to_path_buf(),
    }])
}

fn write_policy(dir: &tempfile::TempDir, name: &str, body: &str) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, body).expect("write policy file");
    path
}

#[test]
fn default_engine_is_tsv_and_images_stay_on() {
    assert_eq!(PdfNativeEngine::default(), PdfNativeEngine::Tsv);
    let pdf = PdfPolicy::default();
    assert_eq!(pdf.pdf_native_engine, PdfNativeEngine::Tsv);
    assert!(pdf.extract_embedded_images, "images stay on by default");
    assert!(pdf.use_pdf_native_extractor, "native extraction is on");
    assert!(
        !pdf.prefer_marker_for_born_digital,
        "native wins by default"
    );
    assert_eq!(pdf.pdf_native_python, None, "no interpreter pinned");
    assert_eq!(pdf.pdf_native_script, None, "no script pinned");
}

#[test]
fn policy_without_native_keys_keeps_upstream_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write_policy(
        &dir,
        "policy.toml",
        "[policy.docs.pdf]\nchunker = \"token_aware\"\nmin_image_dimension = 200\n",
    );
    let load = load_one(&path).expect("a policy without the native keys loads");
    assert_eq!(load.loaded_sources, vec![path]);
    assert_eq!(load.policy.docs.pdf, PdfPolicy::default());
    assert_eq!(load.policy.docs.pdf.pdf_native_engine.as_str(), "tsv");
}

#[test]
fn without_a_policy_file_the_engine_is_tsv_and_one_line_turns_hybrid_on() {
    let dir = tempfile::tempdir().expect("tempdir");
    let absent = dir.path().join("policy.toml");
    let load = load_one(&absent).expect("no policy file loads the defaults");
    assert_eq!(load.missing_sources, vec![absent]);
    assert_eq!(load.policy.docs.pdf.pdf_native_engine, PdfNativeEngine::Tsv);

    let line = "pdf_native_engine = \"hybrid\"";
    let path = write_policy(&dir, "hybrid.toml", &format!("[policy.docs.pdf]\n{line}\n"));
    let pdf = load_one(&path).expect("loads").policy.docs.pdf;
    let only_the_engine = PdfPolicy {
        pdf_native_engine: PdfNativeEngine::Hybrid,
        pdf_native_engine_from: Some(path),
        ..PdfPolicy::default()
    };
    assert_eq!(pdf, only_the_engine, "the line changes nothing else");
}

#[test]
fn unknown_engine_fails_the_load_naming_allowed_values() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write_policy(
        &dir,
        "policy.toml",
        "[policy.docs.pdf]\npdf_native_engine = \"nonsense\"\n",
    );
    let err = load_one(&path).expect_err("an unknown engine must fail the load");
    let PolicyError::Parse {
        path: err_path,
        message,
    } = &err
    else {
        panic!("expected a parse error, got {err:?}");
    };
    assert_eq!(err_path, &path.display().to_string(), "the file is named");
    for word in ["nonsense", "pdf_native_engine", "hybrid", "tsv", "pymupdf"] {
        assert!(message.contains(word), "{word:?} missing from: {message}");
    }
}

#[test]
fn missing_python_path_is_accepted_by_the_loader() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("no-such-venv").join("bin").join("python");
    assert!(!missing.exists(), "precondition: the interpreter is absent");
    let body = format!(
        "[policy.docs.pdf]\npdf_native_python = {}\n",
        toml::Value::String(missing.display().to_string())
    );
    let path = write_policy(&dir, "policy.toml", &body);
    let load = load_as("user", &path).expect("the loader does not check the interpreter path");
    assert_eq!(
        load.policy.docs.pdf.pdf_native_python,
        Some(missing.display().to_string()),
        "kept verbatim for the resolver to report"
    );
    assert_eq!(load.policy.docs.pdf.pdf_native_engine, PdfNativeEngine::Tsv);
}

#[test]
fn later_source_without_the_engine_keeps_the_earlier_choice() {
    let dir = tempfile::tempdir().expect("tempdir");
    let system = write_policy(
        &dir,
        "system.toml",
        "[policy.docs.pdf]\npdf_native_engine = \"hybrid\"\n",
    );
    let user = write_policy(
        &dir,
        "user.toml",
        "[policy.docs.pdf]\nfigure_region_vlm = false\n",
    );
    let source = |label, path: &PathBuf| PolicySource {
        label,
        path: path.clone(),
    };
    let load = load_policy_from_sources(&[source("system", &system), source("user", &user)])
        .expect("both load");
    assert_eq!(
        load.policy.docs.pdf.pdf_native_engine,
        PdfNativeEngine::Hybrid,
        "a later file that omits the key must not reset it to the default"
    );
    let workspace = write_policy(
        &dir,
        "workspace.toml",
        "[policy.docs.pdf]\npdf_native_engine = \"pymupdf\"\n",
    );
    let load = load_policy_from_sources(&[
        source("system", &system),
        source("user", &user),
        source("workspace", &workspace),
    ])
    .expect("all three load");
    assert_eq!(
        load.policy.docs.pdf.pdf_native_engine,
        PdfNativeEngine::Pymupdf
    );
}

#[test]
fn engine_names_match_serde_and_as_str() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Holder {
        engine: PdfNativeEngine,
    }
    for (engine, name) in [
        (PdfNativeEngine::Hybrid, "hybrid"),
        (PdfNativeEngine::Tsv, "tsv"),
        (PdfNativeEngine::Pymupdf, "pymupdf"),
    ] {
        assert_eq!(engine.as_str(), name);
        let text = toml::to_string(&Holder { engine }).expect("serialize");
        assert_eq!(text.trim(), format!("engine = \"{name}\""));
        let back: Holder = toml::from_str(&text).expect("deserialize");
        assert_eq!(back.engine, engine);
    }
}

#[test]
fn example_policy_shows_upstream_defaults_and_no_absolute_interpreter() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(".archon")
        .join("policy.example.toml");
    let load = load_one(&path).unwrap_or_else(|e| panic!("load {}: {e}", path.display()));
    let pdf = &load.policy.docs.pdf;
    assert_eq!(pdf.pdf_native_engine, PdfNativeEngine::Tsv);
    assert!(pdf.extract_embedded_images);
    assert!(pdf.use_pdf_native_extractor);
    assert_eq!(
        pdf.pdf_native_python, None,
        "the example pins no interpreter"
    );
    assert_eq!(pdf.pdf_native_script, None, "the example pins no script");

    let text = std::fs::read_to_string(&path).expect("read example");
    let set_lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("pdf_native_engine") || l.starts_with("use_pdf_native"))
        .collect();
    assert_eq!(
        set_lines,
        vec![
            "use_pdf_native_extractor = true",
            "pdf_native_engine = \"tsv\""
        ],
        "the example sets the two native defaults explicitly"
    );
    assert!(
        text.contains(".archon/venv-native"),
        "the example names the default venv"
    );
    for line in text.lines().filter(|l| l.contains("pdf_native_python")) {
        let value = line.split('=').nth(1).unwrap_or("").trim();
        assert!(
            !value.starts_with("\"/") && !value.contains(":\\"),
            "the example carries an absolute interpreter path: {line}"
        );
    }
}
