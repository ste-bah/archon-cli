# Implemented: clippy warnings are fixed, and the lints that are allowed have a reason

- **Status:** Implemented
- **Date:** 2026-12-05
- **Area:** `cargo clippy --workspace --all-targets -- -D warnings`, a step of [`scripts/ci-gate.sh`](../../../scripts/ci-gate.sh); `[workspace.lints.clippy]` in [`Cargo.toml`](../../../Cargo.toml)

## The decision

The command reported 351 places in 196 files. Each one was fixed, or the lint is allowed as close to the place
as possible, with the reason beside it. One lint is allowed for whole crates.

| Lint | Where it is allowed | Why |
|---|---|---|
| `result_large_err` | `archon-llm` and `archon-sdk`, which opt in to the workspace lints (78 places) | The errors are `LlmError`, `AuthError` and, in the web handlers, axum's `Response`. Every provider API returns them unboxed. Boxing them would change every signature and match arm for no measured gain. |
| `result_large_err` | nine functions of `archon-core` (`autocompact.rs`, `autocompact_summary.rs`, `provider_transport.rs`, `segment_compaction_runtime.rs`) and `resolve_configured_auth` in `src/runtime/llm_auth.rs` | They pass on the same errors. These crates do not opt in. |
| `too_many_arguments` | `spawn_background` in `archon-core`; `update_gt_run_status`, `execute_specialist_call` and `repair_judged_artifact` in `archon-pipeline`; `read_result` in `archon-tools`; `serve_connection` in `tests/support/` | A struct built for the call would only rename the arguments. |
| `useless_concat` | `shared_redactor` in `archon-observability` | A test in `archon-llm` compares the file byte for byte with a frozen copy. |
| `redundant_closure_call`, outside tests | five files in `src/command/`: `workflow_acceptance_live_root.rs`, `workflow_host_command_integrity.rs`, `workflow_host_command_groups_recover.rs`, `workflow_task_set_publish_journal.rs`, `workflow_host_staging_pause.rs` | The closure holds a fault hook that exists only in tests. Clippy sees the build without it, and its automatic fix deletes the hook. |
| `duplicate_mod` | `addition` in `workflow_acceptance_passability_setup.rs`, `build_fingerprint` in `pipeline_workflow_llm_identity_tests.rs`, `origin_stamp` in `workflow_decompose_landing_reconcile_tests.rs`, `schema` in `tests/support/workflow_decomposition_judge_reply.rs` | The file is included in two modules on purpose. |
| `await_holding_lock` | one test each in `workflow_live_v2_lost_ownership_tests.rs` and `workflow_script_tools_tests.rs` | The lock keeps other tests from changing the environment until the awaited call is done. |
| `module_inception` | `successor_reuse_tests` in `workflow_host_command_exec_live_tests.rs` | Another name would change the path of every test in the file. |
| `neg_cmp_op_on_partial_ord` | `column_crop_bbox` and `detect_gutter` in `archon-docs` | `!(width > 0.0)` also refuses NaN; `width <= 0.0` would not. |
| six style lints | the root of `vendor/portable-pty` | The vendored source stays comparable with its origin. They are listed in [`ARCHON-PATCH.md`](../../../vendor/portable-pty/ARCHON-PATCH.md). |

Older `#[allow]` lines are not in this table.

## Read an automatic fix before you keep it

Three of clippy's suggestions were not taken as proposed:

- `unnecessary_fold` in `topology_lint/fidelity_critic.rs`: the proposed `any(..)` stops at the first hit, but every
  refusal class must be recorded. It is written with `filter(..).count() > 0`.
- `nonminimal_bool` in `workflow_live_v2_script_host_history.rs`: the proposal changed the order of the operands, and
  with it when `outcome_logic_holds` runs. The order is kept.
- `nonminimal_bool` in `archon-workflow`'s `fidelity_audit_check.rs`: the proposal compared an unsigned count with `<= 0`, which clippy
  refuses as well. It is written `== 0`.

## What was turned down

**Box the large errors where clippy reports them.** Code that passes the same error on would then have two forms of it.
