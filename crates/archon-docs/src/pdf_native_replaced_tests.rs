//! What archon does with whatever stands where its copy of the PDF reader belongs, and what it says
//! of it: one line from the run that replaced it, and no copy through a link.

use std::path::{Path, PathBuf};

use super::super::{PdfNativeSource, env};
use super::{RUN_DIR_REL, SCRIPT_REL, embedded, materialise_embedded_to, resolve_sourced};

/// Writes the copy below `cwd` as a run does; its folder, and what the run said.
fn place(cwd: &Path) -> Result<(PathBuf, String), String> {
    let mut said = Vec::new();
    let script = materialise_embedded_to(&mut said, &cwd.join(RUN_DIR_REL))?;
    let folder = script.parent().unwrap().to_path_buf();
    Ok((folder, String::from_utf8(said).unwrap()))
}

/// A workspace where the copy was written once, and the folder of the copy.
fn workspace() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let (folder, said) = place(dir.path()).unwrap();
    assert_eq!(said, "");
    (dir, folder)
}

#[test]
fn pdf_native_of_runs_that_start_together_the_one_that_replaced_the_folder_says_so() {
    // Several rounds: which run is first is chance.
    for round in 0..20 {
        let (dir, folder) = workspace();
        std::fs::write(folder.join("notes.txt"), "not of the set").unwrap();
        let start = std::sync::Barrier::new(6);
        let lines: Vec<String> = std::thread::scope(|s| {
            let run = || {
                start.wait();
                let (copy, said) = place(dir.path()).unwrap();
                // What a run was given stays there: the others do not take it away again.
                for _ in 0..200 {
                    assert!(copy.join(entry_name()).is_file(), "round {round}: gone");
                    std::thread::yield_now();
                }
                said
            };
            let runs: Vec<_> = (0..6).map(|_| s.spawn(run)).collect();
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        });
        let spoke: Vec<_> = lines.iter().filter(|said| !said.is_empty()).collect();
        assert_eq!(spoke.len(), 1, "round {round}: {lines:?}");
        assert!(spoke[0].contains("was replaced"), "{spoke:?}");
        assert!(!folder.join("notes.txt").exists());
        assert_eq!(place(dir.path()).unwrap().1, "", "the set is in its place");
    }
}

/// Puts a folder where the runs below `cwd` have the file that they lock.
fn plant_a_folder_as_the_lock(cwd: &Path) {
    std::fs::create_dir_all(cwd.join(RUN_DIR_REL).join(embedded::LOCK)).unwrap();
}

/// `said` is one line about the lock below `cwd`, with a reason that holds `why`.
fn says_no_lock(said: &str, cwd: &Path, why: &str) {
    let lock = cwd.join(RUN_DIR_REL).join(embedded::LOCK);
    assert!(
        said.starts_with(&format!("Warning: cannot lock {}: ", lock.display())),
        "{said:?}"
    );
    assert!(said.contains(why), "{said:?}");
    assert_eq!(said.lines().count(), 1, "{said:?}");
}

#[test]
fn pdf_native_runs_that_start_together_without_the_lock_end_with_the_set() {
    for round in 0..10 {
        let dir = tempfile::tempdir().unwrap();
        plant_a_folder_as_the_lock(dir.path());
        let start = std::sync::Barrier::new(6);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    start.wait();
                    let (_, said) = place(dir.path()).unwrap();
                    if !said.is_empty() {
                        says_no_lock(&said, dir.path(), "no plain file");
                    }
                });
            }
        });
        let (folder, said) = place(dir.path()).unwrap();
        assert_eq!(said, "", "round {round}: the set is in its place");
        assert!(folder.join(entry_name()).is_file());
    }
}

#[test]
fn pdf_native_a_folder_in_the_place_of_the_lock_is_named() {
    let dir = tempfile::tempdir().unwrap();
    plant_a_folder_as_the_lock(dir.path());
    says_no_lock(
        &place(dir.path()).unwrap().1,
        dir.path(),
        "a folder, a link or another thing that is no plain file",
    );
    assert_eq!(
        place(dir.path()).unwrap().1,
        "",
        "a good copy takes no lock"
    );
}

/// What lies behind a link may be any file of the user, and a pipe has no end to wait for.
// unix-only: the test makes symlinks with `std::os::unix` and a pipe
#[cfg(unix)]
#[test]
fn pdf_native_a_link_or_a_pipe_in_the_place_of_the_lock_is_not_opened() {
    let plants: [fn(&Path, &Path); 3] = [
        |lock, elsewhere| {
            std::fs::write(elsewhere, "mine").unwrap();
            std::os::unix::fs::symlink(elsewhere, lock).unwrap();
        },
        |lock, elsewhere| std::os::unix::fs::symlink(elsewhere, lock).unwrap(),
        |lock, _| {
            let made = std::process::Command::new("mkfifo").arg(lock).status();
            assert!(made.unwrap().success());
        },
    ];
    for (n, plant) in plants.into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join(RUN_DIR_REL);
        std::fs::create_dir_all(&run).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        plant(&run.join(embedded::LOCK), &elsewhere);
        let before = std::fs::read(&elsewhere).ok();
        let (folder, said) = place(dir.path()).unwrap();
        assert!(folder.join(entry_name()).is_file());
        says_no_lock(&said, dir.path(), "no plain file");
        assert_eq!(std::fs::read(&elsewhere).ok(), before, "plant {n}");
    }
}

/// Without the lock, a run that starts at the same moment can move the copy away while Python
/// reads it. The stand-in for the interpreter takes it away before its first run.
// unix-only: the stand-in is a `sh` script
#[cfg(unix)]
#[tokio::test]
async fn pdf_native_a_run_whose_copy_was_moved_away_is_started_again() {
    let python = env::default_interpreter();
    for taken in ["$folder/archon_pdf_native", "$folder"] {
        let (dir, folder) = workspace();
        let (runs, stand_in) = (dir.path().join("runs"), dir.path().join("python"));
        let body = format!(
            "#!/bin/sh\nfolder=$(dirname \"$5\")\necho run >> '{runs}'\n\
             if [ $(wc -l < '{runs}') = 1 ]; then rm -r \"{taken}\"; exec {python} \"$@\"; fi\n\
             [ -f \"$folder/archon_pdf_native/main.py\" ] && echo '{{\"block_type\": \"Document\", \"children\": []}}'\n",
            runs = runs.display()
        );
        crate::test_exec::write_executable(&stand_in, &body);
        let mut source = PdfNativeSource {
            python: stand_in.to_str().unwrap().into(),
            script: folder.join(entry_name()),
            engine: archon_policy::PdfNativeEngine::Tsv,
        };
        let read = source.blocks_for(Path::new("a.pdf")).await;
        assert!(matches!(read, Ok(None)), "{taken}: {read:?}");
        let count = || std::fs::read_to_string(&runs).unwrap().lines().count();
        assert_eq!(count(), 2, "{taken}");

        // A script that the user named is run as it is, once.
        let own = dir.path().join("own");
        std::fs::create_dir(&own).unwrap();
        source.script = own.join(entry_name());
        std::fs::copy(folder.join(entry_name()), &source.script).unwrap();
        std::fs::create_dir(own.join("archon_pdf_native")).unwrap();
        std::fs::remove_file(&runs).unwrap();
        assert!(source.blocks_for(Path::new("a.pdf")).await.is_err());
        assert_eq!(count(), 1, "{taken}");
    }
}

/// A failure costs a second reading only when the copy of the sidecar can be its cause: the words name a file
/// of the copy that is not there, or the folder is not whole afterwards.
// unix-only: the stand-in is a `sh` script
#[cfg(unix)]
#[tokio::test]
async fn pdf_native_a_failure_that_is_not_the_copys_is_not_run_again() {
    // $folder is the folder of the copy
    let cases = [
        // a missing PDF, after a traceback that goes through the copy's own files
        (
            "echo \"File '$folder/archon_pdf_native/main.py', line 9\"; \
             echo \"FileNotFoundError: [Errno 2] No such file or directory: 'a.pdf'\"",
            1,
        ),
        ("echo 'pdftotext: No such file or directory'", 1),
        ("echo 'RuntimeError: cannot read the page'", 1),
        (
            "echo \"python: can't open file '/elsewhere/reader.py': [Errno 2] No such file or directory\"",
            1,
        ),
        // the copy was away for a moment, and another run put it back
        (
            "echo \"python: can't open file '$folder/archon_pdf_native_sidecar.py': [Errno 2] No such file or directory\"",
            2,
        ),
        (
            "echo \"FileNotFoundError: [Errno 2] No such file or directory: '$folder/archon_pdf_native/main.py'\"",
            2,
        ),
        (
            "echo \"missing dependency: No module named 'archon_pdf_native.engines'\"",
            2,
        ),
        // words that say nothing, and a copy that is not whole any more
        (
            ": > \"$folder/archon_pdf_native/main.py\"; echo 'no words for it'",
            2,
        ),
    ];
    for (fails, starts) in cases {
        let (dir, folder) = workspace();
        let (runs, stand_in) = (dir.path().join("runs"), dir.path().join("python"));
        let body = format!(
            "#!/bin/sh\nfolder=$(dirname \"$5\")\necho run >> '{}'\n{{ {fails}; }} >&2\nexit 1\n",
            runs.display()
        );
        crate::test_exec::write_executable(&stand_in, &body);
        let source = PdfNativeSource {
            python: stand_in.to_str().unwrap().into(),
            script: folder.join(entry_name()),
            engine: archon_policy::PdfNativeEngine::Tsv,
        };
        assert!(source.blocks_for(Path::new("a.pdf")).await.is_err());
        let count = std::fs::read_to_string(&runs).unwrap().lines().count();
        assert_eq!(count, starts, "{fails}");
    }
}

/// The name of the entry script in the folder of the copy.
fn entry_name() -> &'static str {
    Path::new(SCRIPT_REL).file_name().unwrap().to_str().unwrap()
}

/// While this is held, nobody can read the file: on Windows because it is open and shared with
/// nobody, as a virus scanner may open it, and there its folder cannot be moved either; elsewhere
/// because its permission bits say so.
struct Held {
    #[cfg(windows)]
    _file: std::fs::File,
    #[cfg(unix)]
    path: PathBuf,
}

impl Held {
    #[cfg(windows)]
    fn new(path: PathBuf) -> Self {
        use std::os::windows::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path);
        Self {
            _file: file.unwrap(),
        }
    }

    #[cfg(unix)]
    fn new(path: PathBuf) -> Self {
        Self::mode(&path, 0o000).unwrap();
        Self { path }
    }

    #[cfg(unix)]
    fn mode(path: &Path, mode: u32) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
}

#[cfg(unix)]
impl Drop for Held {
    fn drop(&mut self) {
        // The file is gone when its folder was moved away meanwhile.
        let _ = Self::mode(&self.path, 0o644);
    }
}

/// [`place`] in `cwd` while the file `path` cannot be read for a moment.
fn place_while_held(cwd: &Path, path: PathBuf) -> Result<(PathBuf, String), String> {
    let held = Held::new(path);
    std::thread::scope(|s| {
        s.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(held);
        });
        place(cwd)
    })
}

#[test]
fn pdf_native_a_good_copy_that_cannot_be_read_for_a_moment_is_not_replaced() {
    let (dir, folder) = workspace();
    let got = place_while_held(dir.path(), folder.join(entry_name()));
    assert_eq!(got, Ok((folder, String::new())));
}

#[test]
fn pdf_native_a_changed_copy_is_replaced_once_its_files_are_free() {
    let (dir, folder) = workspace();
    let notes = folder.join("notes.txt");
    std::fs::write(&notes, "not of the set").unwrap();
    let (again, said) = place_while_held(dir.path(), notes.clone()).unwrap();
    assert_eq!(again, folder);
    assert_eq!(said.matches("was replaced").count(), 1, "{said:?}");
    assert!(!notes.exists());
    assert_eq!(place(dir.path()).unwrap().1, "");
}

#[test]
fn pdf_native_a_file_in_the_place_of_the_folder_is_replaced_with_a_word() {
    let (dir, folder) = workspace();
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "a file").unwrap();
    let (again, said) = place(dir.path()).unwrap();
    assert_eq!(again, folder);
    assert!(said.contains("was replaced"), "{said:?}");
    assert_eq!(place(dir.path()).unwrap().1, "");
}

// unix-only: the test makes symlinks with `std::os::unix`, also one to nothing
#[cfg(unix)]
#[test]
fn pdf_native_a_link_in_the_place_of_the_folder_is_replaced_and_its_target_left_alone() {
    let (dir, folder) = workspace();
    let elsewhere = dir.path().join("elsewhere");
    for target_is_there in [false, true] {
        std::fs::remove_dir_all(&folder).unwrap();
        if target_is_there {
            std::fs::create_dir(&elsewhere).unwrap();
            std::fs::write(elsewhere.join("notes.txt"), "mine").unwrap();
        }
        std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
        let (again, said) = place(dir.path()).unwrap();
        assert_eq!(again, folder);
        assert!(said.contains("was replaced"), "{said:?}");
        assert!(!folder.is_symlink());
        assert_eq!(elsewhere.join("notes.txt").is_file(), target_is_there);
        assert_eq!(place(dir.path()).unwrap().1, "");
    }
}

/// Every file behind the link is the set's own, but whoever made the link can change them at any time.
// unix-only: the test makes symlinks with `std::os::unix`
#[cfg(unix)]
#[test]
fn pdf_native_a_package_folder_or_a_file_that_is_a_link_does_not_count_as_the_set() {
    let (dir, folder) = workspace();
    for name in ["archon_pdf_native", entry_name()] {
        let (inside, outside) = (folder.join(name), dir.path().join(name));
        std::fs::rename(&inside, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &inside).unwrap();
        let (again, said) = place(dir.path()).unwrap();
        assert_eq!(again, folder);
        assert_eq!(said.matches("was replaced").count(), 1, "{name}: {said:?}");
        assert!(!inside.is_symlink(), "{name}");
        assert!(outside.exists(), "{name}: what the link leads to is left");
        assert_eq!(place(dir.path()).unwrap().1, "");
    }
}

/// `.archon/run` can come with a project folder. As a link it would make archon write, and then
/// run, its reader in a folder that somebody else chose.
// unix-only: the test makes symlinks with `std::os::unix`, also one to nothing
#[cfg(unix)]
#[test]
fn pdf_native_the_copy_is_not_written_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join(RUN_DIR_REL);
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir_all(run.parent().unwrap()).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    for target in [&elsewhere, &dir.path().join("not there")] {
        std::os::unix::fs::symlink(target, &run).unwrap();
        let stopped = resolve_sourced(None, None, None, Some(dir.path())).unwrap_err();
        let said = stopped.to_string();
        let reason = format!("Validation error: {} is a link", run.display());
        assert!(said.starts_with(&reason), "the reason comes first: {said}");
        assert!(said.contains("sidecar script was not found"), "{said}");
        assert!(said.contains("Remove the link"), "{said}");
        assert!(stopped.is_missing_environment(), "it stops the run: {said}");
        std::fs::remove_file(&run).unwrap();
    }
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(!dir.path().join("not there").exists());

    // Nor is a copy used that is there already: what is behind the link can be changed.
    let (real, _) = place(dir.path()).unwrap();
    std::fs::rename(&run, dir.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("moved"), &run).unwrap();
    assert!(real.is_dir());
    assert!(place(dir.path()).is_err());
}

/// The first use in a process, and the check before a run, each of a folder that failed. The test
/// below reads what this one writes to standard error.
#[test]
fn pdf_native_a_changed_copy_is_found_at_the_first_use_and_before_a_run() {
    let source = |dir: &Path| PdfNativeSource {
        python: env::default_interpreter().into(),
        script: resolve_sourced(None, None, None, Some(dir)).unwrap().0,
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    let (first, folder) = workspace();
    std::fs::write(folder.join("notes.txt"), "").unwrap();
    eprintln!("first use");
    source(first.path());

    let (later, folder) = workspace();
    let source = source(later.path());
    std::fs::write(folder.join("notes.txt"), "").unwrap();
    eprintln!("before a run");
    source.sidecar_command(["--selftest"]).unwrap();
    assert!(!folder.join("notes.txt").exists());
}

#[test]
#[serial_test::serial(docs_global_state)] // the child inherits this process's environment
fn pdf_native_the_line_of_a_replaced_folder_is_on_standard_error() {
    let name = std::thread::current().name().unwrap().to_string();
    let (module, _) = name.rsplit_once("::").unwrap();
    let test =
        format!("{module}::pdf_native_a_changed_copy_is_found_at_the_first_use_and_before_a_run");
    let said = crate::test_child::stderr(&crate::test_child::run(&test, &[], true));
    let (first, later) = said.split_once("before a run").expect("both parts ran");
    for part in [first, later] {
        assert_eq!(part.matches("was replaced").count(), 1, "{said}");
    }
}

/// With a home folder that is not a full path, the user's environment would be one of the project
/// folder. The test below runs this one in a child whose home is `.`; elsewhere it does nothing.
#[test]
fn pdf_native_the_environment_of_a_home_that_is_the_current_folder_is_not_used() {
    if std::env::var_os("HOME").is_none_or(|home| home != ".") {
        return;
    }
    let project = tempfile::tempdir().unwrap();
    let planted = env::venv_python(project.path());
    std::fs::create_dir_all(planted.parent().unwrap()).unwrap();
    std::fs::write(&planted, "").unwrap();
    std::env::set_current_dir(project.path()).unwrap();
    let (python, from) = PdfNativeSource::interpreter_for(&archon_policy::PdfPolicy::default());
    assert_eq!(from, env::InterpreterSource::PlatformDefault, "{python}");
    eprintln!("a home of . was tried");
}

// unix-only: there the home folder is the variable `HOME`, else what `libc` says; Windows asks the system
#[cfg(unix)]
#[test]
#[serial_test::serial(docs_global_state)]
fn pdf_native_a_home_that_is_not_a_full_path_gives_no_environment() {
    let name = std::thread::current().name().unwrap().to_string();
    let (module, _) = name.rsplit_once("::").unwrap();
    let test = format!(
        "{module}::pdf_native_the_environment_of_a_home_that_is_the_current_folder_is_not_used"
    );
    let envs = [("HOME", "."), (env::PYTHON_ENV, "")];
    let said = crate::test_child::stderr(&crate::test_child::run(&test, &envs, true));
    assert!(said.contains("a home of . was tried"), "{said}");
}
