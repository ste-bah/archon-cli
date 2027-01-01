# Implemented: an installed archon runs the PDF sidecar it carries, a development build its checkout's

- **Status:** Implemented
- **Date:** 2026-12-07
- **Area:** native PDF extraction — [`crates/archon-docs/src/pdf_native_script.rs`](../../../crates/archon-docs/src/pdf_native_script.rs)
- **User-facing page:** [which native sidecar script runs](../../ingestion/native-extraction-resolution.md)

## The problem

When nothing named a script, archon looked above its executable, then in the current directory and the four above it,
and only then used the copy in the binary. An installed archon started in an old checkout ran that checkout's older
sidecar without a word. Started in someone else's folder, it ran that folder's Python.

## The decision

The first of these that applies:

1. `pdf_native_script` in the user's or the system's policy; when set, the only place looked;
2. `ARCHON_PDF_NATIVE_SCRIPT`, likewise;
3. for a development build only, the checkout: the nearest of the four directories above the executable that holds both
   `Cargo.toml` and `scripts/archon_pdf_native_sidecar.py`;
4. the copy in the binary, written to `.archon/run/sidecar-<hash>/` in the current directory.

The current directory is never searched. `archon docs doctor` prints the script and why it is that one.

## Why the executable's path decides

The question is whether this binary was built in a checkout. The current directory only says where the command was
started. Symlinks are resolved first, which gives:

- **A symlink** to `<checkout>/target/release/archon` is that development build.
- **A copy**, as `cargo install` makes it, has no checkout above it and runs the script it carries.
- **A build with its target directory outside the checkout** counts as installed. To run an edited script with it, name the
  script with `ARCHON_PDF_NATIVE_SCRIPT`.

Four directories are enough: a test binary in `<checkout>/target/debug/deps/` is four below the checkout.

## What was turned down

- **Search the current directory too, but only under `cargo`.** The variables that `cargo run` sets are missing when
  a binary is started directly from `target/`.
- **Ask for `target` in the executable's path.** A build with another `--target-dir` inside the checkout would no longer
  count as a development build.
- **A script beside an installed binary, without a `Cargo.toml`.** The copy in the binary cannot be out of step with it.
- **The path of the source folder at build time.** It would put the build machine's directories into every binary, and
  it names a folder that other machines do not have. The test `the_script_lookup_reads_no_build_time_path` guards this.
