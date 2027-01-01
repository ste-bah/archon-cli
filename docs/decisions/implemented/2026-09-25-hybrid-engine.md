# Implemented: the hybrid engine, poppler's text with PyMuPDF Layout's tables

- **Status:** Implemented; turned on by the policy
- **Date:** 2026-09-25
- **Changed since:** `hybrid` was the built-in default from 2026-12-06 to 2026-12-15. The default is now
  `tsv` ([the note](2026-12-15-tsv-is-the-default-pdf-engine.md)). What the engine does, and the measurements, stand.
- **Replaces:** the prose half of [PyMuPDF Layout reads the tables](2026-09-24-pymupdf-engine-with-layout-tables.md)
- **Area:** native PDF extraction — [`scripts/archon_pdf_native/engines.py`](../../../scripts/archon_pdf_native/engines.py) (`extract_hybrid`)
- **User-facing page:** [the PDF engines](../../ingestion/engines.md)

## The decision

With `pdf_native_engine = "hybrid"` under `[policy.docs.pdf]`:

- The words come from poppler (`pdftotext -tsv`), the program whose text the
  [ingestion checks](2026-12-15-ingestion-checks-as-python-scripts.md) compare with. There are
  [two narrow exceptions](2026-12-15-poppler-text-over-pymupdf-text.md#the-decision).
- The PyMuPDF Layout model, through `pymupdf4llm` with its OCR off, gives the table regions and the cell boxes.
  poppler's words inside a region leave the prose and fill the cells.
- The table heuristic of `tsv` does not run.

## Why

Measured on 499 PDFs of journal papers against `pdftotext`, with every repair applied to every engine:

| | `tsv` | `pymupdf` | `hybrid` |
|---|---|---|---|
| Word recall | 97.24 % | 96.86 % | 97.24 % |
| Documents more than 1 point behind the best engine | 21 | 91 | 20 |
| Documents more than 5 points behind | 0 | 3 | 0 |
| Tables | 202 | 2,266 | 2,266 |
| C0 control characters | 4,302 | 6,034 | 4,300 |

- **MuPDF's text lost words that poppler keeps.** The causes that were found are repaired, but others can be left
  ([the rejected note](../rejected/2026-12-15-pymupdf-text-for-prose.md)).
- **`hybrid` keeps the tables.** On the 114 labeled tables of the earlier note it finds 109 and captures 100 % of
  the numbers.

## What it costs

- **Word precision** is 99.06 %, against 99.18 % with `tsv`.
- **Two programs read each document.** The extraction takes about 0.4 s per page.
- **Python packages that archon does not ship.** Archon looks for them in `.archon/venv-native` in the user's home
  folder, unless the user names another interpreter.
- **poppler's own faults stay**, such as ligature characters in some PDFs and fonts that map a minus to `⫺`.

## What was turned down

- **`pymupdf`:** see above, and [what would reopen it](../rejected/2026-12-15-pymupdf-text-for-prose.md#what-would-change-this).
- **`tsv` alone:** 202 tables against 2,266. It became the default later, for
  [another reason](2026-12-15-tsv-is-the-default-pdf-engine.md#why), and `hybrid` stayed for the tables.
