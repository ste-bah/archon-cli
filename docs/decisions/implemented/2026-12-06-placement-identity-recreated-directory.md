# Implemented: the inode generation tells apart a directory removed and made again

- **Status:** Implemented
- **Date:** 2026-12-06
- **Area:** agent workspaces — [`crates/archon-tools/src/placement_identity.rs`](../../../crates/archon-tools/src/placement_identity.rs)

## The problem

`PlacementIdentity` records which directory an agent was placed in: device, inode and, where the file system has
one, the time of birth. `check` refuses the path when they differ. ext4 gives a freed inode straight to the next
directory, and the kernel takes times of birth from a coarse clock. So a directory removed and quickly made again at the
same path could have all three the same, and it was accepted.

Measured on ext4 with Linux 6.6, each 500 times:

| What was done | Result |
|---|---|
| `mkdir`, `stat`, `rmdir`, `mkdir` in a shell | inode and birth the same in 300 (204 in an earlier run) |
| `check` before the change | 484 accepted |
| `check` after the change | 0 accepted, although device, inode and birth were the same in 481 |
| `FS_IOC_GETVERSION` before and after | inode the same in 500, inode and generation the same in 0 |

## The decision

The identity also has the inode's generation number, read with `FS_IOC_GETVERSION`. A file system that uses an inode
again gives it a new generation (ext2/3/4, XFS, Btrfs, F2FS). Work inside the directory does not change it. The identity
of the git directory has it too.

The number is read from an open handle. If the handle is not the directory whose metadata was read before, the
directory was replaced in between, and `of` returns an error.

## What it does not cover

Without a generation, the comparison is the old one, with its gap:

- on every system but Linux and Android. Windows compares the 128-bit file ID, macOS device, inode and birth.
  Whether they reuse an identity that fast was not measured.
- on a file system without the ioctl, such as tmpfs.
- when the directory may not be opened for reading, because the ioctl needs a readable handle.

If the number could be read at first and not later, the two identities differ and the path is refused.

## What was turned down

- **A file with a random token in the directory.** It puts a file in the agent's workspace that the agent did not write,
  and listings, diffs and `git status` show it. The agent can delete it, which gives a false alarm, and a replacement can
  have a copy of it, which gives a false pass. It also needs write access, for what is otherwise a read.
- **The directory's `st_ctime`.** It changes with every entry made, renamed or removed inside, so ordinary work would
  look like another directory. When a directory is made, it comes from the same coarse clock as the time of birth.
