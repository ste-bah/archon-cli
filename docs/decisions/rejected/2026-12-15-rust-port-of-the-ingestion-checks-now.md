# Rejected: port the ingestion checks to Rust now

- **Status:** Rejected for now
- **Date:** 2026-12-15 (turned down on 2026-11-16)
- **Area:** checks on a finished ingest — `archon docs verify-integrity`, and [`scripts/ingestion/`](../../../scripts/ingestion/)
- **Chosen instead:** [Python scripts, with their tests run in CI](../implemented/2026-12-15-ingestion-checks-as-python-scripts.md)

## What was proposed

Four Python scripts check a store after an ingest:

| Script | What it compares |
|---|---|
| `reconcile.py` | a list of file hashes with the documents in the store, in both directions |
| `random_sentence_check.py` | sentences drawn from `pdftotext`'s pages with what `docs verify-quote` finds, page and box included |
| `locate_roundtrip.py` | stored sentences with the text `pdftotext` crops from their boxes |
| `audit_paragraphs.py` | each sampled paragraph's recorded hash with the hash of its text in the store; also its box, page and role |

`archon docs verify-integrity` already exists in Rust. Making the four its sub-checks would give one
command that needs no Python.

## Why it was turned down

- **The scripts are useful because they stand outside archon.** They run the built binary as a user
  does, and two of them read the PDF with `pdftotext`. Inside the crates, the easy way to write the same
  checks is with the code they are checking: its text normalization, its box arithmetic, its queries. The
  same bug would then be on both sides of the comparison.
- **A port adds code to review and no new check.** The scripts were already written and in use, and the
  change that brings the native route is large without them.

Damage that archon can see by itself is checked in Rust on every ingest, without these scripts: the
admissibility gate
([`crates/archon-docs/src/admissibility.rs`](../../../crates/archon-docs/src/admissibility.rs)) and the
completion audit
([`crates/archon-knowledge/src/pipeline/stages.rs`](../../../crates/archon-knowledge/src/pipeline/stages.rs)).

## What is done instead

The scripts are in [`scripts/ingestion/`](../../../scripts/ingestion/): `reconcile.py`,
`random_sentence_check.py`, `locate_roundtrip.py` and `audit_paragraphs.py`. The job
`ingestion-python-tests` in [`.github/workflows/ci.yml`](../../../.github/workflows/ci.yml) runs their tests
and fails when it collects none. What they check and what they cost is in the
[implemented note](../implemented/2026-12-15-ingestion-checks-as-python-scripts.md).

## What would change this

- **A check is wanted on every ingest, or by users without Python.** Port that check, not all four.
- **The scripts keep breaking on changes to archon's printed output.** They parse it. Try machine-readable
  output first; if that is not enough, port them.

A port keeps the outside view: it still reads the PDF with `pdftotext`, and it is shown to fail on a store
with a planted fault that the script also catches.
