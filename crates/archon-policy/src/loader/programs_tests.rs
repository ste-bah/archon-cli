use std::path::{Path, PathBuf};

use super::super::{load_sources, read_sources};
use super::{
    Kind, PROGRAMS, ProgramUse, is_own, is_the_same_everywhere, policy_to_run, relative_program,
};
use crate::{PolicyError, PolicySource};

fn source(label: &'static str, path: &Path) -> PolicySource {
    PolicySource {
        label,
        path: path.to_path_buf(),
    }
}

/// A user's file and a project's, with these texts.
fn two(dir: &tempfile::TempDir, user: &str, project: &str) -> Vec<PolicySource> {
    ["user", "workspace"]
        .into_iter()
        .zip([user, project])
        .map(|(label, text)| {
            let path = dir.path().join(format!("{label}.toml"));
            std::fs::write(&path, text).expect("write the policy");
            source(label, &path)
        })
        .collect()
}

fn refused(sources: &[PolicySource]) -> Vec<String> {
    let load = read_sources(sources).expect("the policies load");
    let refused = load.refused_programs.iter();
    refused.map(ToString::to_string).collect()
}

/// A full path on this platform, as TOML writes it.
fn full() -> String {
    let root = if cfg!(windows) { "C:\\own" } else { "/own" };
    format!("'{}'", Path::new(root).join("python").display())
}

#[test]
fn the_message_names_the_file_the_setting_and_where_it_belongs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = format!("[policy.docs.pdf]\npdf_native_python = {}\n", full());
    let sources = two(&dir, "", &project);
    let [said] = &refused(&sources)[..] else {
        panic!("one setting is refused");
    };
    for part in [
        sources[1].path.to_str().expect("UTF-8"),
        "policy.docs.pdf.pdf_native_python is not used",
        sources[0].path.to_str().expect("UTF-8"),
        "or set ARCHON_PDF_NATIVE_PYTHON",
        "Delete it from this file",
        "scripts/install-system-deps.sh --with-pdf-native",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
}

#[test]
fn a_relative_path_of_the_user_s_is_refused_with_the_reason() {
    let dir = tempfile::tempdir().expect("tempdir");
    let user = "[policy.docs.pdf]\npdf_native_script = \"sidecar.py\"\n";
    let [said] = &refused(&two(&dir, user, ""))[..] else {
        panic!("one setting is refused");
    };
    assert!(said.contains("user.toml"), "{said}");
    assert!(said.contains("Write the full path"), "{said}");

    // A program named by an environment variable is refused with the same words.
    let variable = "ARCHON_PDF_NATIVE_PYTHON";
    let same = relative_program(variable, "tools/python".as_ref()).expect("refused");
    let words = |said: &str| {
        said.split_once(" is not used: ")
            .map(|(_, why)| why.to_string())
    };
    assert_eq!(words(&same), words(said));
    assert!(same.starts_with(variable), "{same}");
    assert_eq!(relative_program(variable, "python3.12".as_ref()), None);
}

/// A project's file may repeat what is chosen already; the template of a new project names the
/// built-in downloader.
#[test]
fn a_value_that_chooses_nothing_new_goes_without_a_word() {
    let dir = tempfile::tempdir().expect("tempdir");
    let own = format!("[policy.docs.pdf]\npdf_native_python = {}\n", full());
    let template = "[policy.video.acquire]\nexternal_downloader_bin = \"yt-dlp\"\n";
    let sources = two(&dir, &own, &format!("{own}{template}"));
    assert_eq!(refused(&sources), [""; 0]);

    // Nor does the template put the built-in one in place of the user's.
    let mine = "[policy.video.acquire]\nexternal_downloader_bin = \"my-downloader\"\n";
    let load = read_sources(&two(&dir, mine, template)).expect("the policies load");
    let downloader = load.policy.video.acquire.external_downloader_bin;
    assert_eq!(downloader, "my-downloader");
    assert_eq!(load.refused_programs, []);
}

#[test]
fn a_command_stops_for_the_programs_it_would_run_and_for_no_other() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = format!(
        "[policy.video.acquire]\nexternal_downloader_bin = {}\n",
        full()
    );
    let load = read_sources(&two(&dir, "", &video)).expect("the policies load");
    policy_to_run(load.clone(), ProgramUse::Documents).expect("documents need no downloader");
    let error = policy_to_run(load, ProgramUse::Video).expect_err("the downloader is refused");
    let PolicyError::ProgramsRefused { refused } = &error else {
        panic!("{error}");
    };
    let key = "policy.video.acquire.external_downloader_bin";
    assert_eq!(refused.iter().map(|r| r.key).collect::<Vec<_>>(), [key]);
    assert!(error.to_string().contains(key), "{error}");
}

/// The workspace approval (`crate::workspace`) and this module's rule together: a project file
/// that the user approved names programs as the user's own file does, so a full path is used and a
/// relative one is refused with its reason; a project file that is not approved names none.
#[test]
fn an_approved_project_file_names_programs_as_the_user_s_own_file_does() {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = format!(
        "[policy.docs.pdf]\npdf_native_python = {}\npdf_native_script = \"sidecar.py\"\n",
        full()
    );
    let sources = two(&dir, "", &project);
    let python = full().trim_matches('\'').to_string();

    let approved = load_sources(&sources, |_| true).expect("the policies load");
    let pdf = &approved.policy.docs.pdf;
    assert_eq!(pdf.pdf_native_python.as_deref(), Some(python.as_str()));
    assert_eq!(pdf.pdf_native_script, None);
    let [said] = &approved.refused_programs[..] else {
        panic!("only the relative script is refused");
    };
    assert_eq!(said.key, "policy.docs.pdf.pdf_native_script");
    assert!(said.to_string().contains("Write the full path"), "{said}");

    let not_approved = load_sources(&sources, |_| false).expect("the policies load");
    let pdf = &not_approved.policy.docs.pdf;
    assert_eq!(
        (&pdf.pdf_native_python, &pdf.pdf_native_script),
        (&None, &None)
    );
    let keys: Vec<_> = not_approved
        .refused_programs
        .iter()
        .map(|r| r.key)
        .collect();
    let both = [
        "policy.docs.pdf.pdf_native_python",
        "policy.docs.pdf.pdf_native_script",
    ];
    assert_eq!(keys, both);
    let said = not_approved.refused_programs[0].to_string();
    assert!(said.contains("a project folder does not choose"), "{said}");
}

#[test]
fn the_user_s_file_is_known_by_whichever_way_it_is_reached() {
    let home = tempfile::tempdir().expect("tempdir");
    let file = home.path().join("policy.toml");
    std::fs::write(&file, "").expect("write the policy");
    let user = source("user", &file);
    let by_detour = home.path().join(".").join("policy.toml");
    let workspace = source("workspace", &by_detour);
    assert!(is_own(&workspace, &[user.clone(), workspace.clone()]));

    let other = home.path().join("project.toml");
    std::fs::write(&other, "").expect("write the policy");
    let workspace = source("workspace", &other);
    assert!(!is_own(&workspace, &[user, workspace.clone()]));
}

/// Without a home folder, and for the system's file on Windows, where `/etc` is a folder of the
/// current drive, the path depends on where archon is started.
#[test]
fn a_policy_file_that_is_looked_up_from_the_current_folder_is_nobody_s_own() {
    let user = source("user", Path::new(".archon/policy.toml"));
    assert!(!is_own(&user, std::slice::from_ref(&user)));
    let system = source("system", Path::new("/etc/archon/policy.toml"));
    let own = is_own(&system, std::slice::from_ref(&system));
    assert_eq!(own, !cfg!(windows));
}

#[test]
fn the_same_program_in_every_folder() {
    let command = |value| is_the_same_everywhere(value, Kind::Command);
    assert!(command("python3"));
    for relative in ["", ".", "..", "./python3", "bin/python3", "~/bin/python3"] {
        assert!(!command(relative), "{relative:?}");
    }
    assert!(!is_the_same_everywhere("sidecar.py", Kind::File));
    if cfg!(windows) {
        assert!(command(r"C:\Program Files\Python\python.exe"));
        for relative in [r"\python.exe", "C:python.exe", r"bin\python.exe"] {
            assert!(!command(relative), "{relative}");
        }
    } else {
        assert!(command("/opt/a folder/python3"));
    }
}

/// A setting added to the loader whose name says that it holds a program has to be in the list.
#[test]
fn every_setting_that_is_named_like_a_program_is_in_the_list() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for file in ["loader.rs", "loader/loader_docs.rs", "video.rs"] {
        let text = std::fs::read_to_string(src.join(file)).expect("read the source");
        for line in text.lines() {
            let Some((name, "Option<String>,")) = line.trim().split_once(": ") else {
                continue;
            };
            let ends = [
                "_python", "_script", "_sidecar", "_bin", "_command", "_path",
            ];
            if ends.iter().any(|end| name.ends_with(end)) {
                found.push(name.to_string());
            }
        }
    }
    found.sort();
    let mut listed: Vec<_> = PROGRAMS
        .iter()
        .map(|p| p.key.rsplit('.').next().expect("a name").to_string())
        .collect();
    listed.sort();
    assert_eq!(found, listed);
}

/// On Windows `\tools\a.exe` lies on whichever drive is the current one. Elsewhere a path with a
/// root is a full path.
#[test]
fn a_path_from_the_root_of_no_drive_is_refused_with_words_of_its_own() {
    let said = relative_program("ARCHON_A_BIN", "/tools/a.exe".as_ref());
    if cfg!(windows) {
        let said = said.expect("not a full path");
        assert!(said.contains("names no drive"), "{said}");
        assert!(!said.contains("relative path"), "{said}");
    } else {
        assert_eq!(said, None);
    }
    let said = relative_program("ARCHON_A_BIN", "tools/a.exe".as_ref()).expect("relative");
    assert!(said.contains("relative path"), "{said}");
}
