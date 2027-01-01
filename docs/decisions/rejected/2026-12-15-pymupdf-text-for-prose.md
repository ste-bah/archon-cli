# Rejected: take the prose from PyMuPDF's text layer

- **Status:** Rejected as the default; still selectable (`pdf_native_engine = "pymupdf"`)
- **Date:** 2026-12-15 (turned down on 2026-09-25)
- **Area:** native PDF extraction — [`scripts/archon_pdf_native/engines.py`](../../../scripts/archon_pdf_native/engines.py) (`extract_pymupdf`)
- **Chosen instead:** [poppler's text, PyMuPDF's table geometry](../implemented/2026-12-15-poppler-text-over-pymupdf-text.md)

## What was proposed

The `hybrid` engine already needs PyMuPDF for its tables. PyMuPDF also returns text, with a font, a size
and a box for every character, and it can expand ligatures. Using it for the prose too would drop
poppler from the sidecar and read each PDF once. This was tried, and for one day it was the chosen
engine ([the note](../implemented/2026-09-24-pymupdf-engine-with-layout-tables.md)).

## Why it was turned down

**It lost words that poppler keeps, and each cause that was fixed left others.** Text whose glyph boxes
poke outside the MediaBox was dropped, math letters were cut to 16 bits, and accents came detached from
their letters. The repairs are in `extract_pymupdf` and
[`mupdf_chars.py`](../../../scripts/archon_pdf_native/mupdf_chars.py). With all of them in place, the
engine was still further behind the best one, on more documents, than `hybrid`
([table](../implemented/2026-09-25-hybrid-engine.md)).

Wrong letters were a second fault, and the kinds found so far are repaired. PyMuPDF's default flags return the number of
a glyph whose font has no character mapping as if it were a character, so a page of mathematics came out
with Armenian, Indic and Korean letters in it. The engine now clears `TEXT_CID_FOR_UNKNOWN_UNICODE`, looks
the glyph up by its name in the font, and writes U+FFFD, counted on stderr, where that fails. Three more kinds
had other causes and go the same way: control characters from Type 3 fonts, noncharacters from font maps, and
Hangul syllables that were mathematical letters cut to 16 bits. What is left is named in the documentation; the
largest is a Type 3 glyph whose code is a printable character, which is stored as that character
([characters the fonts do not give](../../ingestion/native-extraction.md#characters-the-fonts-do-not-give)).
So the case against this text rests mainly on the words it loses. poppler is not free of the same fault: for a
CID font with no character map at all, `pdftotext` prints the glyph's number as a letter too.

## What was done instead

`extract_hybrid` takes the words from `pdftotext -tsv`, and the table regions and cell boxes from
PyMuPDF Layout. The `pymupdf` engine stays for a user whose PDFs read better with it.

## What would change this

- **A new measurement on PDFs that can be shared**, in which the `pymupdf` engine is no further behind
  `pdftotext`'s words than `hybrid` on any document.
- **poppler stops being available** on a platform archon supports.
