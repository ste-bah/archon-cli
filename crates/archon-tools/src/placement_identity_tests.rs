use super::*;

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "{args:?}");
}

/// A repository with one commit and a linked worktree on branch `wt`.
fn repo_with_worktree(root: &Path) -> (PathBuf, PathBuf) {
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.email", "fixture@example.invalid"]);
    git(&repo, &["config", "user.name", "fixture"]);
    std::fs::write(repo.join("seed"), "base").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "fixture"]);
    let worktree = root.join("wt");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt",
            worktree.to_str().unwrap(),
        ],
    );
    (repo, worktree)
}

#[test]
fn a_worktree_is_still_itself_and_nothing_else_is() {
    let temp = tempfile::tempdir().unwrap();
    let (repo, worktree) = repo_with_worktree(temp.path());
    let identity = PlacementIdentity::of(&worktree).unwrap();
    identity.check(&worktree).unwrap();
    assert_ne!(
        PlacementIdentity::of(&repo).unwrap(),
        identity,
        "the main checkout is a different placement"
    );

    git(&worktree, &["switch", "-q", "-c", "other"]);
    assert!(
        identity.check(&worktree).is_err(),
        "a different branch was accepted"
    );
    git(&worktree, &["switch", "-q", "wt"]);

    std::fs::remove_dir_all(&worktree).unwrap();
    std::fs::create_dir_all(&worktree).unwrap();
    assert!(
        identity.check(&worktree).is_err(),
        "a recreated plain directory was accepted"
    );
}

#[test]
fn a_moved_worktree_cannot_be_impersonated_by_a_pointer_left_at_its_old_path() {
    let temp = tempfile::tempdir().unwrap();
    let (_repo, worktree) = repo_with_worktree(temp.path());
    let identity = PlacementIdentity::of(&worktree).unwrap();
    let pointer = std::fs::read_to_string(worktree.join(".git")).unwrap();
    std::fs::rename(&worktree, temp.path().join("moved")).unwrap();
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::write(worktree.join(".git"), pointer).unwrap();
    assert!(
        identity.check(&worktree).is_err(),
        "a replacement pointing at the same administrative directory was accepted"
    );
}

#[test]
fn a_worktree_registered_again_under_the_same_name_and_branch_is_not_the_same() {
    let temp = tempfile::tempdir().unwrap();
    let (repo, worktree) = repo_with_worktree(temp.path());
    let identity = PlacementIdentity::of(&worktree).unwrap();
    let path = worktree.to_str().unwrap();
    git(&repo, &["worktree", "remove", "--force", path]);
    git(&repo, &["worktree", "add", "-q", "-B", "wt", path]);
    assert!(
        identity.check(&worktree).is_err(),
        "a new registration with the same name and branch was accepted"
    );
}

#[test]
fn a_plain_directory_recreated_at_the_same_path_is_not_the_same() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("workspace");
    std::fs::create_dir_all(&dir).unwrap();
    let identity = PlacementIdentity::of(&dir).expect("a plain directory has an identity too");
    identity.check(&dir).unwrap();
    // Move the old directory aside rather than remove it: while it
    // still exists its inode cannot be handed to the new directory, which a
    // remove-and-create within one birth-time tick otherwise gets back (seen
    // under load), making the two indistinguishable by construction.
    std::fs::rename(&dir, temp.path().join("workspace-old")).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    assert!(
        identity.check(&dir).is_err(),
        "a recreated directory was accepted"
    );
}

#[test]
fn git_init_inside_a_supplied_plain_workspace_keeps_its_placement() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("workspace");
    std::fs::create_dir_all(&dir).unwrap();
    let identity = PlacementIdentity::of(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    identity
        .check(&dir)
        .expect("legitimate work inside the workspace changed its placement");
}

#[test]
fn a_directory_whose_file_identity_cannot_be_read_has_no_placement() {
    let born = Some(std::time::SystemTime::now());
    let error = Stamp::from_parts(PathBuf::from("/workspace"), None, born)
        .expect_err("a path and a creation time alone were accepted as a placement");
    assert!(error.contains("file identity"), "{error}");
}

#[test]
fn placement_compares_the_full_volume_serial_and_128_bit_file_id() {
    let stamp = |volume, id| {
        Stamp::from_parts(PathBuf::from("workspace"), Some((volume, id)), None).unwrap()
    };
    let original = stamp(7, 11);
    assert_ne!(original, stamp(7, (1u128 << 64) | 11));
    assert_ne!(original, stamp((1u64 << 32) | 7, 11));
}

/// Exercise the real Windows lookup on an existing directory whose handle
/// cannot be opened, rather than injecting a missing identity into a stamp.
#[cfg(windows)]
#[test]
fn placement_refuses_a_directory_when_the_real_identity_lookup_fails() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

    let temp = tempfile::tempdir().unwrap();
    let metadata = std::fs::metadata(temp.path()).unwrap();
    let _exclusive = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(temp.path())
        .unwrap();
    assert_eq!(file_identity(temp.path(), &metadata), None);
    assert!(PlacementIdentity::of(temp.path()).is_err());
}

/// On ext4 a directory removed and made again at the same path usually
/// gets the same inode back, and its birth time often falls in the same
/// clock tick, so (device, inode, birth) alone accepted the replacement.
/// Every one of these tries must be refused. The count of tries in which the
/// old signals alone collided is printed, so a run shows the case was hit.
#[test]
fn a_directory_removed_and_made_again_in_a_tight_loop_is_never_the_same() {
    const TRIES: usize = 500;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("workspace");
    let (mut accepted, mut old_signals_collided) = (0, 0);
    for _ in 0..TRIES {
        std::fs::create_dir(&dir).unwrap();
        let identity = PlacementIdentity::of(&dir).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        let now = PlacementIdentity::of(&dir).unwrap();
        if (now.dir.node, now.dir.born) == (identity.dir.node, identity.dir.born) {
            old_signals_collided += 1;
        }
        if identity.check(&dir).is_ok() {
            accepted += 1;
        }
        std::fs::remove_dir(&dir).unwrap();
    }
    eprintln!(
        "remove and make again: (device, inode, birth) collided in {old_signals_collided} of {TRIES}; \
         the replacement was accepted in {accepted} of {TRIES}"
    );
    assert_eq!(
        accepted, 0,
        "a directory removed and made again at the same path was accepted as the same placement \
         in {accepted} of {TRIES} tries"
    );
}

/// Work inside the directory changes its contents, its modification time and
/// its change time, but not its generation: still the same placement.
#[test]
fn work_inside_the_directory_keeps_its_placement() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("workspace");
    std::fs::create_dir(&dir).unwrap();
    let identity = PlacementIdentity::of(&dir).unwrap();
    identity.check(&dir).unwrap();
    std::fs::write(dir.join("out.txt"), "first").unwrap();
    identity
        .check(&dir)
        .expect("creating a file changed the placement");
    std::fs::write(dir.join("out.txt"), "second, longer").unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();
    identity
        .check(&dir)
        .expect("modifying a file changed the placement");
    std::fs::remove_file(dir.join("out.txt")).unwrap();
    std::fs::remove_dir(dir.join("sub")).unwrap();
    identity
        .check(&dir)
        .expect("deleting files changed the placement");
    assert_eq!(PlacementIdentity::of(&dir).unwrap(), identity);
}

/// Without the generation (here: a directory the holder may not read, so it
/// cannot be opened for the ioctl) the identity is the older (device, inode,
/// birth) one: no error, no panic, still the same placement.
// unix-only: the test makes a directory unreadable with unix permission bits (PermissionsExt)
#[cfg(unix)]
#[test]
fn a_directory_that_cannot_be_opened_for_its_generation_falls_back_to_the_old_comparison() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("workspace");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
    if std::fs::File::open(&dir).is_ok() {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        eprintln!("skipped: the permission bits do not bind this user (root)");
        return;
    }
    // Read everything while the directory is unreadable, restore the bits
    // before asserting so the temporary directory can always be removed.
    let identity = PlacementIdentity::of(&dir);
    let again = PlacementIdentity::of(&dir);
    std::fs::write(dir.join("out.txt"), "work").unwrap();
    let checked = identity
        .as_ref()
        .map(|identity| identity.check(&dir))
        .map_err(String::clone);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let identity = identity.expect("an unreadable directory still has a placement");
    assert_eq!(identity.dir.generation, None);
    assert_eq!(again.unwrap(), identity);
    checked
        .unwrap()
        .expect("the fallback comparison refused the same directory");
}

/// A file system without FS_IOC_GETVERSION (tmpfs) records no generation and
/// keeps the old comparison, with no new error for callers.
// linux-only: the test runs on /dev/shm, a tmpfs that records no generations
#[cfg(target_os = "linux")]
#[test]
fn a_file_system_without_generations_falls_back_to_the_old_comparison() {
    let shm = Path::new("/dev/shm");
    if !shm.is_dir() {
        eprintln!("skipped: no /dev/shm on this host");
        return;
    }
    let temp = tempfile::tempdir_in(shm).unwrap();
    let identity = PlacementIdentity::of(temp.path()).expect("a tmpfs directory has a placement");
    assert_eq!(identity.dir.generation, None, "tmpfs reported a generation");
    std::fs::write(temp.path().join("out.txt"), "work").unwrap();
    identity.check(temp.path()).unwrap();
}
