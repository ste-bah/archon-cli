# Ingest a folder of PDFs

With one command you can turn a folder of PDFs into a searchable library in which every piece of
text keeps its page and its box on that page. This page shows how to prepare a workspace, ingest the
folder, check that everything arrived, and fix what did not.

The pages that follow build on it:

- [Paragraphs](paragraphs.md): one row per paragraph, with its role, its section and its box.
- [Elements](elements.md): one row per table and figure, with its caption.
- [Anchoring](anchoring.md): find a quote back, with its document, page and box.
- [The PDF engines](engines.md): what the default engine finds, and how to get more tables, and figures.

The examples use three PDFs that come with TeX Live: `sample-sigconf.pdf` (from `acmart`),
`apssamp.pdf` (from `revtex`) and `booktabs.pdf`. The output is real. Long document ids are cut with
`…`, and folders above `papers/` are left out.

## Before the first run

**Choose a workspace folder and stay in it.** Archon keeps its document store in `.archon/` below the
folder you start it from. The same command started from another folder opens another, empty store.

**Install the PDF tools.** Run this once, with the path to your archon checkout:

```bash
sudo <checkout>/scripts/install-system-deps.sh
```

On Windows the script is `<checkout>\scripts\install-system-deps.ps1`. It installs poppler and Python 3, which
the PDF extractor needs, and also the other system packages of archon: build tools, tesseract, ffmpeg, yt-dlp, and Rust if you
have no `cargo`. `--dry-run` (`-DryRun`) shows what it would do. If you only want to read PDFs, installing
poppler and Python 3 with your package manager is enough, for example `sudo apt install poppler-utils python3`.

**Do you need tables and figures?** The default engine finds few tables and no figures. The engine `hybrid` finds
them, and needs Python packages under the AGPL-3.0. [The PDF engines](engines.md) compares the two and shows how to
turn it on. You can also do that later and read your PDFs again.

**Check the result.**

```bash
archon docs doctor
```

```text
archon docs doctor: native PDF route (use_pdf_native_extractor = true, pdf_native_engine = tsv)
  found    poppler pdftotext            /usr/bin/pdftotext
  ...
  found    python                       python3 (from the platform default on the PATH), Python 3.12.3
  n/a      package pymupdf              not required (pdf_native_engine = tsv)
  ...
  n/a      hybrid route unavailable     optional, for more tables, figures and font sizes: …
  ...
archon docs doctor: every required dependency is found
```

`n/a` is not a fault. The command exits with an error when something required is missing, and the last line says
how to get it.

**The embedding model.** Search by meaning needs an embedding model. With the default local model, the
first run downloads it without showing progress; see
[First run](../getting-started/first-run.md#the-embedding-model-downloads-on-first-use).
`archon docs model-status` shows which model is in use and whether it works.

## Ingest

```bash
archon docs ingest -y ~/papers
```

You can name one file or a folder. A folder is read with its subfolders. Hidden files and subfolders and
file types archon does not read are passed over. `REPORT.PDF` is read like `report.pdf`. When you name one
PDF, archon first asks whether to go on; `-y` skips that question.

Before the first PDF, one line says which [engine](engines.md) reads the PDFs, and who chose it: `the default`, or the
policy file that names it. `archon kb ingest` and the reprocess commands print the same line:

```text
Native extractor: engine tsv (the default) via python3 (the platform default on the PATH); 8 sidecar(s) at once
```

The run ends like this:

```text
Ingested: 3 sources
...
Pipeline audit [run]: done: corpus: all Ingested-document chunks indexed
Pipeline vector-compact [run]: done: snapshot of 25 vector(s) (fastembed-onnx, dimension 768)
Pipeline paragraphs [doc-3c95…]: done: 250 paragraph row(s) from 257 block(s), 7 skipped (tables/empty)
Pipeline block-sizes [doc-3c95…]: done: 0 block size row(s), 0 with a measured size
Pipeline paragraphs (heading rule) [doc-3c95…]: skipped: no measured block size for this document (the hybrid engine records sizes at ingest, …
Pipeline elements [doc-3c95…]: done: 0 table(s) (0 skipped, 0 without caption), 0 figure(s) (no figure placements recorded by the ingest: the hybrid engine records them), 0 table note(s)
...
Pipeline: 3 document(s); indexed, compacted, layers built; 0 stage failure(s)
```

Each `Pipeline` line names a stage, the document it ran on (`[run]` for the whole run), and the
result: `done`, `skipped` or `FAILED`. With the default engine, `block-sizes` always counts 0 and the heading
rule is `skipped`: that is expected.

Above these lines you see others that begin with `Warning:`. Most are only information. `sentence layer: 439
sentences …` is a count. `PDF image OCR failed` and `RapidOCR is not available` mean that archon looked for text
in a picture and found none. `image description skipped` means that no model for describing pictures is set up.
What counts is the last line and the exit status.

The stages run in this order:

| Stage | What it does |
|---|---|
| ingest | Reads the PDF, cuts the text into chunks, and stores every block and sentence with its page and box. |
| `index` | Makes the chunks searchable by meaning. |
| `audit` | Counts chunks that are not indexed. A document with such a chunk gets no paragraph or element rows. |
| `vector-compact` | Writes the search index to disk. |
| `paragraphs` | Builds the [paragraph rows](paragraphs.md). |
| `block-sizes` | Counts the font sizes that the ingest stored. Only the `hybrid` and `pymupdf` engines store them. |
| `paragraphs (heading rule)` | Builds the rows again, now with the font sizes, to decide better what is a heading. Skipped without font sizes. |
| `elements` | Builds the [table and figure rows](elements.md). |

The last line sums up the run. If files of the folder were passed over for their type, it ends with their
number, for example `; 2 file(s) passed over for their type`. Hidden files are not counted. Videos have a count of
their own, because archon reads one when you name it by itself.

A link to a file of the same folder is read like the file, under the name of the link. A link that leads out of the
folder, to another folder, to nothing or to itself is not followed: a line that begins with `Warning: link not followed`
names it and says why, and the last line has the number. So a folder that you got from somebody else does not choose
which of your other files are stored. To read what such a link leads to, name the file or the folder by itself.
A hard link is a file like any other and is read, and a link whose name begins with a dot is passed over without a
word, as hidden files are.

If any document or stage failed, the line counts it, the other documents still finish, and the command
exits with an error. So in a script, the exit status is enough.

You do not have to run anything after this. `archon kb ingest`, the web workbench, the web chat and
the `DocIngest` tool run the same stages; [Ingest entry points](entry-points.md) lists them all.

### Run only a part

| Flag | What runs | How to finish later |
|---|---|---|
| `--defer-index` | Only the ingest. The text is stored, but not searchable by meaning. | `archon docs index`, then the two build commands below |
| `--defer-layers` | Everything except paragraphs and elements. | The two build commands below |

```bash
archon docs index
archon corpus-index build-paragraphs --all
archon corpus-index build-elements --all
```

Both build commands can be repeated at any time. With `--doc <id>` they build one document.

## Check the result

```bash
archon docs status
archon docs list
```

`docs status` counts the documents by state, the chunks, and the PDFs that each engine read. `docs list` prints one line per document,
with its id, its state and its path:

```text
3 document(s):
  doc-3c95…  Ingested  …/papers/apssamp.pdf  [b98ea03b6417]
  doc-d27e…  Ingested  …/papers/sample-sigconf.pdf  [29bc06e4d367]
  doc-fc5a…  Ingested  …/papers/booktabs.pdf  [7052d0760750]
```

Four more commands look closer:

| Command | What you learn |
|---|---|
| `archon docs show <id>` | The pages, chunks and images of one document, and which engine read a PDF |
| `archon docs chunks <id>` | The chunks of one document, their pages, and whether each is indexed |
| `archon docs verify-integrity` | Whether the stored text is still the text that was ingested. Add `--doc <id>` for one document and `--json` for a script. |
| `archon corpus-index probes` | Per document: how many chunks and sentences have a box, and signs of damaged text |

`probes` prints the totals and writes its full report to `corpus-import/corpus-probes.json` beside the
store:

```text
documents: 3 | chunks: 25 | spatial coverage: 100.0% | full-spatial docs: 3 | ligature-affected docs: 0
```

## Find text

```bash
archon docs search "where do table captions go"
```

```text
Found 10 result(s) (25 chunks indexed, mode=hybrid):

  1. chunk-doc-3c95…-3  pages 4-5  score=1.000
  2. chunk-doc-d27e…-3  pages 3-4  score=0.853
  ...
```

A result is a chunk: a stretch of text that can run over two or three pages. `--debug` adds the start
of its text. `--doc <id>` keeps the results of one document. `--mode` chooses between `exact` (the words),
`semantic` (the meaning) and `hybrid` (both, the default; it has nothing to do with the PDF engine of that name). `exact` also returns chunks that hold only some
of the words.

To get from a sentence to its exact page and box, use `archon docs verify-quote`; see
[Anchoring](anchoring.md).

## What happens to each kind of PDF

Archon decides for each PDF how to read it.

| The PDF | How it is read | Boxes |
|---|---|---|
| Has real text ("born digital") | The native extractor reads the text and its positions from the PDF. No OCR. | Yes (`pdf-native`) |
| Is a scan, and Marker is configured | Marker reads the page images. | Yes (`marker`) |
| Is a scan, and Marker is not configured | The text layer, if there is one, and simple OCR of the page images | No |

For one PDF, the ingest prints the result as `PDF coord: pdf-native`. For a folder, and at the end of
`docs reprocess`, it counts the PDFs of each kind:

```text
PDF coord: 0 doc(s) COORD_MARKER, 3 COORD_PDF_NATIVE (real bboxes), 0 COORD_NONE (text fallback)
```

A scan read without Marker is `Ingested` and you can search it, but you get pages without boxes, and no
paragraph or element rows. In our test, a two-page scan gave `99 sentences (0 bbox, 99 page)` and
`0 paragraph row(s)`.

You can change how PDFs are read in `.archon/policy.toml`, for example:

```toml
[policy.docs.pdf]
pdf_native_engine = "hybrid"   # more tables, and figures; needs Python packages, see engines.md
```

| Key | Meaning |
|---|---|
| `use_pdf_native_extractor` | `true` by default. With `false`, PDFs with real text are read as plain text. They are `Ingested` and you can search them, but the run prints `PDF coord: none`, `(0 bbox, …)` and `0 paragraph row(s)`: no boxes, no paragraphs, no tables. |
| `pdf_native_engine` | `tsv` (default): poppler only, no Python packages. `hybrid`: text from poppler, tables and figures from PyMuPDF. `pymupdf`: both from PyMuPDF. See [The PDF engines](engines.md). |
| `marker_url` or `marker_sidecar` | The Marker server or script that reads scans. The script belongs in the policy of your home folder, not in the workspace's ([why](../policy.md#settings-that-name-a-program)). If a server is set, the run first waits up to two minutes for it and stops if it does not answer. If it fails on a document, that document fails; archon does not fall back to text without boxes. |
| `prefer_marker_for_born_digital` | `true` sends PDFs with real text to Marker too. |

More on the native extractor: [what it stores](native-extraction.md), [which script
runs](native-extraction-resolution.md), [its environment variables](native-extraction-environment.md).

## When a document fails

Archon does not store a badly read PDF as if it were good. A document gets the state `Failed` when:

- the file cannot be read;
- the text shows the marks of lost letters (broken `fi` and `fl` ligatures): two different words such as `frst` and
  `signifcant`, or one, when the document has fewer than ten correct words with `fi` or `ff` for each time it stands
  there. A single such word among many correct ones is most often a misprint of the author or of the OCR: the
  document is ingested, and a warning names the word and the first page with it. A reader that loses the ligatures of
  one font only looks the same, so compare that page with its text
  (`archon docs search "<word>" --mode exact --doc <document id> --debug`);
- no text came out, or no sentences;
- the native extractor failed on the file and only text without boxes was left.

```text
Pipeline: no document ingested; 1 document(s) failed at ingest; no stage ran
Error: pipeline: 1 document(s) failed at ingest: papers/lee.pdf: doc-538e… is Failed: ligature dropout: 2 word(s) of the text lack an fi, ff or fl ("frst"): …
```

The error names each failed document and says why, on one line. The other documents of the run are not affected. Find a
better copy of the file and ingest that. If the words of the message are printed like that in the document itself, ingest
it again with `ARCHON_ADMISSIBILITY=warn`, which admits it and keeps the message as a warning.

A missing program is different, because it would fail every PDF: poppler, Python, or a Python package when the
policy asks for `hybrid`. The run stops at the first one and says what to install. After that, run the same ingest again: failed documents are tried again.

## Run it again, redo, remove

**Again.** A file archon already has is skipped: `Skipped: duplicate (same content hash)`. The path does
not matter, only the content. So you can add files to the folder and ingest the whole folder again.

**Redo.** This reads the PDF again and keeps the document id, for example after you changed a setting:

```bash
archon docs reprocess <id>
```

You can also name a path, or the start of a path to redo several documents. Reprocessing can cut the
chunks differently. Chunk ids and byte positions that you noted before may then be wrong; find the quote
again as [Anchoring](anchoring.md) shows.

**Remove.** Two commands are needed, because `docs delete` does not remove the paragraph and element rows:

```bash
archon corpus-index clear-layers --doc <id>
archon docs delete <id>
```

```text
clear-layers: doc-285f…: removed 124 paragraph(s), 0 element(s), …
Deleted: doc-285f…  …/elstest-1p.pdf  (4 chunk(s), 8 page(s), 4 vector(s))
```

`clear-layers` stops with an error when there is nothing to remove, for example for a scan that was read
without boxes. Then only the second command is needed.

## See also

- [Document intelligence](../docs.md): OCR, image descriptions, embedding providers, answers from documents
- [Import formats](../corpus-index-import-formats.md): the files that the `corpus-index` import commands read
- [Configuration](../reference/config.md) and [Policy](../policy.md)
