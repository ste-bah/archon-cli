# Unreleased: PDF ingestion

One command now takes a folder of PDFs all the way to a library you can search and cite from. Every
paragraph, table and figure keeps its page and its box on that page, and a quote can be checked against the
PDFs and found back.

## Added — one command for the whole run

- **`archon docs ingest` finishes the job.** After reading the PDFs and indexing the text, it
  checks that no chunk was left out of the index, writes the search index to disk, and builds the paragraph,
  table and figure rows. It prints one line per stage.
- `archon kb ingest`, the reprocess commands, the web workbench, web chat attachments and the `DocIngest`
  tool run the same stages.
- `--defer-index` and `--defer-layers` leave stages out, for large batches.

See [Ingest a folder of PDFs](../ingestion/pipeline.md).

## Added — boxes without OCR

- **A PDF with real text is read by a native extractor.** It takes the text and its positions from the PDF
  itself, with no OCR and no GPU. Before, boxes needed a Marker setup.
- The default engine, `tsv`, needs poppler and Python 3 only. It finds few tables and no figures.
- The engine `hybrid` also takes the tables, figures and font sizes from PyMuPDF. On 28 test PDFs it found 127 tables
  where `tsv` found 6. You turn it on with one line of the policy, after you have installed its packages, which are under
  the AGPL-3.0. See [The PDF engines](../ingestion/engines.md).
- `archon docs doctor` checks that everything the extractor needs is installed, and says what is missing.
- **You see which engine reads your PDFs.** An ingest says it once, before the first PDF, with the policy file that
  chose the engine. `archon docs show <id>` names the engine of a stored PDF, and `archon docs status` counts the PDFs
  of each. See [Which engine read a document](../ingestion/engines.md#which-engine-read-a-document).

## Added — paragraphs, tables and figures

- **[Paragraphs](../ingestion/paragraphs.md):** one row per paragraph, with page, box, section and one of 17
  roles. The id depends only on the PDF and the text.
- **[Elements](../ingestion/elements.md):** one row per table and figure, with page, box, caption and notes.
- Both are read as JSON lines with `archon corpus-index dump-paragraphs` and `dump-elements`.

## Added — quotes with page and box

- **`archon docs verify-quote` points at the sentence.** It now gives the page of the match, a tight box and
  the byte positions, not only the chunk. It also finds a quote that leaves out a displayed equation, and names
  that equation. See [Anchoring](../ingestion/anchoring.md).
- **`archon corpus-index`** keeps your sources, quotes and claims in the same store. A quote that is not in its
  PDF is refused at the import, with the reason in a separate file, and the import exits with an error.

## Changed

- **A badly read document is refused.** A PDF whose text has lost letters, has no sentences, or came out without
  boxes after the extractor failed gets the state `Failed` instead of entering the library.
- **A failed document makes `archon docs ingest` exit with an error.** The other documents still finish.
  Before, the command exited with 0.
- **`archon docs verify-quote --doc <id>` refuses an id that is not in the store.** Before, it answered that
  the quote was not found. A quote that is not found still exits with 0.
- **The line that says where the boxes of a PDF came from starts with `PDF coord:`.** Before, it started with
  `Marker coord:`, also for a PDF that Marker had not read.
- **A project folder does not choose which programs archon runs.** `marker_python`, `marker_sidecar`,
  `external_downloader_bin`, `pdf_native_python` and `pdf_native_script` are read from `~/.archon/policy.toml` and
  `/etc/archon/policy.toml`, not from a project's `.archon/policy.toml`. See
  [Settings that name a program](../policy.md#settings-that-name-a-program).
- **Three setups that ran before now stop with a message.** Each would have run a program that the project folder
  chose, or another reader than the one asked for:
  - `ARCHON_PDFTOTEXT_BIN`, `ARCHON_PDFINFO_BIN`, `ARCHON_PDFIMAGES_BIN`, `ARCHON_PDFTOPPM_BIN`,
    `ARCHON_TESSERACT_BIN` or `ARCHON_RAPIDOCR_PYTHON` is a relative path, or names a program that is not there. Write
    the full path or the name of a command on the `PATH`. See [Environment variables](../reference/env-vars.md).
  - `ARCHON_PDF_NATIVE_PYTHON` is a relative path, such as `tools/python`. Write the full path.
  - `.archon/run` is a link. Remove the link; archon makes the folder itself.
- **More commands stop when a policy file does not load.** `archon docs search`, the `DocSearch` tool, `archon video
  ingest` and the dashboard went on with the default policy before. Now they stop and name the file, and the dashboard
  does not start. A policy file that is a link to nothing, or that lies in a folder you may not open, is such a fault
  too. See [A file that does not load](../policy.md#a-file-that-does-not-load).
- **A link in an ingested folder is read when it leads to a file of that folder.** Before, every link was passed over
  without a word. A link that leads out of the folder, to a folder or to nothing is not read: a warning names it with
  the reason, and the last line counts it. Name a file outside the folder by itself to read it.
- **Videos in a folder have their own count in the last line.** Before, they were counted as files of a type that
  archon does not read.

## Upgrade notes

> **The extractor needs poppler and Python 3.** `<checkout>/scripts/install-system-deps.sh` installs both, among the other
> system packages of archon. Without them, the ingest stops at the first PDF with real text and tells you the
> command. `archon docs doctor` checks them.

> **For tables and figures, turn on the `hybrid` engine.** Run
> `<checkout>/scripts/install-system-deps.sh --with-pdf-native` once and set
> `pdf_native_engine = "hybrid"` under `[policy.docs.pdf]`. This installs PyMuPDF, `pymupdf-layout` and
> `pymupdf4llm`, which are under the AGPL-3.0 or a commercial license and are not part of archon. Then run
> `archon docs reprocess <document-id>` for PDFs you have already ingested.

> **Move the programs out of your project policies.** If the `.archon/policy.toml` of a project has `marker_python`,
> `marker_sidecar`, `pdf_native_python` or `pdf_native_script`, an ingest stops and names the setting; for
> `external_downloader_bin`, a video ingest does. Move the line to `~/.archon/policy.toml` with the full path. Nothing
> that is stored changes.

> **An environment in a project's `.archon/venv-native` is not used any more.** Run
> `<checkout>/scripts/install-system-deps.sh --with-pdf-native` once; it makes the environment in
> `~/.archon/venv-native`, for every workspace. Until then, an ingest or a reprocess with `hybrid` stops and says so.

> **RapidOCR does not see packages of `pip install --user`.** Run `<checkout>/scripts/install-system-deps.sh --with-ocr`,
> or name a Python that has `rapidocr` with `ARCHON_RAPIDOCR_PYTHON`.

> **PDFs you ingested before have no paragraph, table or figure rows.** Run
> `archon docs reprocess <document-id>` to read them again. The document id stays the same.

> **Scripts that ignored the exit status of `docs ingest` may now stop.** A folder with one broken PDF
> ends with an error after the good ones are in.

> **`docs delete` does not remove the new rows.** Run
> `archon corpus-index clear-layers --doc <document-id>` as well.

## See also

- [Ingest a folder of PDFs](../ingestion/pipeline.md)
- [Ingest entry points](../ingestion/entry-points.md)
- [Import formats](../corpus-index-import-formats.md)
- [Environment variables of the native extractor](../ingestion/native-extraction-environment.md)
