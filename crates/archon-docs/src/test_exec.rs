//! Test helper: write a script that a test then runs as a command.
//!
//! The script is written by a child `sh`, never by the test process. A file the test process holds
//! open for writing is inherited by any child another test thread forks in that moment, and until
//! that child execs, running the script fails with ETXTBSY ("Text file busy"). With 8 threads forking,
//! a script written by this process and run at once failed so in 72,239 of 485,600 runs on a 24-core
//! host (2026-10-01); in the suite it showed as a mock `pdfimages` that never ran.

use std::io::Write;
use std::path::Path;
use std::process::Stdio;

pub(crate) fn write_executable(path: &Path, body: &str) {
    let mut child = archon_shell::spawn::command("sh")
        .arg("-c")
        .arg("cat > \"$1\" && chmod 755 \"$1\"")
        .arg("sh")
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start sh to write the test script");
    child
        .stdin
        .take()
        .expect("sh's stdin")
        .write_all(body.as_bytes())
        .expect("send the test script to sh");
    let status = child.wait().expect("wait for sh");
    assert!(
        status.success(),
        "writing {} failed: {status}",
        path.display()
    );
}

/// A stand-in for the sidecar's interpreter that runs `sh` scripts: it drops the Python flags the
/// product puts before the script (`-X` takes a value) and hands the rest to `sh`. Its path.
pub(crate) fn sh_interpreter(dir: &Path) -> String {
    let path = dir.join("sh-interpreter");
    write_executable(
        &path,
        "#!/bin/sh\nwhile :; do case \"$1\" in -X) shift 2 ;; -*) shift ;; *) break ;; esac; done\n\
         exec sh \"$@\"\n",
    );
    path.to_string_lossy().into_owned()
}
