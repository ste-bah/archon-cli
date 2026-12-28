# Implemented: the OCR of embedded images is turned off per corpus, not in the code

- **Status:** Implemented
- **Date:** 2026-09-23
- **Area:** PDF ingest — [`crates/archon-docs/src/pdf.rs`](../../../crates/archon-docs/src/pdf.rs), [`crates/archon-policy/src/models_pdf.rs`](../../../crates/archon-policy/src/models_pdf.rs) (`extract_embedded_images`)
- **User-facing page:** [the PDF passes and their settings](../../integrations/vlm.md)

## The decision

A corpus of journal papers was ingested without the OCR of the images embedded in its PDFs. This is a setting
of that corpus's policy: `extract_embedded_images = false` under `[policy.docs.pdf]`. The default in the code
stays `true`.

## Why

Measured on ten of the papers, 171 pages:

- **The OCR took most of the time.** It ran for 226 s, mostly on plots that gave no text. For the whole corpus,
  8,339 pages, that comes to about 3 hours. Without it the ingest would take minutes.
- **Its chunks crowded the search.** 118 of 259 chunks were text from images. The first hit of the first test
  query was a fragment of a figure.
- **They are not paragraphs.** They have no blocks with boxes, so the paragraph layer has no row for them.

Tables do not need this OCR: the native extractor reads them from the PDF's own text.

## What it costs

Text inside raster figures, such as axis labels and legends, cannot be searched. A PDF that is
only a scan is not affected: its pages are still rendered and read.

## What was turned down

**Keep the OCR and filter its chunks out of each query.** Every document would still pay for it at ingest, and
the chunks would still be in the vector store.

## What would change this

A corpus whose figures must be searchable. Set the key to `true` and run `archon docs reprocess` on its documents.
