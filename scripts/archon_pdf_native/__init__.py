"""Native-coordinate block extraction for born-digital PDFs, as a package.

The command is `scripts/archon_pdf_native_sidecar.py`, which loads this package from the folder beside it
and calls `main.main()`; the usage, the engines and the exit codes are in `main.py`'s docstring (what
`--help` prints). One module per stage, in the order the data passes through them:

- model: the blocks every engine produces
- tsv: the tsv engine (`pdftotext -tsv`)
- glyph_tables, glyph_repair, doubled_glyphs: fonts whose glyphs read as the wrong characters
- clipped_text: text the page does not show
- mupdf_chars, mupdf_layout, table_columns, table_rows, table_cells, engines: the pymupdf and hybrid engines
- common: block helpers and patterns several stages share
- postprocess, blocks: running heads, two-column order, tsv tables, paragraphs and block kinds
- front_pages, heading_styles, headings, note_signs, footnotes: cover pages, section headings, footnotes
- equations, native_equations: display equations (Marker's, merged; the PDF's own, kept)
- reference_lines, reference_entries, references: reference lists, one entry per row
- text_kinds: figure text, code blocks and tables set as text
- output: the pipeline in order and the Marker-format tree
- selftest, native_extras, main: the selftest, block font sizes and figure placements, the command line

The package imports nothing at load time beyond the standard library; PyMuPDF, pymupdf4llm and onnxruntime
are imported by the engines that need them.
"""
