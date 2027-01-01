# Implemented: tests that resolve provider credentials never see the host's login

- **Status:** Implemented
- **Date:** 2026-12-05
- **Area:** credential stores — [`crates/archon-shell/src/credential_paths.rs`](../../../crates/archon-shell/src/credential_paths.rs) (`isolate_stores_for_tests`)

## The problem

`archon_llm::auth::resolve_auth_with_keys` falls back last on the OAuth file in the user's home:
`~/.archon/.credentials.json`, then the deprecated `~/.claude/.credentials.json`. On a developer's machine with a login:

- two tests in `src/runtime/llm_auth_tests.rs` failed, because they found a credential where they expect none;
- two tests in `src/command/workflow_staged_cli_tests.rs`, which check an unreachable critic, built a client from the
  login and sent a real request to the provider.

CI did not show it, because its runners have no login.

## The decision

`isolate_stores_for_tests()` returns a guard. While the guard lives, every credential store that the calling thread
resolves lies under a scratch folder that does not exist. Dropping it restores what was there before. The tests in the
two files take the guard first. `protected_paths()` still lists the real stores, so they stay protected from
writes while a test is isolated.

The function is in the production module. It is `#[doc(hidden)]`, no variable or flag reaches it, and only tests
call it. Without a guard, nothing changes in how a store is found.

**The guard holds for a thread, not for the process.** `src/command/login_tests.rs` points `HOME` at a folder with a
credential file of its own and expects `login` to find it. With a switch for the whole process, such tests would pass
or fail by the order they run in.

The fix was checked on a machine with a login, with the network cut off except for loopback: the two tests in
`llm_auth_tests.rs` failed before the change and pass after it.

## What was turned down

- **A scratch `HOME` for the test process.** In Rust 2024 `set_var` is unsafe, and the tests run in parallel
  threads. It would also move every other path that comes from the home folder, such as the folder of the embedding
  model, where an empty one means a large download. On Windows `dirs::home_dir` does not read `HOME`.
- **`ARCHON_CREDENTIALS_FILE` set to a missing file.** `resolve_auth_with_keys` does not read that variable, and
  setting it changes the environment of the whole process too.
- **Another provider for the two critic tests only.** The request would be gone, but the other tests would still read
  the login, and the next test that resolves credentials would bring the fault back.
