# The paragraph layer

You can list every paragraph of an ingested PDF with its page, its box, its section and its role (body
text, heading, caption, reference and so on). Each paragraph has an id that depends only on the PDF and
the text, so you can note the id and check it later.

The rows are built during the ingest. If you have not ingested anything yet, start with
[Ingest a folder of PDFs](pipeline.md).

## Read the paragraphs of one document

```bash
archon docs list
archon corpus-index dump-paragraphs --doc <id> > paragraphs.jsonl
```

The output is one JSON object per line. This is one paragraph of `sample-sigconf.pdf`, read with the default engine. We put
the fields in a better order and cut the long ids and hashes:

```json
{
  "para_id": "para-daf91a04a023d4ebb42121a3a4f64566",
  "document_id": "doc-d27e…",
  "page": 3,
  "ordinal": 17,
  "role": "body",
  "section_path": "10 TABLES",
  "bbox": "[63.76,646.27,214.39,654.65]",
  "text_head": "Table captions are placed above the table.",
  "word_count": 7,
  "chunk_id": "chunk-doc-d27e…-3",
  "block_idx": 5,
  "byte_start": 487,
  "byte_end": 529,
  "text_sha256": "0cce1157…",
  "slice_sha256": "0cce1157…",
  "page_printed": "",
  "derivation_version": "paragraphs-v3"
}
```

| Field | Meaning |
|---|---|
| `page` | The sheet of the PDF, counted from 1. It is not the printed page number. |
| `ordinal` | The place of the paragraph on its page, counted from 1, in reading order |
| `role` | What the text is; see the table below |
| `section_path` | The headings above the paragraph, outermost first, joined with ` > ` |
| `bbox` | The box `[x0, y0, x1, y1]` in PDF points (72 per inch), from the top left corner of the page as it is displayed. It is a string that holds a JSON list. |
| `text_head` | The start of the text, up to 80 characters |
| `chunk_id`, `byte_start`, `byte_end` | Where the full text is: these bytes (UTF-8) of this chunk |
| `text_sha256` | The hash of the full text, as stored when the row was built |
| `slice_sha256` | The same hash, computed again now. If the two differ, the row is out of date. |
| `page_printed` | Always empty in this version |

For the full text, read the blocks of the document. A paragraph and its block share `chunk_id` and
`block_idx`:

```bash
archon corpus-index dump-blocks --doc <id> > blocks.jsonl
jq -r 'select(.kind=="block" and .page==3 and .block_idx==5) | .slice' blocks.jsonl
```

```text
Table captions are placed above the table.
```

With `jq` you can also print the outline of a page:

```bash
jq -r 'select(.page==3 and .role=="heading") | .section_path' paragraphs.jsonl
```

```text
7 RIGHTS INFORMATION
8 CCS CONCEPTS AND USER-DEFINED KEYWORDS
9 SECTIONING COMMANDS
10 TABLES
11 MATH EQUATIONS
11 MATH EQUATIONS > 11.1 Inline (In-text) Equations
11 MATH EQUATIONS > 11.2 Display Equations
```

If your outline shows these titles without their numbers, the document was stored by an earlier version: run
`archon docs reprocess <id>`. With the default engine a title that begins with a small letter has no number here; the
[`hybrid` engine](engines.md) often keeps it.

## Roles

A row exists for every block of text with at least one letter or digit. Tables that were recognized are not
here; they are in the [element layer](elements.md). The default engine recognizes few. The cells of the others are
rows here, mostly `fragment` or `body`.

| Role | What it marks |
|---|---|
| `heading` | A section heading |
| `abstract` | The abstract |
| `body` | Running text |
| `list` | List items |
| `caption` | The caption of a figure or table |
| `table-note` | A note below a table |
| `footnote` | A footnote |
| `equation` | A displayed equation |
| `reference` | An entry of the reference list |
| `reference-label` | The number of an entry that stands alone |
| `reference-cont` | The rest of an entry after a column or page break |
| `front-matter` | Title, authors, addresses and publisher text, mostly before the first section |
| `folio` | A page number |
| `margin` | Text in the margin, or a very narrow block |
| `fragment` | Fewer than four words that fit no other role |
| `figure-text` | Text inside a figure |
| `table-text` | Text of a table that the layout model of `hybrid` or `pymupdf` saw but that gave no rows and columns |

To read only the prose of a paper, keep `abstract`, `body` and `list`.

Roles come from the position, size and form of the text. They are good guesses. Papers with many
formulas, with code in the text or with unusual layouts give more `fragment` rows and some wrong roles.

## How headings are found

If the PDF has an outline (bookmarks), numbered headings or a clear heading style, the native extractor
marks the headings, and only those count. Sections can then be nested up to six levels.

If the extractor marked a single heading, and by its style alone, that heading counts and archon looks for the
others in the text, as it does when the extractor marked none. It decides by the length of the line, its number, its
font size compared with the body text, and whether a paragraph follows. A title without a section number that repeats
on three or more pages is taken for a running head, not a heading; its row stays, with another role. The running
heads that the extractor itself recognizes have no row at all
([which text that is](native-extraction.md#running-heads-and-feet)). This way finds at most three levels. Above the
first numbered or named section, a line that is only a date opens no section, nor does the line of the authors between
the title and that date, when the title above them is a heading. A document with more dates among its candidates,
such as a list of changes, keeps them as headings.

A heading that stands at the start of a paragraph and not on its own line opens a section too. Its row keeps
the role of the paragraph.

## The id

`para_id` is made from the hash of the PDF file, the page, the ordinal and the hash of the text. The role and
the section are not part of it. So:

- The same PDF gives the same ids in every store, as long as the extraction gives the same text.
- If the text, its page or its place on the page changes, the id changes.
- If only the role or the section changes, the id stays.

You can compute it yourself: SHA-256 over the four values joined with the character U+001F, the first 32 hex
digits, with `para-` in front.

```python
import hashlib
material = "\x1f".join([pdf_sha256, str(page), str(ordinal), text_sha256])
para_id = "para-" + hashlib.sha256(material.encode()).hexdigest()[:32]
```

We ran this over all 229 rows of `sample-sigconf.pdf`; every id agreed.

## Build the rows again

The ingest builds the rows. You need these commands only after `--defer-index` or `--defer-layers`, or after
an update of archon:

```bash
archon corpus-index build-paragraphs --doc <id>
archon corpus-index build-paragraphs --all
```

```text
build-paragraphs: 3 document(s); blocks seen 876, skipped 7 (headers/tables/empty); rows written 869, rows replaced 869; id set changed for 0 document(s); total rows now 869
build-paragraphs: block font sizes: 0 block(s) sized, 876 without a size (read as body size by the heading rule); 3 document(s) with no size at all (the hybrid engine records sizes at ingest, the default engine, tsv, does not; …
```

Building twice gives the same rows. `id set changed` tells you whether any id is new or gone. Every block
is checked against its stored hash first, and a document with a block that does not agree is refused.

A document without boxes, such as a scan read without Marker, has no blocks. It gets no paragraph rows, and
`dump-paragraphs` stops with an error.

To remove the rows of one document, use `clear-layers`; see
[Run it again, redo, remove](pipeline.md#run-it-again-redo-remove).

## See also

- [Elements](elements.md): tables and figures, linked to their caption paragraphs
- [Anchoring](anchoring.md): find a quote back
- [What the native extractor stores](native-extraction.md): font sizes and figure positions
