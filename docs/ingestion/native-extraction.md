# Native extraction: block font sizes and figure placements

The native sidecar (`scripts/archon_pdf_native_sidecar.py`) prints one Marker-shaped block tree per PDF
(`Document` → `Page` → leaf blocks). With the `hybrid` engine and the `pymupdf` engine, which a policy turns
on ([the engines](engines.md)), the
same JSON also carries each leaf block's font size and every image placement of the PDF. The ingest writes
both in the run that writes the chunks, before the document is admitted, so the paragraph and element
layers need no second PyMuPDF pass and no cache folder:

- `doc_chunk_block_sizes`: one row per stored block, read by `corpus-index build-paragraphs` (the
  heading rule's size test).
- `doc_figure_placements`: one row per document, read by `corpus-index build-elements`.

The default engine, `tsv`, opens no PyMuPDF and writes neither. For a `tsv` ingest, a flat-text ingest (no sidecar)
and a store made before this change, `corpus-index import-block-sizes <dir>` still loads sizes from a
folder (format: [`docs/corpus-index-import-formats.md`](../corpus-index-import-formats.md) §4), and
`build-elements --figures <dir>` still reads a placement folder for a document whose ingest recorded none.

Source: `scripts/archon_pdf_native/native_extras.py` (`attach_native_extras`, `size_lines`, `block_font_size`,
`figure_placements`; the package the entry `scripts/archon_pdf_native_sidecar.py` runs), `crates/archon-docs/src/pdf_native_parse.rs` (parse and write),
`crates/archon-docs/src/ingest_pdf.rs` (the call after the chunks are written). Tests:
`scripts/tests/test_pdf_native_sizes_figures.py`, `crates/archon-docs/src/pdf_native_parse_tests.rs`,
`crates/archon-knowledge/src/elements.rs` (`native_extras_tests`).

## 1. The JSON

### Leaf blocks

Every leaf block that has a `bbox` carries two more keys:

| Key | JSON type | Meaning |
|---|---|---|
| `font_size` | number or `null` | The character-weighted median size, in points, of MuPDF's text lines whose centre lies in the block's box grown by 2 pt. `null` when no such line has a readable size (none there, or a font that reports size 0). Never a guess. |
| `size_lines` | non-negative integer | How many lines with a readable size were weighed (0 with a `null` size). |

A line's own size is the character-weighted mean of its spans that have a readable size (a positive,
finite number). Lines are read with `page.get_text("dict")` on every page, a rotated one too, and moved to
the displayed frame (the page rotation applied), the frame every block box is in.

```json
{"block_type": "SectionHeader", "id": "/page/0/SectionHeader/0", "html": "<h2>Introduction</h2>",
 "bbox": [72.0, 76.5, 300.25, 95.0], "children": [], "font_size": 18.0, "size_lines": 1}
```

### The root: `native_extras`

| Key | JSON type | Meaning |
|---|---|---|
| `version` | integer | `1`. A binary refuses a tree whose version it does not read (the document fails, named), as it refuses a block kind it does not know. |
| `sizes` | string | How the sizes were measured: `"pymupdf-dict"`. |
| `figure_min_share` | number | The page share under which a placement is skipped (0.02). |
| `figures` | array | Every image placement, in page order (below). |

Each placement:

| Key | JSON type | Meaning |
|---|---|---|
| `page` | integer | 1-indexed page. |
| `xref` | integer | The image's PDF object number. An image placed twice on a page gives two rows. |
| `bbox` | `[x0, y0, x1, y1]` | Points, top-left origin, displayed frame (the page rotation applied). |
| `area_share` | number | The box's area over the displayed page's area. |
| `rotation` | integer | The page's `/Rotate`. |
| `skip` | string or `null` | `null`: a figure. Otherwise why the element layer leaves it out: `"degenerate rect"` (a side of 1 pt or less) or `"area 0.19% of page < 2%"` (logos, rules, icons). Nothing is dropped silently: a skipped placement keeps its row. |

A PDF without images gives `"figures": []`: no figures, not "not measured".

The `tsv` engine writes no `native_extras` and no `font_size` keys. A tree with `native_extras` whose leaf
lacks `font_size` or `size_lines` is refused (the sidecar and the binary are from different commits).

### Characters the fonts do not give

A font can draw a glyph without saying which character it is. The `pymupdf` engine writes no character in
its place that the page does not have, and prints a count on stderr:

- **A glyph without a character mapping** goes to the glyph repair of the `hybrid` engine, which reads the
  glyph's own name in the font (`summationdisplay` is `∑`). A glyph the repair does not know is U+FFFD, so
  that it can be counted: `glyphs without a character mapping: 146, 1 left as U+FFFD`. The engine clears
  MuPDF's `TEXT_CID_FOR_UNKNOWN_UNICODE`, which returns the glyph's number as if it were a character.
- **A control code or a noncharacter.** For a Type 3 font without a map MuPDF returns the glyph's code as its
  character, and some maps name U+FFFE or U+FFFF for a glyph they do not know. Neither is a character a page
  shows. Both are read as glyphs without a mapping: the repair looks the glyph up by its name (`angbracketleft`
  is `⟨`), and one it does not know is U+FFFD: `control codes and noncharacters read as unmapped glyphs: 664`.
- **A mathematical letter cut to 16 bits.** In a simple font without a map MuPDF reads the character from the
  glyph's name and keeps its low 16 bits, so `u1D718` (`𝜘`) arrives as the Hangul syllable U+D718. The letter is
  restored when the names in the font say so; a syllable the names call Hangul stays, and so does one in a font
  whose names say neither, unless the font's own name marks it as a math font. The count line ends with the
  syllables that stayed: `Hangul left: 1181`.
- **Half of a surrogate pair** (a font's map can hold a lone U+D800): two halves that follow each other are
  the one character they encode; a half alone is dropped: `lone surrogates dropped: 3`.

A U+FFFD or a private-use character that the font's map gives stays as it is. Limits of the `pymupdf` engine:

- The code of a Type 3 glyph that is a printable character is kept, because nothing in the PDF says whether it
  is right. A bitmap font that puts a symbol at the code of `A` gives `A`. Codes 9, 10 and 13 are white space.
- The repair finds a glyph by the middle of its box. A font with unusual heights, or two fonts of one name on a
  page, can leave a glyph as U+FFFD that its name would have given.
- Only letters that arrive as Hangul are restored. Another character above U+FFFF that is cut in the same way
  is not noticed.

The `hybrid` and `tsv` engines store what `pdftotext` prints: U+FFFD for half a pair, and for an unmapped
glyph nothing, its code as a control character (the glyph repair of `hybrid` reads those), or, when a CID font
has no character map at all, the character whose number the glyph has. No engine writes a surrogate: the
tree's markup is checked once more as it is built. Tests: `scripts/tests/test_pdf_native_characters.py`.

A lone section number (`8`, `3.2`, `A.1`, `IV`) that stands on the line of a heading, right before it and set as a
heading too, is part of the heading's text with every engine; any other lone number stays a block of its own, and
one of up to three digits is kept as a printed page number. A document stored before this rule has such headings without
their number until you run `docs reprocess` on it. With `tsv`, a title that does not begin with a capital letter still
loses its number. Code: `scripts/archon_pdf_native/heading_numbers.py`; tests:
`scripts/tests/test_pdf_native_heading_numbers.py`.

### Running heads and feet

With every engine the text that a document prints again and again around its pages is left out; everything else
on the page is kept. A text is looked at when, each number read as "any number", it stands in the top 6 % or the
bottom 8 % of three pages or more, or, with three words or more, on at least half of the document's pages (three or
more) wherever it stands. What is left out of those texts:

- **in the top 6 % and the bottom 8 %** of the page: a block that has such a text of the band, when on three pages it
  stands at the same height (2 pt, from the top or the foot of the page) or has the same words and numbers (or numbers
  that go up with the page). A line of the body that only reaches into the band stays;
- **elsewhere**: only a block that keeps its place. The same words must stand at the same height (2 pt) on half of the
  document's pages, or in the band on three; its numbers must be equal from page to page or go up with the page. A
  block on the line of such a head goes with it, and so does a head of the band that is set turned in the side margin;
- **at the edge of the page's text**: a line of two words or more at the same height on several pages, its page number
  set aside.

So a section number `3.2`, a value in a table, the number of an equation or a title page's line stays in the text when
the head of the page has the same words or the same form. A bare page number is kept too, as the page's locator.

Two cases are read wrongly. A text of three words or more that is printed word for word at one height on half of the
pages is left out even if it belongs to the body: a label that each slide of a step-by-step drawing repeats, for
example. A running head whose height differs on one page stays in the text of that page.

A document stored before this rule lacks the text that the old rule took until you run `docs reprocess` on it.
Code: `strip_running_heads` in `scripts/archon_pdf_native/postprocess.py`; tests:
`scripts/tests/test_pdf_native_running_heads.py`.

## 2. The store

### `doc_chunk_block_sizes`

Schema in `crates/archon-docs/src/schema.rs`: `{chunk_id, block_idx => font_size, lines, source}`.
The ingest writes, for every `doc_chunk_blocks` row of the document, the size of the leaf with the same
page and box (the chunker keeps each block's box as the sidecar wrote it):

- a measured size: `font_size` = the size, `lines` = `size_lines`, `source = "sidecar"`;
- a `null` size: `font_size = 0`, `lines = 0`, `source = "sidecar"`. A row with `lines = 0` is an unknown
  size: the heading rule never demotes such a block (it is read as body size), and `build-paragraphs`
  counts it ("N without a size");
- a stored block with no leaf of the same page and box (should not happen): no row, and a warning on the
  document ("N block(s) without a sidecar size").

Before writing, the document's earlier rows (`chunk_id` starting with `chunk-<document_id>-`, whatever
their source) are removed in the same Cozo script, so a second ingest or a reprocess of the same PDF leaves
the same rows and none of an earlier chunking.

### `doc_figure_placements`

`{document_id => placements, kept, skipped, source}`, created on first use. `placements` is the JSON array
above; `kept` and `skipped` count it; `source` is `"sidecar"`. One row per document, replaced by each
ingest. A missing row means "not recorded" (a `tsv` or flat-text ingest, a store made before this change);
`build-elements` then reads `<--figures dir>/<document_id>.jsonl` if it exists and otherwise builds tables
only, with a warning. The report says how many documents took their figures from the store, from the
folder, and from neither.

`corpus-index clear-layers --doc <id>` and `docs delete` each remove the document's row and its
`doc_chunk_block_sizes` rows; a document without them is not an error (`crates/archon-knowledge/src/layers.rs`,
`crates/archon-docs/src/reprocess.rs`). `docs reprocess` removes both before it extracts again, so a run that
records neither (the `tsv` engine, the flat-text fallback) leaves none of the earlier run's.

## 3. Checking a document

```sh
archon corpus-index dump-blocks --doc <document_id>      # page, box, block type, font_size, size_lines, size_source per block
archon corpus-index build-paragraphs --doc <document_id> # reports sized / without a size
```

`dump-blocks` reads each block's `doc_chunk_block_sizes` row: `font_size`, `size_lines` and `size_source`
are all `null` when the block has no row, and `font_size` is `null` when the row measured no line
(`size_lines` 0), never 0.

Compare a block's size with the PDF on the same page, independently of the sidecar:

```sh
pdffonts -f <page> -l <page> <file.pdf>
python3 -c 'import sys, pymupdf; p = pymupdf.open(sys.argv[1])[int(sys.argv[2]) - 1]
for b in p.get_text("dict")["blocks"]:
    for l in b.get("lines", []):
        print([round(s["size"], 1) for s in l["spans"]], [round(v, 1) for v in l["bbox"]])' <file.pdf> <page>
```
