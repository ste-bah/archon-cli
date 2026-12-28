Vendored portable-pty 0.9.0 (MIT), from the locked crates.io source.

Archon changes:

- The Unix spawn hook uses archon-shell's syscall-only descriptor sweep instead
  of allocating through /dev/fd enumeration after fork.
- Unix commands are built with `archon_shell::spawn::command`, and the
  builder's environment is applied with `archon_shell::spawn::replace_environment`,
  so jobserver flags that name inherited descriptors are removed after the
  overlay (the child inherits only stdio).
- The command builder sanitizes jobserver flags when an environment value is
  set and when the base environment is captured.
- The command builder is split at existing impl boundaries to keep source
  files below 500 lines.
- `src/lib.rs` allows six clippy style lints at the crate root (`manual_map`,
  `needless_borrows_for_generic_args`, `option_as_ref_deref`,
  `redundant_field_names`, `single_component_path_imports`,
  `useless_conversion`) so the workspace clippy gate passes without rewriting
  the vendored source.

Other behavior and the Windows backend are unchanged.

Examples and their unused futures/smol dev dependencies are omitted.
