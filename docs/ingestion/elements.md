# The element layer

You can list every table and figure of an ingested PDF with its page, its box and its caption. You can
then cut the figure out of the page, or read a table together with its notes.

The rows are built during the ingest, after the [paragraphs](paragraphs.md), because captions and notes
are paragraphs. If you have not ingested anything yet, start with [Ingest a folder of PDFs](pipeline.md).

> **You need the `hybrid` engine for this page.** The default engine, `tsv`, finds few tables and no figures:
> for the three PDFs used here it finds none at all. [The PDF engines](engines.md#turn-hybrid-on) shows how to turn
> `hybrid` on and read your PDFs again. All output on this page was made with it.

## Read the elements of one document

```bash
archon corpus-index dump-elements --doc <id> > elements.jsonl
jq -r '[.kind, .page, .bbox, .caption_text] | @tsv' elements.jsonl
```

For `sample-sigconf.pdf`, read with `hybrid`, this prints:

```text
figure	1	[53.80,314.59,558.20,440.20]	Figure 1: Seattle Mariners at Spring Training, 2010.
table	3	[334.58,111.26,541.58,169.19]	Table 1: Frequency of Special Characters
figure	4	[53.80,366.37,294.05,555.05]	Figure 2: 1907 Franklin Model D roadster. Photograph by Harris & Ewing, Inc. [Public domain], via Wikimedia Commons. (https://goo.gl/VLCRBB).
table	4	[228.37,111.26,383.63,155.29]	Table 2: Some Typical Commands
```

If the document was read with `tsv`, `elements.jsonl` is empty, and `dump-elements` tells you why:

```text
dump-elements: 0 rows for doc-d27e…
dump-elements: no figure is listed, and a table may be missing: the ingest of this PDF recorded no figure placements. For a PDF with real text the hybrid engine records them, …
```

Each row has these fields:

| Field | Meaning |
|---|---|
| `element_id` | The id of the element; see below |
| `kind` | `table` or `figure` |
| `page` | The sheet of the PDF, counted from 1 |
| `bbox` | The box `[x0, y0, x1, y1]` in PDF points (72 per inch), from the top left corner of the page as it is displayed |
| `caption_text` | The whole caption, or empty if none was found |
| `caption_para_id` | The paragraph row of the caption, or empty |
| `owner_para_id` | The paragraph the element belongs to: the caption if there is one, else the nearest body paragraph on the page, else empty |
| `parts` | The paragraphs that belong to the element: `caption` pieces and `note` pieces, each numbered from 0 |
| `source` | `block` for a table (found in the text), `pymupdf` for a figure (found as an image) |
| `chunk_id`, `block_idx` | For a table, the block that holds its text. For a figure, empty and `-1`. |
| `text_sha256` | For a table, the hash of its text. For a figure, the number of the image object in the PDF, as `xref:146`. |

This is the part list of a table with a caption and three notes, from `apssamp.pdf`:

```json
"parts": [
  {"part": "caption", "ord": 0, "para_id": "para-c349af190fbd3fb1da63fc1112b51798"},
  {"part": "note", "ord": 0, "para_id": "para-8955c69334bddbeb86b13d6435222028"},
  {"part": "note", "ord": 1, "para_id": "para-819425c0d368872b96e1bd15d6edd167"},
  {"part": "note", "ord": 2, "para_id": "para-aec1661fbbb66441b98b37150e0be6a5"}
]
```

## Look at an element on the page

The box works with any tool that counts from the top left corner. To cut out the figure on page 4, give
poppler the left edge, the top edge, the width and the height, at 72 dots per inch:

```bash
pdftoppm -f 4 -l 4 -r 72 -x 53 -y 366 -W 242 -H 189 -png sample-sigconf.pdf figure
```

This writes `figure-4.png`, the photograph of the car. For a sharper picture, multiply `-r` and the four
numbers by the same factor.

To check a table against the PDF, print the text inside its box:

```bash
pdftotext -f 3 -l 3 -x 334 -y 111 -W 208 -H 59 -layout sample-sigconf.pdf -
```

```text
Non-English or Math   Frequency     Comments
        Ø             1 in 1,000    For Swedish names
        𝜋                1 in 5     Common in math
         $               4 in 5     Used in business
        Ψ12           1 in 40,000   Unexplained usage
```

The table as archon stored it, with its rows and columns, is the block of the same `chunk_id` and
`block_idx`:

```bash
archon corpus-index dump-blocks --doc <id> > blocks.jsonl
jq -r 'select(.kind=="block" and .page==3 and .block_idx==8) | .slice' blocks.jsonl
```

```text
[TABLE] Page 3, 5 rows × 3 columns
| Non-English or Math | Frequency | Comments |
| --- | --- | --- |
| Ø | 1 in 1,000 | For Swedish names |
| 𝜋 | 1 in 5 | Common in math |
| $ | 4 in 5 | Used in business |
| Ψ 1 2 | 1 in 40,000 | Unexplained usage |
```

## What counts as a table or a figure

**Tables** come from the native extractor, which finds the grid of rows and columns. `hybrid` and `pymupdf` find it
with a layout model. `tsv` has only a simple rule, which misses most tables. A table needs at
least two rows. One that has fewer is left out and counted as skipped.

**Figures** are images placed in the PDF that cover at least 2% of the page. Smaller images, such as logos
and icons, are left out. A drawing made of lines and text, as many plotting programs produce, is not an image.
It gets no figure row. In `apssamp.pdf` both figures are drawings, so the document has four tables and no
figure, although the captions `FIG. 1.` and `FIG. 2.` are there as [paragraphs](paragraphs.md).

Only the `hybrid` and `pymupdf` engines record where the images are. A document read with the default engine,
`tsv`, has no figure rows, unless you supply the positions with `--figures` (below).

**Captions.** Archon looks for a caption paragraph on the same page that overlaps the element from left to
right and is at most 150 points away. For a figure it prefers a caption below, for a table one above. A
caption on another page is not found.

**Notes** are the paragraphs with the role `table-note`, just below a table.

An element without a caption is kept. `booktabs.pdf` shows small example tables without captions: the build
reports `4 table(s) (0 skipped, 4 without caption)`.

## The id

`element_id` is made from the hash of the PDF file, the kind, the page, the box (two decimals) and
`text_sha256`. The caption is not part of it. The same PDF gives the same ids in every store, as long as the
extraction gives the same box and text.

## Build the rows again

You need these commands only after `--defer-index` or `--defer-layers`, or after an update of archon. Build
the paragraphs first:

```bash
archon corpus-index build-paragraphs --all
archon corpus-index build-elements --all
```

```text
build-elements: 3 document(s); tables 10 (skipped 0, 4 without caption); figures 2 (0 without caption); table notes 9; parts 17; figures from the ingest's placements for 3 document(s), from .archon/figures for 0, none for 0; id set changed for 0 document(s); total rows now 12
```

Use `--doc <id>` for one document. The option `--figures <folder>` names a folder with figure positions from
another program. It is read only for a document whose ingest recorded none. The format of these files is in
[Import formats](../corpus-index-import-formats.md).

To remove the rows of one document, use `clear-layers`; see
[Run it again, redo, remove](pipeline.md#run-it-again-redo-remove).

## See also

- [What the native extractor stores](native-extraction.md): every image position, also the ones that were
  left out, with the reason
- [Anchoring](anchoring.md): find a quote back with its page and box
