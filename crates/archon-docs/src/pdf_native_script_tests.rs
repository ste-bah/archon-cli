//! The sidecar's resolution order: the policy's path, then
//! `ARCHON_PDF_NATIVE_SCRIPT`, then, for a development build only, the checkout the executable
//! sits in (up to four directories above it, holding `Cargo.toml` and the script), then the copy
//! compiled into the binary (the entry script and its package), written under `<cwd>/.archon/run/`.
//! The current directory is never searched for a script.

use std::path::{Path, PathBuf};

use super::{RUN_DIR_REL, SCRIPT_REL, ScriptSource, embedded, resolve_in, resolve_sourced};

/// The checked-in sidecar, read from the checkout as a separate read of what was embedded.
fn checkout_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/archon_pdf_native_sidecar.py")
}

/// The checkout's package files (`archon_pdf_native/<name>`, sorted), Python's caches left out.
fn checkout_package_files() -> Vec<String> {
    let dir = checkout_script().with_file_name("archon_pdf_native");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap())
        .filter(|e| e.file_name() != "__pycache__")
        .map(|e| format!("archon_pdf_native/{}", e.file_name().to_string_lossy()))
        .collect();
    names.sort();
    names
}

/// The checkout's sidecar set as the binary should embed it: the entry, then the package's files.
fn checkout_set() -> Vec<(String, Vec<u8>)> {
    let scripts = checkout_script().parent().unwrap().to_path_buf();
    let mut set = vec![(
        embedded::SCRIPT_FILE.to_string(),
        std::fs::read(checkout_script()).unwrap(),
    )];
    for rel in checkout_package_files() {
        set.push((rel.clone(), std::fs::read(scripts.join(&rel)).unwrap()));
    }
    set
}

/// The folder name for a set, computed here rather than by the module under test: SHA-256 over
/// each file's path, a zero byte, its length (u64, little-endian) and its bytes.
pub(super) fn set_folder(set: &[(String, Vec<u8>)]) -> String {
    use sha2::Digest;
    let mut hash = sha2::Sha256::new();
    for (rel, bytes) in set {
        hash.update(rel.as_bytes());
        hash.update([0u8]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    format!("sidecar-{}", &hex::encode(hash.finalize())[..16])
}

/// The names in `dir`, sorted, without the file that the runs lock.
pub(super) fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != embedded::LOCK)
        .collect();
    names.sort();
    names
}

/// A stand-in script at `<root>/scripts/archon_pdf_native_sidecar.py`; its path.
fn stand_in(root: &Path) -> PathBuf {
    let script = root.join(SCRIPT_REL);
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "# stand-in\n").unwrap();
    script
}

/// An executable path whose four parents hold no `scripts/` (an installed binary).
fn installed_exe(dir: &Path) -> PathBuf {
    dir.join("opt/a/b/bin/archon")
}

#[test]
fn sidecar_resolution_writes_the_embedded_copy_when_no_checkout_is_found() {
    // A copied binary started in an empty directory: nothing named, no scripts/ above the
    // executable or the current directory. The embedded copy is written under
    // .archon/run/sidecar-<hash>/ with the package beside it and its path returned, with the
    // checkout's bytes; no temporary folder is left.
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("work/a/b/c/d");
    std::fs::create_dir_all(&cwd).unwrap();
    let exe = installed_exe(dir.path());
    let run = cwd.join(RUN_DIR_REL);
    assert!(!run.exists(), "before: no run directory");

    let script = resolve_in(None, None, Some(&exe), Some(&cwd)).expect("embedded copy");

    let set = checkout_set();
    let folder = run.join(set_folder(&set));
    assert_eq!(script, folder.join(embedded::SCRIPT_FILE));
    for (rel, bytes) in &set {
        let on_disk = std::fs::read(folder.join(rel)).unwrap();
        assert!(on_disk == *bytes, "{rel}: the checkout's bytes");
    }
    assert_eq!(
        names_in(&folder),
        ["archon_pdf_native", embedded::SCRIPT_FILE]
    );
    assert_eq!(
        names_in(&run),
        [set_folder(&set)],
        "no temporary folder left"
    );

    let again = resolve_in(None, None, Some(&exe), Some(&cwd)).unwrap();
    assert_eq!(again, script, "a second run uses the same copy");
}

/// A development checkout at `root`: a `Cargo.toml` and the script; the script's path.
fn dev_checkout(root: &Path) -> PathBuf {
    let script = stand_in(root);
    std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
    script
}

/// The embedded copy's path below `cwd`, computed here from the checked-in bytes.
fn embedded_copy_below(cwd: &Path) -> PathBuf {
    cwd.join(RUN_DIR_REL)
        .join(set_folder(&checkout_set()))
        .join(embedded::SCRIPT_FILE)
}

#[test]
fn sidecar_resolution_installed_binary_runs_the_embedded_copy_not_a_script_above_the_current_directory()
 {
    // An installed binary started inside an old checkout, whose parent of the current directory
    // holds a planted script and a Cargo.toml: the embedded copy runs, never the planted script.
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old-checkout");
    let planted = dev_checkout(&old);
    let cwd = old.join("crates/archon-docs");
    std::fs::create_dir_all(&cwd).unwrap();
    let exe = installed_exe(dir.path());
    assert!(!cwd.join(RUN_DIR_REL).exists(), "before: no run directory");

    let found = resolve_in(None, None, Some(&exe), Some(&cwd)).unwrap();

    assert_ne!(found, planted, "the planted script is not run");
    assert_eq!(found, embedded_copy_below(&cwd), "the embedded copy is");
}

#[test]
fn sidecar_resolution_development_build_runs_its_own_checkout_script() {
    // The executable is `<checkout>/target/debug/archon` and the checkout holds Cargo.toml and
    // the script: the checkout's script runs (an edit is picked up without a rebuild), from any
    // current directory, and nothing is written under .archon/run.
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("checkout");
    let script = dev_checkout(&checkout);
    let cwd = dir.path().join("elsewhere");
    std::fs::create_dir_all(&cwd).unwrap();
    for exe in [
        checkout.join("target/debug/archon"),
        checkout.join("target/debug/deps/archon_docs-0123"),
    ] {
        let found = resolve_in(None, None, Some(&exe), Some(&cwd)).unwrap();
        assert_eq!(found, script, "{}", exe.display());
    }
    assert!(
        !cwd.join(RUN_DIR_REL).exists(),
        "the embedded copy is not written"
    );
}

#[test]
fn sidecar_resolution_development_build_is_decided_by_the_executable_alone() {
    // A development build is decided from the executable's path only. The current directory
    // inside a development checkout does not make an installed binary one; a script beside an
    // installed binary without a Cargo.toml (an install that ships scripts/) is not one; and a
    // checkout five directories above the executable is out of reach (the walk is four).
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("checkout");
    let checkout_script = dev_checkout(&checkout);
    let installed = installed_exe(dir.path());
    let cwd = checkout.join("crates/archon-docs");
    std::fs::create_dir_all(&cwd).unwrap();
    let found = resolve_in(None, None, Some(&installed), Some(&cwd)).unwrap();
    assert_eq!(found, embedded_copy_below(&cwd), "cwd in a checkout");

    let install = dir.path().join("install");
    let shipped = stand_in(&install);
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let exe = install.join("bin/archon");
    let found = resolve_in(None, None, Some(&exe), Some(&elsewhere)).unwrap();
    assert_ne!(found, shipped, "scripts/ without Cargo.toml");
    assert_eq!(found, embedded_copy_below(&elsewhere));

    let too_deep = checkout.join("a/b/c/d/archon");
    let found = resolve_in(None, None, Some(&too_deep), Some(&elsewhere)).unwrap();
    assert_ne!(found, checkout_script, "five levels up is out of reach");
    let four_up = checkout.join("a/b/c/archon");
    let found = resolve_in(None, None, Some(&four_up), Some(&elsewhere)).unwrap();
    assert_eq!(found, checkout_script, "four levels up is in reach");
}

#[test]
fn sidecar_resolution_environment_wins_over_checkout_and_embedded() {
    // ARCHON_PDF_NATIVE_SCRIPT set: it is used though a development build's checkout is found; set to a missing file,
    // it is reported, never passed over for the checkout or the embedded copy.
    let dir = tempfile::tempdir().unwrap();
    let checkout = dev_checkout(dir.path());
    let named = dir.path().join("mine.py");
    std::fs::write(&named, "# named\n").unwrap();
    let exe = dir.path().join("target/debug/archon");
    let cwd = dir.path();
    assert_eq!(
        resolve_in(None, None, Some(&exe), Some(cwd)).unwrap(),
        checkout
    );

    let found = resolve_in(None, Some(named.clone()), Some(&exe), Some(cwd)).unwrap();
    assert_eq!(found, named);
    assert_ne!(found, checkout);

    let gone = dir.path().join("gone.py");
    let err = resolve_in(None, Some(gone.clone()), Some(&exe), Some(cwd)).unwrap_err();
    let msg = err.to_string();
    let want = format!("ARCHON_PDF_NATIVE_SCRIPT={} (not found)", gone.display());
    assert!(msg.contains(&want), "got: {msg}");
    assert!(
        !cwd.join(RUN_DIR_REL).exists(),
        "the embedded copy is not written"
    );
}

#[test]
fn sidecar_resolution_policy_wins_over_everything() {
    // The policy's pdf_native_script comes before the environment and a development build's
    // checkout; a wrong one is an error, and
    // the embedded copy is not used in its place.
    let dir = tempfile::tempdir().unwrap();
    let policy = dir.path().join("policy.py");
    std::fs::write(&policy, "# policy\n").unwrap();
    let env = dir.path().join("env.py");
    std::fs::write(&env, "# env\n").unwrap();
    let cwd = dir.path().join("empty");
    std::fs::create_dir_all(&cwd).unwrap();
    let policy_str = policy.to_str().unwrap();
    let checkout = dir.path().join("checkout");
    dev_checkout(&checkout);
    let exe = checkout.join("target/debug/archon");

    let found = resolve_in(Some(policy_str), Some(env.clone()), Some(&exe), Some(&cwd)).unwrap();
    assert_eq!(found, policy);

    let wrong = dir.path().join("nope.py");
    let wrong_str = wrong.to_str().unwrap();
    let err = resolve_in(Some(wrong_str), Some(env), Some(&exe), Some(&cwd)).unwrap_err();
    let want = format!("pdf_native_script = {wrong_str} (not found)");
    assert!(err.to_string().contains(&want), "got: {err}");
    assert!(
        !cwd.join(RUN_DIR_REL).exists(),
        "the embedded copy is not written"
    );
}

#[test]
fn sidecar_resolution_unwritable_run_directory_is_an_error_naming_it() {
    // .archon/run cannot be made (a file is where the directory should be): the error names the
    // path, says why, and still lists every place looked for a script.
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("work");
    std::fs::create_dir_all(cwd.join(".archon")).unwrap();
    std::fs::write(cwd.join(RUN_DIR_REL), "not a directory").unwrap();
    let exe = installed_exe(dir.path());

    let err = resolve_in(None, None, Some(&exe), Some(&cwd)).unwrap_err();

    let msg = err.to_string();
    let folder = cwd
        .join(RUN_DIR_REL)
        .join(embedded::folder_name_for(embedded::FILES));
    assert!(
        msg.contains(&format!("cannot create {}", folder.display())),
        "got: {msg}"
    );
    assert!(
        msg.contains("ARCHON_PDF_NATIVE_SCRIPT (unset)"),
        "got: {msg}"
    );
    let above_exe = exe.parent().unwrap().join(SCRIPT_REL);
    assert!(
        msg.contains(&format!("{} (not found)", above_exe.display())),
        "got: {msg}"
    );
    let cwd_script = cwd.join(SCRIPT_REL);
    assert!(
        !msg.contains(&cwd_script.display().to_string()),
        "the current directory is not looked in; got: {msg}"
    );
}

// unix-only: the directory is made unwritable with unix permission bits (`PermissionsExt`),
// which Windows does not have.
#[cfg(unix)]
#[test]
fn sidecar_resolution_read_only_run_directory_is_an_error_naming_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("work");
    let run = cwd.join(RUN_DIR_REL);
    std::fs::create_dir_all(&run).unwrap();
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o555)).unwrap();
    let probe = run.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        // Running as root: permissions do not stop the write, so this case cannot be shown here;
        // the test above (a file in the way) covers the error on every host.
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!(
            "skipped: permission bits do not stop this user writing {}",
            run.display()
        );
        return;
    }
    let exe = installed_exe(dir.path());

    let err = resolve_in(None, None, Some(&exe), Some(&cwd)).unwrap_err();

    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
    let folder = run.join(embedded::folder_name_for(embedded::FILES));
    let msg = err.to_string();
    assert!(
        msg.contains(&format!("cannot create {}", folder.display())),
        "got: {msg}"
    );
}

#[test]
fn sidecar_resolution_without_a_current_directory_is_an_error() {
    // No current directory (deleted under the process): nowhere to write the copy; the error says
    // so rather than writing it somewhere else.
    let dir = tempfile::tempdir().unwrap();
    let exe = installed_exe(dir.path());
    let err = resolve_in(None, None, Some(&exe), None).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("current directory"), "got: {msg}");
    assert!(
        msg.contains("ARCHON_PDF_NATIVE_SCRIPT (unset)"),
        "got: {msg}"
    );
}

#[test]
fn sidecar_resolution_embedded_set_is_the_checkout_set() {
    // The separate read: the binary's files are, in order, byte for byte the checked-in entry and
    // package, and its folder name is the hash computed here.
    let embedded: Vec<(String, Vec<u8>)> = embedded::FILES
        .iter()
        .map(|(rel, bytes)| (rel.to_string(), bytes.to_vec()))
        .collect();
    let checkout = checkout_set();
    let names = |set: &[(String, Vec<u8>)]| set.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>();
    assert_eq!(names(&embedded), names(&checkout));
    assert!(
        embedded == checkout,
        "the embedded bytes are the checkout's"
    );
    assert_eq!(
        embedded::folder_name_for(embedded::FILES),
        set_folder(&checkout)
    );
}

#[test]
fn sidecar_resolution_every_package_file_is_embedded() {
    // A module added to scripts/archon_pdf_native/ and not to FILES would be missing from every
    // installed binary's copy: each such file is named.
    let embedded: Vec<&str> = embedded::FILES.iter().map(|(rel, _)| *rel).collect();
    let missing: Vec<String> = checkout_package_files()
        .into_iter()
        .filter(|rel| !embedded.contains(&rel.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "not embedded (add each to FILES in pdf_native_embedded.rs): {}",
        missing.join(", ")
    );
    assert!(
        embedded.contains(&"archon_pdf_native/main.py"),
        "{embedded:?}"
    );
}

#[test]
fn sidecar_resolution_the_written_copy_runs_like_the_checkout() {
    // The materialised set, run from a directory outside the checkout with and without -I, prints
    // what the checkout's script prints (--selftest needs no package outside the standard library).
    // On every host, Windows too: the product's interpreter with no policy (`python` on Windows),
    // and the entry as the product forms it (on Windows, backslashes below `.archon/run`).
    let (python, _) =
        super::super::PdfNativeSource::interpreter_for(&archon_policy::PdfPolicy::default());
    let dir = tempfile::tempdir().unwrap();
    let run_dir = dir.path().join(RUN_DIR_REL);
    let entry = embedded::materialise(&run_dir).unwrap().entry;
    let below = entry.strip_prefix(&run_dir).unwrap().display().to_string();
    let native = !below.contains('/') && below.contains('\\');
    assert!(native || !cfg!(windows), "on Windows: {below}");
    let run = |script: &Path, isolated: bool| {
        let mut cmd = std::process::Command::new(&python);
        cmd.current_dir(dir.path()).arg("-B");
        if isolated {
            cmd.arg("-I");
        }
        let out = cmd.arg(script).arg("--selftest").output();
        let out = out.unwrap_or_else(|e| panic!("{python}: {e}"));
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    let want = run(&checkout_script(), false);
    assert!(
        want.starts_with(b"{\"block_type\": \"Document\""),
        "selftest tree"
    );
    assert!(run(&entry, false) == want, "the written copy");
    assert!(run(&entry, true) == want, "the written copy under -I");
}

#[test]
fn sidecar_resolution_embedding_reads_no_build_time_path() {
    // The embedding is by a relative path: no build host directory goes into the binary.
    let src = include_str!("pdf_native_embedded.rs");
    for baked in ["CARGO_MANIFEST_DIR", "env!(", "file!(", "option_env!("] {
        assert!(!src.contains(baked), "pdf_native_embedded.rs reads {baked}");
    }
}

#[test]
fn sidecar_resolution_reports_why_each_script_runs() {
    // What `archon docs doctor` prints beside the script: the policy, the variable, the
    // development checkout or the embedded copy, each for the case that picks it.
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("checkout");
    let dev_script = dev_checkout(&checkout);
    let dev_exe = checkout.join("target/release/archon");
    let policy = dir.path().join("policy.py");
    std::fs::write(&policy, "# policy\n").unwrap();
    let env = dir.path().join("env.py");
    std::fs::write(&env, "# env\n").unwrap();
    let cwd = dir.path().join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let policy_str = policy.to_str().unwrap();

    let got = resolve_sourced(
        Some(policy_str),
        Some(env.clone()),
        Some(&dev_exe),
        Some(&cwd),
    );
    assert_eq!(got.unwrap(), (policy.clone(), ScriptSource::Policy));
    let got = resolve_sourced(None, Some(env.clone()), Some(&dev_exe), Some(&cwd));
    assert_eq!(got.unwrap(), (env, ScriptSource::Environment));
    let got = resolve_sourced(None, None, Some(&dev_exe), Some(&cwd));
    assert_eq!(
        got.unwrap(),
        (dev_script, ScriptSource::DevelopmentCheckout)
    );
    let got = resolve_sourced(None, None, Some(&installed_exe(dir.path())), Some(&cwd));
    assert_eq!(
        got.unwrap(),
        (embedded_copy_below(&cwd), ScriptSource::Embedded)
    );

    assert_eq!(
        ScriptSource::Policy.describe(),
        "pdf_native_script in the policy"
    );
    assert_eq!(
        ScriptSource::Environment.describe(),
        "ARCHON_PDF_NATIVE_SCRIPT"
    );
    assert_eq!(
        ScriptSource::DevelopmentCheckout.describe(),
        "the development checkout this archon was built in"
    );
    assert_eq!(
        ScriptSource::Embedded.describe(),
        "the copy embedded in this archon"
    );
}
