//! Who may name a program that archon runs: the system's and the user's policy file, and never the
//! file of the project folder archon is started in, however the files are merged, unless the user
//! approved that folder (`archon_policy::workspace`; these tests approve none).

use std::path::PathBuf;

use archon_policy::{
    EffectivePolicy, PdfNativeEngine, PolicyLoad, PolicySource, load_policy_from_sources,
};

/// A full path on this platform.
fn full(name: &str) -> String {
    let root = if cfg!(windows) { "C:\\own" } else { "/own" };
    PathBuf::from(root).join(name).display().to_string()
}

struct Files {
    dir: tempfile::TempDir,
    sources: Vec<PolicySource>,
}

impl Files {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
            sources: Vec::new(),
        }
    }

    fn with(mut self, label: &'static str, text: &str) -> Self {
        let path = self.dir.path().join(format!("{label}.toml"));
        std::fs::write(&path, text).expect("write the policy");
        self.sources.push(PolicySource { label, path });
        self
    }

    fn load(&self) -> PolicyLoad {
        load_policy_from_sources(&self.sources).expect("the policy loads")
    }
}

/// The five settings that name a program, as `policy` has them.
fn programs(policy: &EffectivePolicy) -> [Option<&str>; 5] {
    let pdf = &policy.docs.pdf;
    [
        pdf.pdf_native_python.as_deref(),
        pdf.pdf_native_script.as_deref(),
        pdf.marker_python.as_deref(),
        pdf.marker_sidecar.as_deref(),
        Some(&policy.video.acquire.external_downloader_bin),
    ]
}

/// A policy that names `program` in each of them.
fn naming(program: &str) -> String {
    format!(
        "[policy.docs.pdf]\npdf_native_python = '{program}'\npdf_native_script = '{program}'\n\
         marker_python = '{program}'\nmarker_sidecar = '{program}'\n\
         [policy.video.acquire]\nexternal_downloader_bin = '{program}'\n"
    )
}

const BUILT_IN: [Option<&str>; 5] = [None, None, None, None, Some("yt-dlp")];

/// Without an approval the project's file chooses no Marker service either (upstream's workspace
/// approval), and keeps its other settings.
#[test]
fn a_project_s_policy_names_no_program_and_keeps_its_other_settings() {
    let text = naming(&full("tool")).replace(
        "[policy.docs.pdf]\n",
        "[policy.docs.pdf]\npdf_native_engine = \"hybrid\"\nmarker_device = \"cpu\"\n\
         marker_url = \"http://127.0.0.1:8010\"\n",
    );
    let policy = Files::new().with("workspace", &text).load().policy;
    assert_eq!(programs(&policy), BUILT_IN);
    let pdf = &policy.docs.pdf;
    assert_eq!(pdf.pdf_native_engine, PdfNativeEngine::Hybrid);
    assert_eq!(pdf.marker_device.as_deref(), Some("cpu"));
    assert_eq!(pdf.marker_url, None);
}

#[test]
fn the_programs_of_the_user_and_of_the_system_stay_what_they_chose() {
    let (system, user, project) = (full("system"), full("user"), full("project"));
    let own = Files::new()
        .with("system", &naming(&system))
        .with("workspace", &naming(&project));
    assert_eq!(programs(&own.load().policy), [Some(system.as_str()); 5]);

    let mut both = own.with("user", &naming(&user));
    both.sources.swap(1, 2);
    assert_eq!(programs(&both.load().policy), [Some(user.as_str()); 5]);
    // Whatever the order of the files: the project's is never the one that chooses.
    both.sources.rotate_left(2);
    assert_eq!(both.sources[0].label, "workspace");
    assert_eq!(programs(&both.load().policy), [Some(user.as_str()); 5]);
}

/// A relative path in the user's own file is looked up in the folder archon is started in, so it
/// would be the project folder that fills it.
#[test]
fn a_relative_path_in_the_user_s_policy_names_no_program() {
    for relative in ["tools/python", "./python", "../python"] {
        let policy = Files::new().with("user", &naming(relative)).load().policy;
        assert_eq!(programs(&policy), BUILT_IN, "{relative}");
    }
    // A bare name is a command on the PATH. For a script it is a file of the current folder.
    let policy = Files::new().with("user", &naming("tool")).load().policy;
    let bare = Some("tool");
    assert_eq!(programs(&policy), [bare, None, bare, None, bare]);
}
