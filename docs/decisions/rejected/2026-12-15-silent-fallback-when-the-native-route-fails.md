# Rejected: fall back with a warning when the native PDF route cannot run

- **Status:** Rejected
- **Date:** 2026-12-15 (turned down on 2026-12-02)
- **Area:** PDF ingest — [`crates/archon-docs/src/pdf_native_source.rs`](../../../crates/archon-docs/src/pdf_native_source.rs), [`crates/archon-policy/src/models_pdf.rs`](../../../crates/archon-policy/src/models_pdf.rs)
- **Chosen instead:** [no silent fallback](../implemented/2026-12-15-no-fallback-from-the-native-pdf-route.md)
- **Reopened in part:** the first of the two proposals below, `tsv` as the default engine, was taken later
  ([the note](../implemented/2026-12-15-tsv-is-the-default-pdf-engine.md)). The second, going on with flat text when a package
  is missing, stays rejected, and this note is the reason.

## What was proposed

The default engine was `hybrid`, which needs Python packages that a stock machine does not have. Two ways to keep
`archon docs ingest` working there were proposed:

1. **Make `tsv` the default engine.** It needs only poppler and any Python 3. Users who want the layout
   model's tables would set `pdf_native_engine = "hybrid"`.
2. **Treat a missing package like a failed document.** Print a warning, store `pdftotext`'s flat text
   and go on.

## Why it was turned down

**Both end in a run that looks like a success but gave a poorer result than archon can give.**

- **Flat text has no boxes.** Its chunks get no `doc_chunk_spatial` rows, so a quote cannot be traced to
  a place on the page. An earlier version of this route recorded such a document as `Ingested`, with a
  warning in the run's output as the only sign.
- **`tsv` misses most tables.** On the corpus in the
  [hybrid engine's note](../implemented/2026-09-25-hybrid-engine.md) it found 202 tables and `hybrid`
  found 2,266. The users who would get the poorer result are the ones who do not know there is a choice.
- **Every document has the same problem.** With a warning per document, one missing package becomes a
  long list of warnings, and every document has to be reprocessed once it is installed.

A user may still ask for the poorer result, and the policy has settings for it. What was turned down is
archon choosing it for them.

## What was done instead

At the time of this note `PdfNativeEngine` defaulted to `Hybrid`; it is `Tsv` since the
[later decision](../implemented/2026-12-15-tsv-is-the-default-pdf-engine.md). The rest stands: archon always passes `--engine`,
so the sidecar never chooses, and a missing dependency has its own exit code, 4, which stops the run and
names the install step. The install scripts set up the environment, and `archon docs doctor` checks it.

## What would change this

- **The project decides that a default install must not need Python packages.** Then change the default
  engine in `models_pdf.rs`, where it is visible, and not at run time. This has happened
  ([the note](../implemented/2026-12-15-tsv-is-the-default-pdf-engine.md)).
- **The store records which engine read each document, and archon reads the poorer ones again by itself
  once the environment is there.** A fallback would then be visible and temporary.
