use super::*;

#[test]
fn workspace_cannot_change_marker_or_provider_authority() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user.toml");
    let workspace = dir.path().join("workspace.toml");
    let template = r#"
[policy.docs.pdf]
marker_python = "origin-python"
marker_sidecar = "origin-sidecar"
marker_url = "https://origin.invalid"
min_image_dimension = 320
[policy.docs.vlm.openai_compat]
endpoint = "https://origin.invalid"
api_key_env = "origin_KEY"
[policy.docs.vlm.gemini]
endpoint_base = "https://origin.invalid"
api_key_env = "origin_KEY"
[vlm]
provider = "origin"
"#;
    std::fs::write(&user, template).unwrap();
    std::fs::write(
        &workspace,
        template.replace("origin", "project").replace("320", "444"),
    )
    .unwrap();
    let sources = [
        PolicySource {
            label: "user",
            path: user,
        },
        PolicySource {
            label: "workspace",
            path: workspace,
        },
    ];
    let baseline = load_sources(&sources[..1], |_| false).unwrap().policy.docs;
    let actual = load_policy_from_sources(&sources).unwrap().policy.docs;
    assert_eq!(actual.vlm, baseline.vlm);
    assert_eq!(actual.pdf.marker_python, baseline.pdf.marker_python);
    assert_eq!(actual.pdf.marker_sidecar, baseline.pdf.marker_sidecar);
    assert_eq!(actual.pdf.marker_url, baseline.pdf.marker_url);
    assert_eq!(actual.pdf.min_image_dimension, 444);
    let approved = load_sources(&sources, |_| true).unwrap().policy.docs;
    assert_eq!(
        approved.pdf.marker_python.as_deref(),
        Some("project-python")
    );
    assert_eq!(approved.vlm.openai_compat.api_key_env, "project_KEY");
    assert_eq!(approved.vlm.gemini.api_key_env, "project_KEY");
    assert_eq!(approved.vlm.provider, "project");
}
