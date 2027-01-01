# Implemented: the checks of a finished ingest are Python scripts

- **Status:** Implemented
- **Date:** 2026-12-15 (decided on 2026-11-16)
- **Area:** checks on a finished ingest — [`scripts/ingestion/`](../../../scripts/ingestion/), and the job `ingestion-python-tests` in [`.github/workflows/ci.yml`](../../../.github/workflows/ci.yml)
- **Turned down:** [port them to Rust now](../rejected/2026-12-15-rust-port-of-the-ingestion-checks-now.md)

## The decision

Four scripts check a store after an ingest. They run the built `archon` and parse what it prints.

| Script | What it compares |
|---|---|
| [`reconcile.py`](../../../scripts/ingestion/reconcile.py) | a list of file hashes with the documents in the store, in both directions |
| [`random_sentence_check.py`](../../../scripts/ingestion/random_sentence_check.py) | sentences that `pdftotext` reads in the PDFs with what `docs verify-quote` finds: the verdict, the page, and that there is a box |
| [`locate_roundtrip.py`](../../../scripts/ingestion/locate_roundtrip.py) | stored sentences with the text `pdftotext` reads inside the boxes that `locate.py` finds for them |
| [`audit_paragraphs.py`](../../../scripts/ingestion/audit_paragraphs.py) | each sampled paragraph's recorded hash with the hash of its text in the store; also its box, page and role. Two other modes check section paths and raw glyph codes |

They exit with 0 when they looked and found nothing wrong, with 1 when they found a problem or had nothing
to look at, and with 2 when the check could not be made. No ingest runs them: they are run by hand, from
the folder the ingest ran in.

## Why

- They stand outside the code they check, so a bug in archon's text or box handling is not on both sides of
  the comparison. The [rejected note](../rejected/2026-12-15-rust-port-of-the-ingestion-checks-now.md#why-it-was-turned-down)
  has the argument.
- Python that no CI job runs can break without anyone seeing it. The scripts therefore came with their job.

## The bars

The two checks that draw sentences pass at a share of good ones, because a sound store does not reach all of
them. The first bars (0.98 of 50 sentences, 0.95 of 20) came without a measurement, and sound stores missed
them. Most misses were faults of the checks: letters set into each other, as in TeX's logo, were split into
boxes that read each other's letters; letters of a neighboring line were read as the box's own in fonts with
tall boxes; and a margin number, a heading or a caption was drawn as part of a sentence. Those are fixed.

The bars now rest on two stores of six public PDFs each, from the TeX Live documentation: `lppl`, `ltnews25`,
`webcomp`, `lamport-manual`, `syntonly`, `tulm`; and `sample-sigconf` (acmart), `achemso-demo`, `natbib`,
`ltubguid`, `apsguide4-2`, `asmeconf-template`. Each was checked with seeds 1 to 10.

| Check | Sound, first store | Sound, second store | Planted faults | Bar |
|---|---|---|---|---|
| `locate_roundtrip.py`, 50 sentences | 50 ten times | 50 49 50 49 50 49 48 48 50 50 | 28 to 37 | 0.96 (48) |
| `random_sentence_check.py`, 60 sentences | 60 ten times | 59 59 60 58 59 59 58 58 58 57 | 38 to 55 | 0.95 (57) |

The faults were planted in copies of the first store, in two of its six documents: the source's pages reversed
(both checks), moved by 40 points (the round trip), replaced by another document's or missing from the store
(the sentence check). Each failed on all ten seeds. In three runs with 20 sentences the missing pages
gave 16, 17 and 18 good ones, too near the bar of 19, so the default is 60.

- What a sound store still misses is text of tables and display equations, code after a colon, and a page header
  without a full stop. A corpus with more of these than the twelve can need a lower `--min`.
- A fault in a few sentences of a large store is found only if the draw meets it.

## What it costs

- They need Python 3, poppler for the two that read PDFs, and a built `archon`.
- They depend on the form of archon's printed output. The tests use a stand-in for the binary, so they do
  not notice when that form changes. A list of documents or an answer of `verify-quote` that the scripts
  cannot read ends with exit code 2, not with a pass.
- `audit_paragraphs.py` reads both hashes from `corpus-index dump-paragraphs`, so it relies on archon to hash
  the stored text. It does not read the PDF.
- No check compares the box that archon stores with the page. `locate.py` uses the stored boxes only to choose
  which words of the page to search, and the sentence check only asks that there is a box.

## Where it is tested

In [`scripts/ingestion/tests/`](../../../scripts/ingestion/tests/), on PDFs the tests write themselves. Each
of the four scripts is shown to pass on a sound store and to fail on one planted fault at a time. The CI job
also runs the native PDF sidecar's own Python tests and its selftest, and it fails when no test is collected.
It installs the sidecar's packages from
[`scripts/pdf-native-requirements.txt`](../../../scripts/pdf-native-requirements.txt), the file the install
scripts use, so the tests run against the versions a user gets.

## What would change this

The conditions are in the
[rejected note](../rejected/2026-12-15-rust-port-of-the-ingestion-checks-now.md#what-would-change-this).
