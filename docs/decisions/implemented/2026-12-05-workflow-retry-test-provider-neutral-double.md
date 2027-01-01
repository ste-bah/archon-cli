# Implemented: the workflow retry test speaks HTTP itself and names no provider

- **Status:** Implemented
- **Date:** 2026-12-05
- **Area:** [`crates/archon-workflow/src/llm_retry_connection_tests.rs`](../../../crates/archon-workflow/src/llm_retry_connection_tests.rs), [`scripts/check-banned-imports.sh`](../../../scripts/check-banned-imports.sh)

## The problem

`archon-workflow` must not name a provider, and `check-banned-imports.sh` fails when a file under its `src` does. The
test `llm_retry_recovers_on_fresh_sockets_after_sleep_without_spinning` imported `OpenAiProvider` to drive a real
HTTP client against a local socket.

## The decision

The import is gone. The test's stand-in sends the request itself, with the two shared pieces that the test is about:

- `archon_llm::transport_http::client_builder()`, the connection policy that every native provider builds its client
  from. It keeps no idle connections, so an attempt after the host slept opens a fresh socket.
- `archon_llm::provider_fault::{from_transport, from_status}`, which make the typed errors that
  `run_agent_with_transient_retry` takes for transient.

That each provider does use `client_builder()` is tested in `archon-llm` (`connection_tests::assert_fresh_connections`).
The OpenAI provider's decoding of the stream is no longer part of this test, which never checked it.

The test still fails when the policy is broken: with `pool_max_idle_per_host(usize::MAX)` it stops at "attempt after
sleep reused the dead socket".

## What was turned down

- **An entry in an allowlist.** This part of the script has none. Adding one would let a workflow file name a
  provider, which the ban is there to prevent, for a test that does not need it.
- **Moving the test to `crates/archon-workflow/tests/`**, which the script does not read. That hides the import
  and does not remove it. The test also uses a helper that is private to the crate.
