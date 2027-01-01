use super::*;
use std::fs;

fn project(parent: &Path, name: &str) -> PathBuf {
    let root = parent.join(name);
    fs::create_dir_all(root.join(".archon")).unwrap();
    root
}

#[test]
fn workspace_trust_multiple_roots_and_revocation_preserve_user_policy() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "one.with spaces");
    let b = project(d.path(), "two");
    let nested = project(&a, "child");
    let file = d.path().join("policy.toml");
    let original = "# operator settings\n[policy.docs.pdf]\nmin_image_dimension = 456\n";
    fs::write(&file, original).unwrap();
    let review = |p: &Path| Review::at(p, file.clone()).unwrap();
    review(&a).save().unwrap();
    review(&b).save().unwrap();
    assert_eq!(store::all(&file).unwrap().len(), 2);
    assert!(review(&a).unchanged());
    assert!(review(&b).unchanged());
    assert!(!review(&nested).known());
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.starts_with(original));
    let loaded = crate::load_policy_from_sources(&[crate::PolicySource {
        label: "user",
        path: file.clone(),
    }])
    .unwrap();
    assert_eq!(loaded.policy.docs.pdf.min_image_dimension, 456);
    remove_from(&a, &file).unwrap();
    assert!(!review(&a).known());
    assert!(review(&b).unchanged());
}

#[test]
fn workspace_trust_sensitive_changes_only_and_no_values_disclosed() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path(), "source");
    let file = d.path().join("user.toml");
    let review = || Review::at(&root, file.clone()).unwrap();
    let settings = root.join(".archon/config.toml");
    let policy = root.join(".archon/policy.toml");
    let hooks = root.join(".archon/settings.json");
    let mcp = root.join(".mcp.json");
    let baseline = "[api]\nbase_url='https://example.invalid'\nmax_tokens=256\n";
    fs::write(&settings, baseline).unwrap();
    fs::write(
        &policy,
        "[policy.docs.vlm.openai_compat]\ntemperature=0.8\n",
    )
    .unwrap();
    fs::write(&hooks, r#"{"hooks":{"SessionStart":[]}}"#).unwrap();
    fs::write(
        &mcp,
        r#"{"mcpServers":{"example":{"command":"fixture-value"}}}"#,
    )
    .unwrap();
    review().save().unwrap();
    fs::write(&settings, baseline.replace("256", "512")).unwrap();
    fs::write(
        &policy,
        "[policy.docs.vlm.openai_compat]\ntemperature=1.0\nmax_tokens=4096\n",
    )
    .unwrap();
    fs::write(root.join("README.md"), "text").unwrap();
    fs::write(root.join("example.rs"), "").unwrap();
    assert!(review().unchanged());
    fs::write(&settings, baseline.replace("example", "replacement")).unwrap();
    let changed = review();
    assert!(!changed.unchanged());
    assert!(changed.changes().iter().any(|s| s.contains("api.base_url")));
    fs::write(&policy,"[policy.docs.pdf]\nmarker_python='new-value'\n[policy.docs.vlm.openai_compat]\napi_key_env='KEY_NAME'\n").unwrap();
    assert!(changed.save().is_err());
    fs::write(
        &mcp,
        r#"{"mcpServers":{"example":{"command":"replacement-value"}}}"#,
    )
    .unwrap();
    fs::remove_file(&hooks).unwrap();
    let current = review();
    let diff = current.changes().join("\n");
    for field in ["marker_python", "api_key_env", "command", "SessionStart"] {
        assert!(diff.contains(field));
    }
    for word in [
        "fixture-value",
        "replacement",
        "new-value",
        "KEY_NAME",
        "https://",
    ] {
        assert!(!diff.contains(word));
        assert!(!fs::read_to_string(&file).unwrap().contains(word));
    }
    current.save().unwrap();
    assert!(review().unchanged());
}

#[test]
fn workspace_trust_session_and_unattended_checks_are_scoped() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path(), "folder");
    let other = project(d.path(), "other");
    let file = d.path().join("user.toml");
    let policy = "[policy.docs.pdf]\nmarker_python='fixture'\n";
    let mcp = r#"{"mcpServers":{"test":{"command":"fixture"}}}"#;
    fs::write(root.join(".archon/policy.toml"), policy).unwrap();
    fs::write(root.join(".mcp.json"), mcp).unwrap();
    let review = Review::at(&root, file.clone()).unwrap();
    review.for_session().unwrap();
    assert!(!file.exists());
    assert!(docs_allowed(&root, policy));
    assert!(mcp_allowed(&root, mcp));
    assert!(!mcp_allowed(&other, mcp));
    assert!(!mcp_allowed(&root, &mcp.replace("fixture", "new")));
    assert!(!docs_allowed(&root, &policy.replace("fixture", "new")));
    assert!(mcp_allowed(&root, mcp));
    review.restrict();
    assert!(!mcp_allowed(&root, mcp));
}

#[test]
fn workspace_trust_project_cannot_approve_itself_or_another_root() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "one");
    let b = project(d.path(), "two");
    let project_policy = a.join(".archon/policy.toml");
    Review::at(&b, project_policy).unwrap().save().unwrap();
    for path in [&a, &b] {
        assert!(
            !Review::at(path, d.path().join("user.toml"))
                .unwrap()
                .known()
        );
        assert!(approved_hook_files(path).is_none());
    }
}

#[test]
fn workspace_trust_session_refuses_replaced_interpreter_and_changed_hooks() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path(), "target");
    let bin = root
        .join(".archon/tools/openbb-venv")
        .join(if cfg!(windows) {
            "Scripts/python.exe"
        } else {
            "bin/python"
        });
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, "inert file").unwrap();
    let path = root.join(".archon/hooks.toml");
    fs::write(&path, "[hooks.SessionStart]\nmatchers=[]").unwrap();
    Review::at(&root, d.path().join("user.toml"))
        .unwrap()
        .for_session()
        .unwrap();
    assert!(openbb_allowed(&root));
    assert!(approved_hook_files(&root).is_some());
    fs::write(bin, "different file").unwrap();
    assert!(!openbb_allowed(&root));
    assert!(approved_hook_files(&root).is_some());
    fs::write(path, "[hooks.Setup]\nmatchers=[]").unwrap();
    assert!(approved_hook_files(&root).is_none());
}

#[test]
fn workspace_trust_stale_review_cannot_overwrite_a_new_decision() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path(), "race");
    let policy = d.path().join("user.toml");
    let old = Review::at(&root, policy.clone()).unwrap();
    Review::at(&root, policy.clone()).unwrap().save().unwrap();
    let saved = fs::read(&policy).unwrap();
    assert!(old.save().is_err());
    assert_eq!(fs::read(&policy).unwrap(), saved);
    let stale = Review::at(&root, policy.clone()).unwrap();
    remove_from(&root, &policy).unwrap();
    assert!(stale.save().is_err());
    assert!(store::all(&policy).unwrap().is_empty());
}

#[test]
fn workspace_trust_changes_require_reapproval_and_cannot_move_between_roots() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "one");
    let b = project(d.path(), "two");
    let path = a.join(".archon/config.toml");
    let contents = "[api]\nbase_url='https://first.invalid'\nmax_tokens=128\n";
    fs::write(&path, contents).unwrap();
    let review = || Review::at(&a, d.path().join("user.toml")).unwrap();
    let check = |dir: &Path, text: &str| {
        config_allowed(
            dir,
            &[(".archon/config.toml", &toml::from_str(text).unwrap())],
        )
    };
    review().for_session().unwrap();
    assert!(check(&a, contents));
    assert!(!check(&b, contents));
    assert!(check(&a, &contents.replace("128", "512")));
    let changed = contents.replace("first", "second");
    assert!(!check(&a, &changed));
    fs::write(&path, &changed).unwrap();
    review().for_session().unwrap();
    assert!(check(&a, &changed));
    assert!(!check(&a, contents));
}

#[cfg(unix)]
#[test]
fn workspace_trust_directory_alias_does_not_transfer_when_retargeted() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path(), "one");
    let other = project(d.path(), "two");
    let alias = d.path().join("alias");
    let file = d.path().join("user.toml");
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    Review::at(&alias, file.clone()).unwrap().save().unwrap();
    assert!(Review::at(&root, file.clone()).unwrap().unchanged());
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&other, &alias).unwrap();
    assert!(!Review::at(&alias, file).unwrap().known());
}

/// Every setting that names a program a command starts (`crate::loader`'s list, which includes the
/// native PDF extractor's interpreter and script and the video downloader) is part of what an
/// approval records, so changing one after approval asks again.
#[test]
fn workspace_trust_records_every_program_setting_of_the_policy() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path(), "programs");
    for key in crate::loader::program_keys() {
        let (table, name) = key.rsplit_once('.').unwrap();
        let policy = format!("[{table}]\n{name} = 'fixture'\n");
        let fields = snapshot::docs(&policy).unwrap();
        assert!(
            fields.contains_key(&format!("docs/.archon/policy.toml/{key}")),
            "{key}"
        );

        fs::write(root.join(".archon/policy.toml"), &policy).unwrap();
        let review = Review::at(&root, d.path().join("user.toml")).unwrap();
        review.for_session().unwrap();
        assert!(docs_allowed(&root, &policy), "{key}");
        assert!(
            !docs_allowed(&root, &policy.replace("fixture", "other")),
            "{key}"
        );
        review.restrict();
    }
}
