# Implemented: `tsv` is the default PDF engine, `hybrid` is turned on by the policy

- **Status:** Implemented
- **Date:** 2026-12-15
- **Area:** native PDF extraction — [`crates/archon-policy/src/models_pdf.rs`](../../../crates/archon-policy/src/models_pdf.rs) (`PdfNativeEngine`), [`pdf_native_env.rs`](../../../crates/archon-docs/src/pdf_native_env.rs), [`doctor.rs`](../../../src/command/docs/doctor.rs)
- **User-facing page:** [the PDF engines](../../ingestion/engines.md)
- **Replaces:** the default in [hybrid native engine](2026-09-25-hybrid-engine.md), in
  [no silent fallback](2026-12-15-no-fallback-from-the-native-pdf-route.md) and in
  [poppler's text](2026-12-15-poppler-text-over-pymupdf-text.md); the first proposal of
  [fall back with a warning](../rejected/2026-12-15-silent-fallback-when-the-native-route-fails.md), which was
  rejected there, is taken here

## The decision

With nothing configured, a PDF with real text is read by `tsv`: poppler's `pdftotext -tsv` and the standard
library of any Python 3. One line of the policy turns on `hybrid`:

```toml
[policy.docs.pdf]
pdf_native_engine = "hybrid"
```

| Case | What archon does |
|---|---|
| No policy file, or a policy without the key | `tsv`, in every ingest command, and in the sidecar started by hand |
| `hybrid`, its packages installed | What it did as the default: the same output, byte for byte |
| `hybrid`, a package missing | An error with the install step. `tsv` does not step in. |
| `tsv`, the packages missing | `archon docs doctor` prints `hybrid route unavailable` and exits 0 |
| `tsv`, poppler or Python missing | An error with the install step, which names no package |

## Why

**A default install must not need software under the AGPL-3.0.** PyMuPDF, `pymupdf-layout` and `pymupdf4llm` are
under it, or under a commercial license. archon does not ship them. But with `hybrid` as the default, every
user had to install them before the first PDF could be read. Now a user who installs them has chosen to.

**A default install should work after one install step.** poppler and Python 3 are packages of every system that
archon supports, and `scripts/install-system-deps.sh` and its Windows counterpart install them without an option.

## What it costs

`tsv` finds few tables and no figures. On 28 PDFs from TeX Live it found 6 tables and `hybrid` found 127; on a
corpus of 499 papers it was 202 against 2,266. The full comparison is on the
[user-facing page](../../ingestion/engines.md#what-you-get-with-each).

The earlier decision against this default named the danger: the users who get the poorer result are the ones who do
not know there is a choice. So archon tells them where they would notice it:

- `archon docs doctor` has a line for `hybrid`, with how to turn it on;
- the stage lines of an ingest, `corpus-index build-elements`, `dump-elements` and `dump-blocks` say that `hybrid` records
  figures and font sizes, when the store has none for the document;
- the pages on ingestion say what is missing.

## What was turned down

- **`hybrid` when its packages are there, else `tsv`.** Two machines with the same policy would then store
  different text for the same PDF, and a broken package would change the result without an error. The engine
  comes from the policy and from nothing else.
- **Removing `hybrid`.** It is the better engine for tables and figures, and a setting is enough to keep it optional.

## Where it is tested

- `crates/archon-policy/src/models_pdf_tests.rs`: the default, with no file, with an empty section and with
  the key.
- `scripts/tests/test_pdf_native_default_engine.py`: the sidecar without `--engine`.
- `scripts/tests/test_pdf_native_packages.py`: what the install scripts install without the option.
- `src/command/docs/doctor.rs`: the lines and the exit of `docs doctor`.
- `crates/archon-knowledge/src/pipeline/engine_tests.rs`: both engines through the whole pipeline, and a document that
  changes from one to the other.
- `src/command/entry_point_parity_tests.rs`: every ingest command runs the default engine.

## What would change this

- **The packages come under a license that a default install can carry**, or the layout model runs without
  them. Then `hybrid` can be the default again: the change is one line in `models_pdf.rs`.
- **`tsv` finds tables and figures about as well.** Then `hybrid` may no longer be worth its packages.
