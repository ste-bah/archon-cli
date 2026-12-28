//! Regression tests for Tokio shutdown panic fix.
//!
//! Proves the archon binary does NOT panic with
//! "A Tokio 1.x context was found, but it is being shutdown"
//! during clean exit.
//!
//! Hermetic: the child runs with a cleared environment, a scratch home
//! and configuration, and the `local` provider pointed at an in-process stub
//! on 127.0.0.1 that answers with one fixed, tool-free reply. No host
//! configuration, credential or provider is reachable from the child.

use std::io;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[path = "support/shutdown_stub_provider.rs"]
mod shutdown_stub_provider;

use shutdown_stub_provider::{
    CHAT_PATH, IsolatedHome, MODELS_PATH, RecordedRequest, STUB_REPLY_TEXT, StubProvider,
    stub_chat_sse,
};

// The subject is the absence of the shutdown panic, not the run time. With
// the stub in place of a live provider the child needs a few seconds (measured
// 6.6 s to 12.2 s against a real provider); this bound only stops a
// hung child.
const CHILD_TIMEOUT: Duration = Duration::from_secs(60);

/// Locate the archon binary via the standard Cargo env var.
fn archon_bin() -> Option<PathBuf> {
    std::env::var_os("CARGO_BIN_EXE_archon").map(PathBuf::from)
}

/// Helper: spawn archon with piped stdin, send input after a delay, capture stderr.
async fn run_archon_with_input(
    isolated: &IsolatedHome,
    args: &[&str],
    stdin_bytes: &[u8],
    presleep_ms: u64,
) -> std::io::Result<std::process::Output> {
    let bin = archon_bin().expect("CARGO_BIN_EXE_archon not set");
    let mut child = isolated
        .command(&bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdin = child.stdin.take().expect("stdin pipe");
    let stdin_data = stdin_bytes.to_vec();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(presleep_ms)).await;
        let _ = stdin.write_all(&stdin_data).await;
        let _ = stdin.shutdown().await;
    });

    let mut stdout = child.stdout.take().expect("stdout pipe");
    let mut stderr = child.stderr.take().expect("stderr pipe");
    let stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        stdout.read_to_end(&mut buf).await.map(|_| buf)
    });
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        stderr.read_to_end(&mut buf).await.map(|_| buf)
    });

    let status = match tokio::time::timeout(CHILD_TIMEOUT, child.wait()).await {
        Ok(status) => status?,
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("archon did not exit within {CHILD_TIMEOUT:?}"),
            ));
        }
    };

    let stdout = stdout_task
        .await
        .map_err(|e| io::Error::other(format!("stdout reader task failed: {e}")))??;
    let stderr = stderr_task
        .await
        .map_err(|e| io::Error::other(format!("stderr reader task failed: {e}")))??;

    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Starts the stub, runs the child against it, and prints what the stub
/// received so the run's output carries its own record.
async fn run_against_stub(
    label: &str,
    args: &[&str],
    stdin_bytes: &[u8],
    presleep_ms: u64,
) -> (Output, Vec<RecordedRequest>) {
    let stub = StubProvider::start().await;
    let isolated = IsolatedHome::new(&stub.base_url());
    let started = Instant::now();
    let output = run_archon_with_input(&isolated, args, stdin_bytes, presleep_ms)
        .await
        .expect("spawn archon");
    let elapsed = started.elapsed();
    let requests = stub.requests().await;
    println!(
        "{label}: child exited {:?} after {:.2} s; stub {} received {} request(s):",
        output.status.code(),
        elapsed.as_secs_f64(),
        stub.base_url(),
        requests.len()
    );
    for request in &requests {
        println!(
            "  {} {} ({} body bytes)",
            request.method,
            request.path,
            request.body.len()
        );
    }
    // Every request reached the stub on a path it serves: nothing went to an
    // Anthropic-protocol endpoint (the scratch `[api] base_url` points here
    // too, so such a call would be recorded on another path).
    for request in &requests {
        assert!(
            request.path == CHAT_PATH || request.path == MODELS_PATH,
            "{label}: unexpected request to the stub: {} {}",
            request.method,
            request.path
        );
    }
    (output, requests)
}

fn chat_requests(requests: &[RecordedRequest]) -> usize {
    requests
        .iter()
        .filter(|request| request.method == "POST" && request.path == CHAT_PATH)
        .count()
}

fn assert_no_shutdown_panic(stderr: &str) {
    assert!(
        !stderr.contains("A Tokio 1.x context was found, but it is being shutdown"),
        "shutdown panic in stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("panicked at") || !stderr.contains("runtime/time/entry.rs"),
        "runtime/time/entry.rs panic in stderr:\n{stderr}"
    );
}

#[test]
fn stub_reply_carries_no_tool_call() {
    let sse = stub_chat_sse();
    assert!(
        sse.contains(STUB_REPLY_TEXT),
        "stub reply text missing:\n{sse}"
    );
    assert!(
        !sse.contains("tool_calls"),
        "stub reply carries a tool call:\n{sse}"
    );
    assert!(
        !sse.contains("function_call"),
        "stub reply carries a function call:\n{sse}"
    );
}

// ---------------------------------------------------------------------------
// Test 1: interactive mode clean shutdown — no runtime panic
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interactive_mode_clean_shutdown_no_runtime_panic() {
    let (output, requests) = run_against_stub("interactive", &[], b"/q\n", 2000).await;
    let stderr = String::from_utf8_lossy(&output.stderr);

    // The binary may exit non-zero because raw mode fails on piped stdin.
    // That's expected — the test validates NO panic, not success exit code.
    assert_no_shutdown_panic(&stderr);
    // `/q` ends the session before any prompt is sent, so no chat turn (and
    // no tool turn) can happen; whatever the child did send went to the stub.
    assert_eq!(
        chat_requests(&requests),
        0,
        "interactive /q sent a chat request: {requests:?}"
    );
}

// ---------------------------------------------------------------------------
// Test 2: print mode baseline — no runtime panic
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn print_mode_basic_smoke_no_panic() {
    let (output, requests) = run_against_stub("print", &["-p", "echo hello"], b"", 0).await;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_no_shutdown_panic(&stderr);
    // The turn went to the stub and nowhere else: its fixed reply is what
    // the child printed.
    assert!(
        stdout.contains(STUB_REPLY_TEXT),
        "print mode did not print the stub's reply.\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    // Exactly one chat request: the reply has no tool call, so there is no
    // tool result to send back and no second turn.
    assert_eq!(
        chat_requests(&requests),
        1,
        "expected one chat request to the stub, got {requests:?}"
    );
    assert!(
        !stdout.contains("[tool:"),
        "the agent ran a tool.\nstdout:\n{stdout}"
    );
}
