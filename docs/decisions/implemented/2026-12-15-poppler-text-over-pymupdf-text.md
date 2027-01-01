# Implemented: the stored text of a born-digital PDF is poppler's, not PyMuPDF's

- **Status:** Implemented
- **Date:** 2026-12-15 (the engine was chosen on 2026-09-25)
- **Area:** native PDF extraction — [`scripts/archon_pdf_native/engines.py`](../../../scripts/archon_pdf_native/engines.py) (`extract_hybrid`), [`tsv.py`](../../../scripts/archon_pdf_native/tsv.py)
- **Measurements:** [hybrid native engine](2026-09-25-hybrid-engine.md)
- **Turned down:** [PyMuPDF's text for prose](../rejected/2026-12-15-pymupdf-text-for-prose.md)
- **Changed since:** `hybrid`, which this note describes, is now turned on by the policy; the default engine
  is `tsv` ([the note](2026-12-15-tsv-is-the-default-pdf-engine.md)). Its words are poppler's too, so the decision holds for both.

## The decision

The default engine, `tsv`, reads poppler's text and nothing else. The `hybrid` engine reads every document
with two PDF libraries and takes different things from each:

| Taken from | What |
|---|---|
| poppler (`pdftotext -tsv`, spaced as `pdftotext` prints the line) | the words of the prose and of the table cells, and their boxes |
| PyMuPDF and PyMuPDF Layout | table regions and cell boxes, font sizes and styles, the outline, figure placements |

With `hybrid`, PyMuPDF's characters reach the store in two narrow cases, both counted on stderr:

- **A character poppler could not read.** Where poppler prints a bad character, `repair_glyph_maps`
  ([`glyph_repair.py`](../../../scripts/archon_pdf_native/glyph_repair.py)) looks the glyph up, first
  in MuPDF's text.
- **A table cell without a poppler word.** `cells_from_words`
  ([`table_cells.py`](../../../scripts/archon_pdf_native/table_cells.py)) keeps pymupdf4llm's text
  when no poppler word touches the cell, or when the table came without a cell matrix.

## Why

- **PyMuPDF's text lost words that poppler keeps.** The rejected note has the details.
- **Both routes use one reader.** archon already read text layers with `pdftotext`
  (`extract_text_layer` in [`crates/archon-docs/src/pdf.rs`](../../../crates/archon-docs/src/pdf.rs)),
  so the native route and the flat one get their words from the same place.
- **Anyone can check a stored quote.** `pdftotext -f <page> -l <page> <file> -` prints poppler's text
  of the page, without archon and without Python.

## What it costs

The `hybrid` engine needs both libraries, and both read each document. poppler also leaves out some
glyphs that have no character mapping, such as large delimiters and exponents in display math.

## What would change this

A PyMuPDF text layer that meets the conditions in the rejected note. The rest of the pipeline does not
depend on this choice: `extract_pymupdf` returns the same kind of blocks.
