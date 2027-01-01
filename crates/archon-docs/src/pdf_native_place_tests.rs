//! What is said of the place of the lock file when no new file could be made there. The errors are
//! made up, so that what one system answers is tested on the others too.

use std::io::{Error, ErrorKind};
use std::path::Path;

use super::is_there_as_a_file;

/// A name that is taken is "already there" on Linux and macOS, whatever has it. Windows says so of a
/// file, and "access is denied" of a folder.
const TAKEN: [ErrorKind; 2] = [ErrorKind::AlreadyExists, ErrorKind::PermissionDenied];

fn says_no_plain_file(path: &Path) {
    for kind in TAKEN {
        let said = is_there_as_a_file(path, kind.into()).unwrap_err();
        let said = said.to_string();
        assert!(said.contains("that is no plain file; remove it"), "{said}");
    }
}

#[test]
fn pdf_native_a_folder_at_the_lock_is_named_whatever_the_system_says_of_it() {
    let dir = tempfile::tempdir().unwrap();
    says_no_plain_file(dir.path());
}

// unix-only: the test makes symlinks with `std::os::unix` and a pipe
#[cfg(unix)]
#[test]
fn pdf_native_a_link_or_a_pipe_at_the_lock_is_named_whatever_the_system_says_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let (file, link) = (dir.path().join("file"), dir.path().join("link"));
    std::fs::write(&file, "").unwrap();
    std::os::unix::fs::symlink(&file, &link).unwrap();
    says_no_plain_file(&link);
    std::fs::remove_file(&file).unwrap();
    says_no_plain_file(&link);

    let pipe = dir.path().join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    says_no_plain_file(&pipe);
}

#[test]
fn pdf_native_the_error_of_the_system_is_kept_where_nothing_else_is_at_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let of = |kind: ErrorKind| is_there_as_a_file(&path, Error::new(kind, "as the system said"));

    // A folder in which archon may not write.
    let said = of(ErrorKind::PermissionDenied).unwrap_err();
    assert_eq!(said.to_string(), "as the system said");
    // The file of another run, gone again.
    let said = of(ErrorKind::AlreadyExists).unwrap_err();
    assert_eq!(said.kind(), ErrorKind::NotFound);

    std::fs::write(&path, "").unwrap();
    assert!(of(ErrorKind::AlreadyExists).is_ok(), "the file to lock");
    let said = of(ErrorKind::PermissionDenied).unwrap_err();
    assert_eq!(said.to_string(), "as the system said");
}
