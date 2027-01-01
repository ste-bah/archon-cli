use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::find;

const VARIABLE: &str = "ARCHON_TEST_TOOL_BIN";

/// A file that can be started, at `path`.
fn program(path: &Path) -> PathBuf {
    std::fs::write(path, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path.to_path_buf()
}

fn path_of(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).unwrap()
}

/// `find` for a program that no system has; its error as text.
fn found(named: Option<&OsStr>, path: &OsStr, suffix: &str) -> Result<PathBuf, String> {
    find("no-such-tool", VARIABLE, named, Some(path), suffix).map_err(|e| e.to_string())
}

#[test]
fn tool_path_a_program_on_the_path_is_found_by_its_full_path() {
    let dir = tempfile::tempdir().unwrap();
    let tools = dir.path().join("my t\u{f6}\u{f6}ls \u{6587}");
    std::fs::create_dir(&tools).unwrap();
    let tool = program(&tools.join("no-such-tool"));
    let path = path_of(&[dir.path(), &tools]);
    assert_eq!(found(None, &path, ""), Ok(tool.clone()));
    assert_eq!(
        found(Some("".as_ref()), &path, ""),
        Ok(tool),
        "empty is unset"
    );
}

/// The suffix is an input, so the rule of Windows is tested on every system.
#[test]
fn tool_path_where_programs_have_a_suffix_the_file_with_the_suffix_is_found() {
    let dir = tempfile::tempdir().unwrap();
    program(&dir.path().join("no-such-tool"));
    let path = path_of(&[dir.path()]);
    assert!(found(None, &path, ".exe").is_err(), "no program there");
    let tool = program(&dir.path().join("no-such-tool.exe"));
    assert_eq!(found(None, &path, ".exe"), Ok(tool.clone()));

    // A variable may leave the suffix out or write it.
    let without = dir.path().join("no-such-tool");
    assert_eq!(
        found(Some(without.as_os_str()), &path, ".exe"),
        Ok(tool.clone())
    );
    assert_eq!(
        found(Some(tool.as_os_str()), &path, ".exe"),
        Ok(tool.clone())
    );
    assert_eq!(
        found(Some("no-such-tool.exe".as_ref()), &path, ".exe"),
        Ok(tool)
    );
    let version = program(&dir.path().join("tool-24.02.exe"));
    assert_eq!(
        found(Some("tool-24.02".as_ref()), &path, ".exe"),
        Ok(version)
    );
}

/// The folder of this process is the one it was started in: a program there is not found, though
/// the `PATH` names that folder by `.` or by an empty entry.
#[test]
fn tool_path_the_current_folder_is_never_searched() {
    let here = tempfile::tempdir_in(".").unwrap();
    let tool = program(&here.path().join("no-such-tool"));
    let relative = Path::new(here.path().file_name().unwrap());
    assert!(relative.join("no-such-tool").is_file(), "in reach");
    for dirs in [&[relative][..], &[Path::new(""), relative, Path::new(".")]] {
        let said = found(None, &path_of(dirs), "").unwrap_err();
        assert_eq!(said, "no-such-tool is not on the PATH");
    }
    let whole = std::fs::canonicalize(here.path()).unwrap();
    let path = path_of(&[relative, &whole]);
    let name = tool.file_name().unwrap();
    assert_eq!(found(None, &path, ""), Ok(whole.join(name)));
}

#[test]
fn tool_path_the_variable_wins_and_is_never_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    program(&dir.path().join("no-such-tool"));
    let other = program(&dir.path().join("other-tool"));
    let path = path_of(&[dir.path()]);
    assert_eq!(found(Some(other.as_os_str()), &path, ""), Ok(other.clone()));
    assert_eq!(found(Some("other-tool".as_ref()), &path, ""), Ok(other));

    let gone = dir.path().join("gone");
    let said = found(Some(gone.as_os_str()), &path, "").unwrap_err();
    assert!(said.contains(VARIABLE), "{said}");
    assert!(said.contains(gone.to_str().unwrap()), "{said}");
    for relative in ["./no-such-tool", "tools/no-such-tool"] {
        let said = found(Some(relative.as_ref()), &path, "").unwrap_err();
        let refused = archon_policy::relative_program(VARIABLE, relative.as_ref());
        assert_eq!(Some(said), refused, "{relative}");
    }
}

/// A data file of that name on the `PATH` does not hide the program behind it, as for a shell.
// unix-only: a file without an executable bit is the case; Windows has no such bit
#[cfg(unix)]
#[test]
fn tool_path_a_file_that_cannot_be_started_is_passed_over() {
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(first.path().join("no-such-tool"), "notes").unwrap();
    let tool = program(&second.path().join("no-such-tool"));
    let path = path_of(&[first.path(), second.path()]);
    assert_eq!(found(None, &path, ""), Ok(tool));
}
