# Implemented: PyMuPDF Layout reads the tables

- **Status:** Implemented; replaced in part
- **Date:** 2026-09-24
- **Changed since:** this note chose the `pymupdf` engine, for tables and for prose. The prose half was replaced one
  day later by the [hybrid engine](2026-09-25-hybrid-engine.md), which takes the words from poppler. The table half
  stands, for `hybrid` and for `pymupdf`. The default engine is [`tsv`](2026-12-15-tsv-is-the-default-pdf-engine.md), which uses
  neither; the policy turns the other two on.
- **Area:** native PDF extraction — [`scripts/archon_pdf_native/mupdf_layout.py`](../../../scripts/archon_pdf_native/mupdf_layout.py) (`layout_tables`), [`engines.py`](../../../scripts/archon_pdf_native/engines.py) (`extract_pymupdf`)

## The decision

Table regions and cells come from the PyMuPDF Layout model, through `pymupdf4llm` with its OCR off. The cells hold
the PDF's own text. Every page is turned upright first, so the boxes fit the page as it is displayed.

## Why

Measured on 12 PDFs of journal papers, 246 pages, with 114 labeled tables:

| | Tables found | Stray detections | Numbers captured | Cell characters |
|---|---|---|---|---|
| `tsv` | 12 of 114 (10.5 %) | 1 | 97.4 % | 100 % |
| PyMuPDF `find_tables`, default strategy | 20 of 114 | 1 | | |
| PyMuPDF `find_tables`, text strategy | 81 of 114 | 34 | | |
| **PyMuPDF Layout with `pymupdf4llm`'s grid** | **109 of 114 (95.6 %)** | 4 | 99.3 % | 99.9 % |

A grid from the drawn lines (`find_tables`) was compared on all 133 table regions. It never kept more of a
region's words intact.

The prose of the same 12 PDFs and 17 more, against `pdftotext`:

| | `tsv` | PyMuPDF |
|---|---|---|
| Word recall | 93.9 % | 97.0 % |
| Word precision | 98.9 % | 99.1 % |
| Curly quotes | 1,387 of 1,389 | 1,389 of 1,389 |
| Characters above U+FFFF | 160 of 160 | 160 of 160 |
| U+FFFD | 18 | 1 |
| Combining accents, of 401 | 401 | 396 |

These 29 PDFs spoke for PyMuPDF's prose. The 499 PDFs measured for the [hybrid engine](2026-09-25-hybrid-engine.md) did not.

Two faults of the `pymupdf` engine were repaired before these numbers were taken:

- **Accents.** MuPDF writes a separate accent as a character before its letter (`´e`). The engine attaches it.
  In the text stored at that time, 1,005 paragraph rows in 147 documents had such marks.
- **Captions.** MuPDF can put a caption and the first rows of its table into one block. The engine takes table text
  out line by line, so the caption stays.

One was left: on the 17 PDFs, MuPDF gave 36 more control characters than poppler, all in pieces of display equations.
The engine now repairs such a character or writes U+FFFD.

## What was turned down

- **Marker for tables.** It needs a GPU, and how true its prose is was still open.
- **Docling (TableFormer).** It would add a second, heavier stack.
