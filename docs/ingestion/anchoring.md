# Find a quote back: page, box and text

You have a sentence from a paper, perhaps in your notes or in a text a model wrote. With one command you
can check that the sentence really stands in your PDFs, and get the document, the page and the box around it.
We call that an anchor. At the end of this page you can read how to keep quotes with their anchors, so
that only checked quotes get in.

The PDFs must be ingested first; see [Ingest a folder of PDFs](pipeline.md). Checking a quote works alike with every
[PDF engine](engines.md); the examples were made with the default one. With another, the byte positions differ.

## Check a quote

```bash
archon docs verify-quote "Table captions are placed above the table."
```

```text
QUOTE VERIFICATION — "Table captions are placed above the table."

  [1] ✓ EXACT MATCH
      source: sample-sigconf.pdf
      p.3   bbox: p3 [53,85,560,710] tight [64,646,214,655] bytes 482..524
      source text: "Table captions are placed above the table."
```

- `p.3` is the third sheet of the PDF.
- `tight` is the box around the sentences that hold the quote. Use this one to highlight or cut out.
- `bbox` is the box of the whole chunk on that page, a much larger stretch of text.
- `bytes` is the place of the quote in the text of the chunk.

Upper and lower case, line breaks, curly or straight quotation marks and the kind of dash do not matter.
Everything else does.

| Option | Use |
|---|---|
| `--doc <id>` | Look in one document only. An id that is not in the store is an error. Without `--doc`, archon compares the quote with at most eight documents, those whose words fit best. If you know the document, name it. |
| `--limit <n>` | How many places to report, at most one per document (3 if not given) |
| `--json` | Output for a program |

## What the answer means

| Answer | Meaning |
|---|---|
| `✓ EXACT MATCH` | The words stand in the PDF as you gave them. |
| `✓ EXACT, STEPPING OVER …` | The words stand there, with a displayed equation between them that your quote leaves out. The equation is named with its box and page. |
| `~ FUZZY 91% — near-verbatim; minor differences` | Very close (90% or more), but not the same. Compare it with the PDF. |
| `~ FUZZY 79% — REVIEW: source differs from the quote` | Something like it stands there (60% to 89%). Do not cite it as a quote. |
| `✗ NOT FOUND` | Nothing in your PDFs comes near it. |

A changed quote is easy to see. The paper does not say "always":

```bash
archon docs verify-quote "Table captions are always placed above a table."
```

```text
  [1] ~ FUZZY 79% — REVIEW: source differs from the quote
      source: sample-sigconf.pdf
      p.3   bbox: p3 [53,85,560,710] (no offsets: fuzzy)
      source text: "SECTIONING COMMANDS …
```

A fuzzy answer gives the page and the chunk, but no tight box and no byte positions, because there is no
exact place to point at. Its `source text` is the start of the chunk, not the matching sentence.

**In a script, read the JSON and not the exit status.** A quote that is not found is an answer, not an error,
and the command exits with 0:

```bash
archon docs verify-quote --json "Table captions are placed above the table." | jq -e .found
```

`jq -e` prints `true` and exits with 0, or prints `false` and exits with 1.

## The JSON

```json
{
  "quote": "Table captions are placed above the table.",
  "found": true,
  "locations": [
    {
      "document_id": "doc-d27e…",
      "source_path": "…/papers/sample-sigconf.pdf",
      "page_start": 3,
      "page_end": 3,
      "match_kind": "exact",
      "verdict": "exact",
      "similarity": 1.0,
      "source_span": "Table captions are placed above the table.",
      "source_span_sha256": "0cce1157…",
      "steps_over": [],
      "fragments": [
        {
          "chunk_id": "chunk-doc-d27e…-3",
          "page": 3,
          "page_basis": "offsets",
          "page_printed": null,
          "bbox": [53.47, 84.95, 559.71, 710.47],
          "tight_bbox": [63.76, 646.27, 214.39, 654.65],
          "coord_space": "pdf-native",
          "byte_start": 482,
          "byte_end": 524,
          "offset_semantics": "utf8-byte",
          "offset_scope": "chunk"
        }
      ]
    }
  ]
}
```

(Ids are cut, and the box numbers are rounded here.)

| Field | Meaning |
|---|---|
| `verdict` | `exact`, `stepped` (over an equation) or `fuzzy` |
| `source_span` | The text as it stands in the document. For a fuzzy match, the whole chunk. |
| `fragments` | The pieces of the match. A quote that runs from one chunk into the next has one piece per chunk, and inside a chunk one piece per page. A quote that steps over an equation has one piece before and one after it. |
| `page` | The sheet of the PDF, counted from 1, on which the piece stands |
| `page_start`, `page_end` | The first and the last page of the whole quote |
| `page_basis` | How the page was found: `offsets` (from the exact place), `alignment` (from the best fuzzy place), or `chunk` (not found: `page` is the first page of the chunk, and `page_start` to `page_end` are all its pages). PDFs that an older archon ingested give `chunk`. |
| `page_printed` | The page number printed on that page, such as `"12"` or `"iv"`, or `null`. See [The printed page number](#the-printed-page-number). |
| `bbox`, `tight_bbox` | `[x0, y0, x1, y1]` in PDF points (72 per inch), from the top left corner of the page as it is displayed. `null` if the document was read without boxes. |
| `byte_start`, `byte_end` | The bytes (UTF-8) of the piece in its chunk; `null` for a fuzzy match |
| `steps_over` | The equations that were stepped over, each with page, box and text |

### A quote that runs over a page

You get one piece per page, each with its own box and bytes:

```bash
archon docs verify-quote --doc <id> "this document is a valuable guide to the process of preparing your work for publication. If you have published with ACM before, this document provides insight"
```

```text
  [1] ✓ EXACT MATCH
      source: sample-sigconf.pdf
      pp.1–2   bbox: p1 [53,109,560,709] tight [318,690,560,709] bytes 3089..3177 · p2 [54,87,294,162] tight [54,87,294,118] bytes 3179..3248
      source text: "this document is a valuable guide to the process of preparing your work for publication.

If you have published with ACM before, this document provides insight"
```

`page_start` is 1 and `page_end` is 2. Highlight every piece on its own page. The end of one piece and the start
of the next are a few bytes apart: between them is only the blank line at the page break.

A fuzzy match is not divided. It has one piece, on the page where the best match begins.

### The printed page number

A paper in a journal may begin on page 1427, and a book may count its first pages `i`, `ii`, `iii`. `page` counts
the sheets of the PDF; `page_printed` is the number you read on the page.

Many pages hold other numbers that stand alone: the number of a heading, a piece of an equation, a line number.
So archon takes a number only if the rest of the document confirms it. It must stand at the head or foot of the
page, and the pages around it must go on counting. If that is not so, `page_printed` is `null`.

`null` does not mean that the page has no number. Archon does not read:

- a number in a line with other text, such as `111:2` or `Page 3 of 9`
- a number that too few other pages fit, for example in a PDF of one page
- most numbers of a PDF that was read as plain text, without boxes

### A quote with an equation in it

```bash
archon docs verify-quote "and follow it with another numbered equation: just to demonstrate LATEX’s able handling of numbering."
```

```text
  [1] ✓ EXACT, STEPPING OVER unnumbered equation [143,247,203,265], unnumbered equation [285,257,295,265], unnumbered equation [144,270,154,274] on p4
      source: sample-sigconf.pdf
      p.4   bbox: p4 [54,85,374,290] tight [54,235,226,243] bytes 3681..3726 · p4 [54,85,374,290] tight [54,279,258,290] bytes 3781..3838
```

This is one equation in the PDF. The extractor stored it as three pieces, and all three are named.
"Unnumbered" means that archon has no number for the piece. The equation itself is printed as (2).

## Check a box yourself

You can confirm an anchor without archon. Give poppler the page and the tight box as left edge, top edge,
width and height:

```bash
pdftotext -f 3 -l 3 -x 63 -y 646 -W 152 -H 9 sample-sigconf.pdf -
```

```text
Table captions are placed above the table.
```

## Keep quotes with their anchors

The **corpus index** is a small set of tables in the same store for your own notes on the PDFs: sources,
quotes (called *clauses*), claims and the links between them. You write the records as JSON, one per line,
and import them. At the import, archon checks every quote against its document. A quote that is not there does
not get in.

First register the PDF as a source, in `sources.jsonl`:

```json
{"source_id": "src-hope", "doc_id": "trovato-2018", "archon_document_id": "<id>", "sha256": "<sha256 of the PDF>", "bibliography_json": {"title": "The Name of the Title Is Hope", "year": 2018}, "rights_tier": "public"}
```

Then the quotes, in `clauses.jsonl`. The values come from `verify-quote --json`. The second quote is wrong on
purpose:

```json
{"clause_id": "cl-caption-above", "source_id": "src-hope", "text_layer_id": "archon:<id>", "chunk_id": "chunk-<id>-3", "page_pdf": 3, "span_start": 482, "span_end": 524, "offset_semantics": "utf8-byte", "quote": "Table captions are placed above the table.", "normalized_quote": "Table captions are placed above the table.", "rights_tier": "public"}
{"clause_id": "cl-caption-below", "source_id": "src-hope", "text_layer_id": "archon:<id>", "offset_semantics": "utf8-byte", "quote": "Table captions are placed below the table on every page.", "rights_tier": "public"}
```

A clause needs `clause_id`, `source_id`, `offset_semantics` and `rights_tier`. `text_layer_id` ties it to the
document. `normalized_quote` is the text that `corpus-index search` looks in. A field with an unknown name makes
the record invalid. All fields are listed in `crates/archon-knowledge/src/corpus/spec.rs`.

`validate` checks the fields only. After a clean run it says what it checked. For clauses, whose quotes it does not
check, and for sources, which it does not compare with those in the store, it names the `--dry-run` command that does.
`--dry-run` makes these checks, but imports nothing, and its error names the first record that would be rejected.
Then import:

```bash
archon corpus-index validate clauses clauses.jsonl
archon corpus-index import sources sources.jsonl
archon corpus-index import clauses clauses.jsonl --dry-run
archon corpus-index import clauses clauses.jsonl
```

```text
quote gate: 1 exact, 0 exact stepping over display equations, 0 fuzzy>=0.9, 0 unanchored (skipped), 1 rejected
import clauses: 1 written, 1 quarantined (of 2) [imp-clauses-864237ce8e43]
  quarantine: clauses.quarantine.jsonl (first error: "quote-gate: quote verifies below threshold in doc-d27e… (similarity 0.71 < 0.9)")
Error: import clauses: 1 of 2 record(s) rejected, each with its reason in clauses.quarantine.jsonl
```

Rejected records are not lost. They are in `clauses.quarantine.jsonl`, each with its reason. Correct them and
import again; a record with the same id is replaced. **An import that rejected a record exits with an error**,
after the valid records of the file are written. With `--dry-run` nothing is written, and the exit status is the
same.

What the check does and does not cover:

- It accepts an exact quote and a fuzzy match of 90% or more.
- It rejects a quote of fewer than four words, and a quote with `…` or `...` that is only a fuzzy match.
- It rejects a clause without `text_layer_id` if its source is one of your ingested documents. For a source you
  only cite and have not ingested, such a clause is accepted unchecked and counted as `unanchored`.
- It checks the words only. It does not compare the page, the chunk or the byte positions you wrote.
- `--no-verify-quotes` switches it off.

To read the records back:

| Command | What it shows |
|---|---|
| `archon corpus-index search "captions above"` | Clauses and claims that contain the words |
| `archon corpus-index clauses-for-chunk <chunk-id>` | The clauses that point to a chunk, for example one from `docs search` |
| `archon corpus-index show clauses <clause-id>` | One record |
| `archon corpus-index dump clauses --source <source-id>` | All clauses of one source |
| `archon corpus-index status` | The number of records of each kind |
| `archon corpus-index remove clauses <clause-id> -y` | Deletes one record; without `-y` it only tells you what it would delete |

Reprocessing a document can change its chunks. The quotes stay true, but `chunk_id`, `span_start` and `span_end`
may then point to the wrong place. Run `verify-quote --json` on the quotes again and import the new values.

## See also

- [Paragraphs](paragraphs.md): the paragraph around a quote, with its section
- [Elements](elements.md): the same kind of box for tables and figures
- [Import formats](../corpus-index-import-formats.md): files for the other `corpus-index` import commands
