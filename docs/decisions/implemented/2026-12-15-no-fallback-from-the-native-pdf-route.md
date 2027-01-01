# Implemented: no silent fallback from the native PDF route

- **Status:** Implemented
- **Date:** 2026-12-15 (decided on 2026-12-02)
- **Area:** PDF ingest — [`crates/archon-docs/src/pdf_native_env.rs`](../../../crates/archon-docs/src/pdf_native_env.rs), [`ingest_pdf.rs`](../../../crates/archon-docs/src/ingest_pdf.rs), [`admissibility.rs`](../../../crates/archon-docs/src/admissibility.rs)
- **Turned down:** [fall back with a warning](../rejected/2026-12-15-silent-fallback-when-the-native-route-fails.md)
- **Changed since:** which engine runs with nothing configured: `tsv`, no longer `hybrid`
  ([the note](../implemented/2026-12-15-tsv-is-the-default-pdf-engine.md)). What a failure does is as decided here.

## The decision

A born-digital PDF is read by the engine that the policy names, or by the default engine when it names
none, or it is not ingested. A failure never changes the engine, and it never leaves a document
`Ingested` on text without coordinates.

| What failed | What ingest does |
|---|---|
| The environment: no interpreter, no sidecar script, no `pdftotext`, or a missing package that the engine needs (the sidecar's exit 4) | The document is `Failed`, the error says what is missing and how to fix it, and the run stops. |
| The sidecar's output: a block kind or a `native_extras` version this binary does not read | The document is `Failed`; the run goes on. |
| One document: the sidecar fails on it, times out, crashes (a death by signal is retried once) or finds no blocks | Marker, if it is configured. Without Marker, or when Marker's own sidecar fails too, flat text with a warning and the `pdf_bbox_fallback` flag. The admissibility gate refuses that: the document is `Failed`; the run goes on. |

In the last case the flat text is written, but the document is not admitted. Setting
`ARCHON_ADMISSIBILITY` to `warn` or `off` admits it.

## Why

A missing dependency fails every PDF in the same way. Going on would turn one problem that is easy to
fix into a store full of poorer documents. A fault in one PDF says nothing about the next one, so it
fails only that document.

## What it costs

A machine without what the engine needs cannot ingest a born-digital PDF. The default engine, `tsv`,
needs poppler and any Python 3: `scripts/install-system-deps.sh`, or the `.ps1`, installs both. A policy
that asks for `hybrid` on a machine without its packages has three ways out:

- install them: `scripts/install-system-deps.sh --with-pdf-native`, or the `.ps1` with `-WithPdfNative`;
- go back to the default, `pdf_native_engine = "tsv"`;
- set `use_pdf_native_extractor = false` in the policy, which gives flat text, also without a Python.

`archon docs doctor` lists what is found and what is missing.

## Where it is tested

In `crates/archon-docs/src/`: `ingest_pdf_native_exit_tests.rs` for exits 3 and 4 (most of them unix only,
because their stand-in sidecars are `sh` scripts), `ingest_pdf_native_script_tests.rs` for the missing script, and
`ingest_pdf_native_kind_tests.rs` for the unknown block kind.

## What would change this

The conditions are in the
[rejected note](../rejected/2026-12-15-silent-fallback-when-the-native-route-fails.md#what-would-change-this).
