//! What the loader makes of the files themselves: one that is there and cannot be read is an error
//! and never the default policy, and the policy says which file chose the PDF engine.

use std::path::PathBuf;

use archon_policy::{PdfNativeEngine, PolicyError, PolicySource, load_policy_from_sources};

const LABELS: [&str; 3] = ["system", "user", "workspace"];

struct Files {
    dir: tempfile::TempDir,
}

impl Files {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        for label in LABELS {
            std::fs::create_dir(dir.path().join(label)).expect("create folder");
        }
        Self { dir }
    }

    fn path(&self, label: &str) -> PathBuf {
        self.dir.path().join(label).join("policy.toml")
    }

    fn write(&self, label: &str, text: &str) {
        std::fs::write(self.path(label), text).expect("write the policy");
    }

    fn sources(&self) -> Vec<PolicySource> {
        let source = |label| PolicySource {
            label,
            path: self.path(label),
        };
        LABELS.map(source).to_vec()
    }
}

#[test]
fn the_policy_says_which_file_chose_the_pdf_engine() {
    let files = Files::new();
    let chosen = || {
        let load = load_policy_from_sources(&files.sources()).expect("the policy loads");
        let pdf = load.policy.docs.pdf;
        (pdf.pdf_native_engine, pdf.pdf_native_engine_from)
    };
    assert_eq!(chosen(), (PdfNativeEngine::Tsv, None));
    // A file that says nothing of the engine chose none.
    files.write("workspace", "[policy.docs.pdf]\nmin_image_bytes = 5\n");
    assert_eq!(chosen(), (PdfNativeEngine::Tsv, None));
    files.write(
        "user",
        "[policy.docs.pdf]\npdf_native_engine = \"hybrid\"\n",
    );
    assert_eq!(
        chosen(),
        (PdfNativeEngine::Hybrid, Some(files.path("user")))
    );
    // The last file that names one wins, also when it names the default.
    files.write(
        "workspace",
        "[policy.docs.pdf]\npdf_native_engine = \"tsv\"\n",
    );
    assert_eq!(
        chosen(),
        (PdfNativeEngine::Tsv, Some(files.path("workspace")))
    );
}

#[test]
fn a_policy_without_files_or_folders_is_the_default() {
    let files = Files::new();
    std::fs::remove_dir(files.dir.path().join("user")).expect("remove the folder");
    // A file where the folder would be: there is no policy in it.
    std::fs::remove_dir(files.dir.path().join("workspace")).expect("remove the folder");
    std::fs::write(files.dir.path().join("workspace"), "a file").expect("write");
    let load = load_policy_from_sources(&files.sources()).expect("the policy loads");
    assert_eq!(load.policy, Default::default());
    assert_eq!(load.missing_sources, LABELS.map(|label| files.path(label)));
}

/// A link that leads nowhere and a folder that may not be entered: there is a policy, and what it
/// forbids is not known.
#[cfg(unix)]
#[test]
fn a_policy_that_cannot_be_reached_is_an_error() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let files = Files::new();
    let refused = |what: &str| {
        let error = load_policy_from_sources(&files.sources()).expect_err(what);
        assert!(matches!(error, PolicyError::Io { .. }), "{what}: {error}");
        let said = error.refusal("/work".as_ref());
        let start = "policy failed to load for workspace /work — refusing to fall back to the default policy: ";
        assert!(said.starts_with(start), "{said}");
        assert!(
            said.contains(files.path("user").to_str().expect("UTF-8")),
            "{said}"
        );
    };
    symlink("nowhere.toml", files.path("user")).expect("link");
    refused("a link to nothing");
    std::fs::remove_file(files.path("user")).expect("remove the link");

    files.write("user", "");
    let folder = files.dir.path().join("user");
    let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode));
    mode(0o000).expect("close the folder");
    // Root may enter any folder.
    if std::fs::metadata(files.path("user")).is_err() {
        refused("a folder that may not be entered");
    }
    mode(0o700).expect("open the folder");
}
