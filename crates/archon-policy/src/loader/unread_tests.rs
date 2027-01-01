//! Tests of the warning on settings that archon does not read: what is named and how, what is
//! never named (every policy in this repository), and how often the line is written.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::super::RawPolicyRoot;
use super::{UnreadSettings, Warner, unread_settings};
use crate::{PdfNativeEngine, PolicyLoad, PolicySource, load_policy_from_sources};

fn unread(raw: &str) -> Vec<String> {
    toml::from_str::<RawPolicyRoot>(raw).expect("the policy loads");
    unread_settings::<RawPolicyRoot>(raw)
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write the policy");
    path
}

fn load(paths: &[&Path]) -> crate::Result<PolicyLoad> {
    let source = |path: &&Path| PolicySource {
        label: "workspace",
        path: path.to_path_buf(),
    };
    load_policy_from_sources(&paths.iter().map(source).collect::<Vec<_>>())
}

#[test]
fn a_table_outside_policy_is_named_with_the_table_that_is_read() {
    assert_eq!(
        unread("[docs.pdf]\npdf_native_engine = \"hybrid\"\n"),
        ["[docs.pdf] (did you mean [policy.docs.pdf]?)"]
    );
    assert_eq!(
        unread("[network]\ndefault = \"allow\"\n[docs.vlm.ollama]\nmodel = \"m\"\n"),
        [
            "[docs.vlm.ollama] (did you mean [policy.docs.vlm.ollama]?)",
            "[network] (did you mean [policy.network]?)"
        ]
    );
}

#[test]
fn an_unknown_key_in_a_known_table_is_named() {
    assert_eq!(
        unread("[policy.docs.pdf]\nscan_detector = \"union\"\npdf_engine = \"tsv\"\n"),
        ["policy.docs.pdf.pdf_engine"]
    );
    assert_eq!(
        unread("pdf_native_engine = \"tsv\"\n"),
        ["pdf_native_engine"]
    );
}

#[test]
fn an_unknown_table_without_a_counterpart_has_no_hint() {
    assert_eq!(unread("[tools]\nshell = true\n"), ["[tools]"]);
    assert_eq!(unread("[docs.epub]\nimages = true\n"), ["[docs.epub]"]);
    assert_eq!(
        unread("[policy.docs.pfd]\nchunker = \"x\"\n"),
        ["[policy.docs.pfd]"]
    );
    // `policy.network.default` is read, but it is a key and not a table.
    assert_eq!(unread("[network.default]\nx = 1\n"), ["[network.default]"]);
    assert_eq!(unread("[empty]\n"), ["[empty]"]);
}

#[test]
fn a_policy_of_known_settings_only_names_nothing() {
    assert!(unread("").is_empty());
    assert!(unread("[policy]\n[policy.docs.pdf]\npdf_native_engine = \"tsv\"\n").is_empty());
}

#[test]
fn the_older_top_level_vlm_table_is_read_and_not_named() {
    let old = "[vlm]\nenabled = true\n[vlm.ollama]\nmodel = \"m\"\n";
    assert!(unread(old).is_empty());
    assert_eq!(unread("[vlm]\nenabld = true\n"), ["vlm.enabld"]);
}

#[test]
fn a_map_whose_keys_the_user_chooses_takes_every_key() {
    // No policy table is such a map today; this holds the rule for the first one that is.
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Root {
        tools: Option<BTreeMap<String, Rule>>,
        sources: Option<Vec<Rule>>,
    }
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Rule {
        allow: Option<bool>,
    }
    let raw = "[tools.Bash]\nallow = true\n[tools.mcp__x]\nallow = false\nalow = true\n\
               [[sources]]\nallow = true\nalow = true\n";
    assert_eq!(
        unread_settings::<Root>(raw),
        ["sources.alow", "tools.mcp__x.alow"]
    );
}

#[test]
fn a_key_with_a_line_end_or_an_escape_sequence_stays_one_plain_line() {
    assert_eq!(
        unread("\"a\\nb\" = 1\n\"\\u001b[2J\" = 1\n"),
        [r#""\u{1b}[2J""#, r#""a\nb""#]
    );
}

#[test]
fn the_line_names_the_file_and_the_settings_and_the_rest_is_used() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "policy.toml",
        "[docs.pdf]\npdf_native_engine = \"hybrid\"\n\
         [policy.docs.pdf]\npdf_native_engine = \"tsv\"\npdf_engine = \"a-value\"\n",
    );
    let load = load(&[&path]).expect("an unknown setting never fails the load");
    assert_eq!(load.policy.docs.pdf.pdf_native_engine, PdfNativeEngine::Tsv);
    let lines: Vec<String> = load.unread_settings.iter().map(|u| u.to_string()).collect();
    assert_eq!(
        lines,
        [format!(
            "{}: this version of archon does not read [docs.pdf] (did you mean \
             [policy.docs.pdf]?), policy.docs.pdf.pdf_engine; the rest of the file is used",
            path.display()
        )]
    );
}

#[test]
fn of_two_files_only_the_one_with_unknown_settings_is_named() {
    let dir = tempfile::tempdir().expect("tempdir");
    let clean = write(
        dir.path(),
        "clean.toml",
        "[policy.web]\nallow_file_uploads = true\n",
    );
    let other = write(
        dir.path(),
        "other.toml",
        "[web]\nallow_file_uploads = true\n",
    );
    let load = load(&[&clean, &other]).expect("both load");
    assert_eq!(
        load.unread_settings,
        [UnreadSettings {
            path: other,
            settings: vec!["[web] (did you mean [policy.web]?)".to_string()],
        }]
    );
}

#[test]
fn a_file_that_is_both_the_user_and_the_workspace_policy_is_named_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("sub")).expect("sub");
    let path = write(dir.path(), "policy.toml", "[web]\n");
    let again = dir.path().join("sub").join("..").join("policy.toml");
    let load = load(&[&path, &again]).expect("loads");
    assert_eq!(load.loaded_sources.len(), 2);
    assert_eq!(load.unread_settings.len(), 1);
}

#[test]
fn a_wrong_value_stays_the_error_it_is() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "policy.toml",
        "[web]\n[policy.docs.pdf]\npdf_native_engine = \"nonsense\"\n",
    );
    let error = load(&[&path])
        .expect_err("an engine archon does not have")
        .to_string();
    assert!(error.contains("unknown variant `nonsense`"), "{error}");
}

#[test]
fn a_file_loaded_again_is_not_warned_of_again_until_it_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("sub")).expect("sub");
    let path = write(dir.path(), "policy.toml", "");
    let file = |path: &Path, setting: &str| UnreadSettings {
        path: path.to_path_buf(),
        settings: vec![setting.to_string()],
    };
    let lines = |out: &[u8]| String::from_utf8_lossy(out).lines().count();
    let mut warner = Warner::new();
    let mut out = Vec::new();
    warner.warn(&file(&path, "[web]"), &mut out);
    warner.warn(&file(&path, "[web]"), &mut out);
    let other_spelling = dir.path().join("sub").join("..").join("policy.toml");
    warner.warn(&file(&other_spelling, "[web]"), &mut out);
    assert_eq!(lines(&out), 1, "{}", String::from_utf8_lossy(&out));
    assert!(out.starts_with(b"warning: "));
    warner.warn(&file(&path, "[docs]"), &mut out);
    assert_eq!(lines(&out), 2, "the file changed");
    // The terminal interface has the screen: the log gets the line, standard error does not.
    warner.screen_taken = true;
    warner.warn(&file(&path, "[network]"), &mut out);
    assert_eq!(lines(&out), 2, "the screen is taken");
}

/// Every policy that this repository shows its users: the example file, the one the init script
/// writes, and each TOML block of the documentation with a policy table in it.
#[test]
fn no_policy_of_this_repository_has_a_setting_that_is_not_read() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let read = |path: &Path| {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    let mut policies = Vec::new();
    let example = root.join(".archon").join("policy.example.toml");
    policies.push((example.clone(), read(&example)));
    let init = root.join("scripts").join("archon-init.sh");
    policies.push((init.clone(), init_script_policy(&read(&init))));
    let mut pages = vec![root.join("README.md")];
    pages_under(&root.join("docs"), &mut pages);
    for page in pages {
        for block in toml_blocks(&read(&page)) {
            if block.lines().any(|l| l.trim().starts_with("[policy.")) {
                policies.push((page.clone(), block));
            }
        }
    }
    assert!(policies.len() > 20, "found only {}", policies.len());
    let mut unread = Vec::new();
    for (path, policy) in &policies {
        if let Err(e) = toml::from_str::<RawPolicyRoot>(policy) {
            unread.push(format!("{}: {e}", path.display()));
        }
        for setting in unread_settings::<RawPolicyRoot>(policy) {
            unread.push(format!("{}: {setting}", path.display()));
        }
    }
    assert!(unread.is_empty(), "{unread:#?}");
}

fn pages_under(dir: &Path, pages: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("docs") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            pages_under(&path, pages);
        } else if path.extension().is_some_and(|e| e == "md") {
            pages.push(path);
        }
    }
}

fn toml_blocks(page: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut block: Option<String> = None;
    for line in page.lines() {
        match &mut block {
            Some(_) if line.trim() == "```" => blocks.extend(block.take()),
            Some(text) => {
                text.push_str(line);
                text.push('\n');
            }
            None if line.trim() == "```toml" => block = Some(String::new()),
            None => {}
        }
    }
    blocks
}

fn init_script_policy(script: &str) -> String {
    let policy: Vec<&str> = script
        .lines()
        .skip_while(|l| !l.contains("cat > \"$POLICY_FILE\""))
        .skip(1)
        .take_while(|l| *l != "EOF")
        .collect();
    assert!(policy.contains(&"[policy.docs.pdf]"), "the script's policy");
    policy.join("\n")
}
