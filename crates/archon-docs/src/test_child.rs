//! Test helper: run one test of this binary in a child process and read what it wrote.
//!
//! A line an ingest writes to stderr is captured by libtest inside the process that runs the
//! test, so a test that asserts on it (printed once, printed not at all, captured or not) runs
//! the test that makes it in a child and reads the child's own output. It runs on every platform.

use std::process::Output;

/// Runs the test `name` (its full path below the crate) of this test binary in a child process,
/// with `envs` set for it, and returns its output once it passed. With `nocapture` the child's
/// stderr holds every line the test wrote; without it only what went past libtest's capture.
/// The child inherits this process's environment: a caller whose child reads a variable other
/// tests set (the mock poppler tools) is serial with them.
pub(crate) fn run(name: &str, envs: &[(&str, &str)], nocapture: bool) -> Output {
    let exe = std::env::current_exe().expect("this test binary's path");
    let mut command = archon_shell::spawn::command(exe);
    command.args(["--exact", name, "--test-threads=1"]);
    if nocapture {
        command.arg("--nocapture");
    }
    command.envs(envs.iter().copied());
    let out = command.output().expect("start the child test");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{name} did not run and pass in the child ({}):\n{stdout}\n{}",
        out.status,
        stderr(&out)
    );
    out
}

/// The child's stderr as text.
pub(crate) fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}
