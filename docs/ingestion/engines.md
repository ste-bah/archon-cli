# The PDF engines: what the default finds, and what `hybrid` adds

Archon reads a PDF that has real text with a small Python program, the native extractor. It has three
engines. Without any setting you get `tsv`, which needs poppler and Python 3 and no Python package. If you
work with tables or figures, turn on `hybrid`: it finds far more of them. It needs packages under the
AGPL-3.0, so you decide about it, and archon never installs them by itself.

| Engine | What it reads with | What it needs |
|---|---|---|
| `tsv` (default) | poppler | poppler, Python 3 |
| `hybrid` | the text with poppler; the tables, figures and font sizes with PyMuPDF and its layout model | poppler, Python 3.10 or newer, PyMuPDF, `pymupdf-layout`, `pymupdf4llm`, ONNX Runtime |
| `pymupdf` | everything with PyMuPDF and its layout model | the same as `hybrid` |

The words are the same good words with `tsv` and `hybrid`, because both take them from poppler. Every
paragraph has its page and its box with both. They differ in what they know about a page beyond its words.

## What you get with each

We ingested the same 28 PDFs, 546 pages, with both engines. They are papers and manuals that come with
TeX Live. Then we counted the rows in the store:

| | `tsv` | `hybrid` |
|---|---|---|
| Documents ingested | 28 of 28 | 28 of 28 |
| Paragraph rows | 12,772 | 10,933 |
| of these with a page and a box | all | all |
| Rows marked as a heading | 396 | 783 |
| Footnotes | 131 | 129 |
| Captions | 137 | 134 |
| Tables | 6 | 127 |
| of these with their caption | 0 | 69 |
| Notes linked to a table | 1 | 30 |
| Figures | 0 | 5 |
| Text blocks with a font size | 0 of 13,055 | 11,220 of 11,287 |
| Statistics | 0 | 0 |
| Quotes found word for word | 323 of 336 | 315 of 336 |
| of these with a tight box | 323 | 310 |

The quotes are up to twelve random sentences per PDF, taken from what `pdftotext` prints, so without archon.
Nearly all quotes that were not found word for word were found as a close match. No engine looks for statistics
in a PDF; rows of that kind come only from an import.

**What is missing without `hybrid`:**

- **Most tables have no row.** Their cells are stored as ordinary paragraphs, often one per column. That is why
  `tsv` has more paragraph rows. For Table 1 of `sample-sigconf.pdf` you get the paragraphs `Frequency`,
  `1 in 1,000 1 in 5 4 in 5` and so on, and you cannot tell which number belongs to which line.
- **Figures have no row.** Their captions are there, as paragraphs.
- **Fewer headings are recognized**, and a few lose their number, such as titles that begin with a small letter:
  `3.1 cookingsymbols.sty` becomes `cookingsymbols.sty`. The section of a paragraph can then be less exact.
- **Font sizes are not stored.**

Some PDFs, most of them with Arabic text, hold a character that PyMuPDF cannot hand to its layout model. `hybrid` then
reads the page with that character without the tables and figures of the model, and the run says so in a line that names
the page (for a PDF of one page, only the PDF):
`pdf-native warning: page 6 of <path>: read without layout tables, because PyMuPDF cannot encode a character there`.
The other pages keep theirs. The reading takes up to twice as long, because each page is then read by itself.

What does not change: the search, `archon docs verify-quote` with page and box, the paragraph ids of text that both
engines cut alike, and every command. The commands that show tables, figures or font sizes tell you when the
store has none for a document, and how to get them.

## Turn `hybrid` on

1. Install the packages. Run this once, with the path to your archon checkout:

   ```bash
   sudo <checkout>/scripts/install-system-deps.sh --with-pdf-native
   ```

   On Windows: `<checkout>\scripts\install-system-deps.ps1 -WithPdfNative`. It makes a Python environment in
   `.archon/venv-native` in your home folder, which archon finds by itself from every workspace, and downloads the
   packages into it. An environment in the `.archon` of a workspace folder is not used. PyMuPDF,
   `pymupdf-layout` and `pymupdf4llm` are under the AGPL-3.0, or a commercial license from their maker. They are not
   part of archon. If you pass them on or offer them as a service, read that license first.

2. Add the engine to `.archon/policy.toml` in the workspace folder:

   ```toml
   [policy.docs.pdf]
   pdf_native_engine = "hybrid"
   ```

   Write the name in small letters. Archon looks for this file in the folder you start it in and in your home
   folder, and nowhere else. If you start it in another folder, put the lines into the file in your home folder.
   When archon cannot read the file, an ingest or a reprocess stops and says so. It does not go on with `tsv`.

3. Check it: `archon docs doctor` now lists the four packages as `found`.

4. Read the PDFs again that you ingested before. New ones use the engine from now on.

   ```bash
   archon docs reprocess <id>
   ```

   A reprocess replaces the document's text, paragraphs, tables and figures. Nothing of the other engine stays
   behind. Quotes stay true, but chunk ids and byte positions can change; see
   [Run it again, redo, remove](pipeline.md#run-it-again-redo-remove).

To go back, remove the line from the policy and reprocess.

## Which engine read a document

`archon docs show <id>` names it in the line `PDF Engine`. `archon docs status` counts the PDFs of each engine, and
says so when the store holds documents of more than one:

```text
PDF engines:     3 hybrid, 12 tsv
  More than one engine read the PDFs of this store. `archon docs show <id>` names the engine of a document; …
```

Instead of an engine you can see:

| What it says | What it means |
|---|---|
| `Marker` | Marker read the PDF |
| `none (plain text of pdftotext, without boxes)` | No engine read it: the native extractor was off or failed, or the version of archon did not have it yet |
| `none (text recognized in the page images)` | The PDF has no text of its own, only images |
| `unknown (stored by another version of archon)` | An engine read it, but that version did not store which one. Read the PDF again if you need to know. |

Before an ingest reads its first PDF, it prints the engine and who chose it; see
[Ingest a folder of PDFs](pipeline.md#ingest).

If you already have the packages in another Python environment, skip step 1 and name its interpreter with
`pdf_native_python` under `[policy.docs.pdf]` in the `.archon/policy.toml` of your home folder, or with the variable
`ARCHON_PDF_NATIVE_PYTHON`. Write the full path. In the policy of a workspace folder this setting stops the ingest, because
[a project folder does not choose which programs run](../policy.md#settings-that-name-a-program).

## What `docs doctor` says

With the default engine, the packages are not required. One line tells you about the other engine:

```text
  n/a      hybrid route unavailable     optional, for more tables, figures and font sizes: python3 is without pymupdf, pymupdf-layout, pymupdf4llm, onnxruntime. Install step: …
archon docs doctor: every required dependency is found
```

When the packages are there but the engine is not turned on, the line is `hybrid route available`.

When the policy asks for `hybrid` and a package is missing, that is an error, and the command exits with one:

```text
  missing  package pymupdf              module pymupdf not importable by python3
  ...
Error: archon docs doctor: 4 required dependencies are missing: pymupdf, pymupdf-layout, pymupdf4llm, onnxruntime. Install step: …
```

An ingest then stops at the first PDF with the same install step. It does not go on with `tsv`, because you
would get a poorer result than you asked for. A reprocess stops before it changes the document.

## See also

- [Ingest a folder of PDFs](pipeline.md)
- [Elements](elements.md): the table and figure rows
- [What the native extractor stores](native-extraction.md): font sizes and figure positions
- [Policy](../policy.md)
