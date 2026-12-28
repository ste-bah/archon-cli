# corpus-index import formats

Four `archon corpus-index` commands read files that other programs write: `import-annotations`,
`import-cards`, `import-relevance` and `import-block-sizes`. A fifth, `build-elements`, reads the figure-placement
files. Some of the programs that write these files are not published, so this note sets out the input
each Rust reader accepts, using the reader code as the only source. Someone can use it to write a producer
from scratch.

Conventions used below:

- **required** means the reader fails or refuses when the field is missing. The text says which outcome.
  **optional** means the reader uses the default it names.
- "aborts" means the command stops with an error at that file. Files processed earlier in the same run
  stay written. "refused" means the reader writes nothing for that unit (record, card or block), prints
  the reasons on stderr and moves on. The command still exits non-zero at the end.
- Every hash is a lowercase hex sha256. The store compares hashes as exact strings, so uppercase hex
  never matches.
- Paths are repository-relative, and `path:line` points at the reader.

The CLI definitions are in `src/cli_args/data_actions_corpus_index.rs`. The dispatch is in
`src/command/corpus_index.rs`.

Producers can read the store's ids and hashes back with the read commands: `dump-paragraphs` (`para_id`,
`text_sha256`), `dump-elements` (table `element_id`), `dump-blocks` (`chunk_id`, `block_idx`, `page`) and
`dump-cards` (the stored card).

## 1. `import-annotations <path> [--run-id <id>]`

Source: `src/command/corpus_index_annotations.rs:12-204`, `crates/archon-knowledge/src/annotations.rs:56-310`.

### Files

- If `<path>` is a directory, the reader takes every entry directly inside it, not recursively, whose
  name starts with `doc-` and whose extension is exactly `json`. It processes them in sorted order
  (`src/command/corpus_index_annotations.rs:15-25`).
- If `<path>` is not a directory, the reader takes it as one file. It does not check the name
  (`:26-28`).
- If the directory selects no files, the command aborts (`:29-34`).
- Each file is one JSON object for one document. If a file is not valid JSON, the command aborts (`:38-39`).

### Top level

| Field | JSON type | Required | Behaviour |
|---|---|---|---|
| `document_id` | string | required | Missing, non-string or `""`: aborts (`:86-89`). |
| `model` | string | optional | Missing or not a string: `""`. No error (`:62-67`, `:99`). |
| `prompt_sha256` | string | optional | Same as `model`. The default run id uses its first 12 characters (`:90-102`). |
| `vocab_sha256` | string | optional | Same as `model` (`:105`). |
| `vocab_status` | string | optional | Same as `model` (`:106`). |
| `records` | array of objects | required, non-empty | Missing or not an array counts as 0 records. 0 records aborts: "an empty annotation file is not an import" (`:109-114`, `:197-202`). |

The reader ignores any other top-level key.

The file's top-level fields set the provenance of every row whose record has no `provenance` of its own.
That provenance has `run_id` = `--run-id` when given. Otherwise `run_id` = `<first 12 chars of
prompt_sha256>:<model>` (`:90-107`).

### Record

| Field | JSON type | Required | Behaviour |
|---|---|---|---|
| `para_id` | string | required (checked against the store) | Missing or non-string reads as `""`, which is then refused as not annotatable (`:115`). |
| `text_sha256` | string | required (checked against the store) | Must be at least 8 characters and a prefix of the stored paragraph's `text_sha256`. Otherwise the record is refused. A full 64-character hash also passes (`annotations.rs:169-174`). |
| `summary` | string | required | Missing, or empty after trim: refused, "empty summary" (`annotations.rs:178-180`). |
| `tags` | array of strings | optional | Missing or not an array: `[]`. Non-string items are dropped silently (`:160-168`). |
| `roles` | object, string to string | optional | Missing or not an object: `{}`. Non-string values become `""` (`:169-177`). |
| `entities` | any JSON | optional | Stored verbatim as re-serialized JSON. Missing: `"[]"` (`:178-181`). |
| `stats` | any JSON | optional | Same as `entities` (`:182-185`). |
| `claim_candidates` | any JSON | optional | Same as `entities` (`:186-189`). |
| `proposed_concepts` | any JSON | optional | Same as `entities` (`:190-193`). |
| `provenance` | object | optional | See below (`:116-155`). |

The reader ignores any other record key. For example, the test fixtures carry a `role` key that is never
read (`:251-256`).

**Per-record `provenance`.** A record that carries this object stores it in place of the file's top level.
It is written by a pass that adds missing records or retags existing ones. The object must have all five
of these keys, each a non-blank string: `model`, `prompt_sha256`, `vocab_sha256`, `vocab_status`, `pass`.
If `provenance` is present but is not an object, or lacks any of the five keys, the command aborts and
nothing from that file is imported (`:116-142`). Other keys inside it are ignored. The record's row gets
`run_id` = `<base>:<pass>`. Here `<base>` is `--run-id` when given, else `<first 12 chars of the record's
prompt_sha256>:<record's model>` (`:143-153`).

### Checks against the store

The `para_id` must be a paragraph of this document in the paragraph layer, with one of these
annotatable roles: `body`, `abstract`, `caption`, `table-note`, `list`, `footnote`, `table-text`
(`annotations.rs:58-66`, `:197-202`).

The import refuses a record when any of these holds (`annotations.rs:156-185`):

- its `para_id` is unknown or has another role
- its `text_sha256` prefix does not match, or is shorter than 8 characters
- its `para_id` repeats an earlier record in the file ("duplicate record")
- its `summary` is empty

The paragraph's `text_sha256` is the sha256 of the paragraph's byte slice of its chunk. Its `para_id` is
`para-` followed by 32 hex characters (`crates/archon-knowledge/src/paragraphs.rs:7-8`).

If the document has no annotatable paragraphs at all, the command aborts with "build the paragraph layer
first" (`annotations.rs:203-207`).

### Write semantics

- The import replaces the document's rows. It deletes every existing `para_annotations` and
  `para_concept` row of the document, then writes the accepted records (`annotations.rs:220-273`).
  Refused records are therefore not kept from an earlier import.
- Each distinct tag becomes one `para_concept` edge `(para_id, tag)`, with `role = roles[tag]` (or `""`
  when absent) and `source = "annotation"` (`annotations.rs:274-302`).
- If any record was refused, the command exits non-zero after all files have run (`:56-58`).

### Minimal example (`doc-00000000-0000-0000-0000-000000000001.json`)

```json
{
  "document_id": "doc-00000000-0000-0000-0000-000000000001",
  "model": "example-model",
  "prompt_sha256": "1111111111111111111111111111111111111111111111111111111111111111",
  "vocab_sha256": "2222222222222222222222222222222222222222222222222222222222222222",
  "vocab_status": "locked",
  "records": [
    {
      "para_id": "para-00000000000000000000000000000001",
      "text_sha256": "33333333",
      "summary": "One-sentence summary of the paragraph.",
      "tags": ["example-concept"],
      "roles": {"example-concept": "measure"},
      "entities": [],
      "stats": [],
      "claim_candidates": [],
      "proposed_concepts": []
    }
  ]
}
```

## 2. `import-cards <path>`: format `studycard-import-v1`

Source: `src/command/corpus_index_cards.rs:13-72`, `crates/archon-knowledge/src/cards.rs:127-322`,
`crates/archon-knowledge/src/cards_verify.rs:45-245`, `crates/archon-knowledge/src/cards_import.rs:169-389`,
`crates/archon-knowledge/src/cards_texts.rs:40-197`.

### Files

- If `<path>` is a directory, the reader takes every entry directly inside it whose path ends with
  `.bundle.json`, in sorted order. No `doc-` prefix is needed (`src/command/corpus_index_cards.rs:16-22`).
- If `<path>` is not a directory, the reader takes it as one file, whatever its name (`:23-25`).
- If the directory selects no files, the command aborts (`:26-31`).
- Each file is one bundle, deserialized with serde into `Bundle`. Unknown keys are ignored, because no
  struct uses `deny_unknown_fields`. If a file is not valid JSON or lacks a required field, the command
  aborts (`:35-36`).
- If the bundle's `document_id` is not in the store, the command aborts (`cards_texts.rs:43-56`).
- A bundle that fails any check below is refused as a whole: nothing of it is written. The other files
  continue, and the command exits non-zero at the end (`:41-47`, `:66-70`).

### Bundle (`cards.rs:209-220`)

| Field | JSON type | Required | Check |
|---|---|---|---|
| `format` | string | required (serde) | Must equal `studycard-import-v1` (`cards_verify.rs:216-218`). |
| `document_id` | string | required (serde) | Must be a document in the store. |
| `schema_version` | string | required (serde) | Must equal `studycard-v1` (`cards_verify.rs:219-224`). |
| `provenance` | object | required (serde) | Every field inside is optional. See below. |
| `verdict` | object | required (serde) | See below. |
| `card` | any JSON (in practice an object) | required (serde) | `card.document_id` must be a string equal to the bundle's `document_id` (`cards_verify.rs:225-227`). |
| `anchors` | array of anchor objects | required (serde), non-empty | An empty array is refused: "a card without anchors is not a card" (`cards_verify.rs:228-230`). |
| `results` | array of result objects | optional, default `[]` | See below. |

**`provenance`** (`cards.rs:222-234`). Each of these is an optional string, default `""`: `model`,
`prompt_sha256`, `schema_sha256`, `vocab_sha256`, `run_id`. `run_id` is stored on every card, anchor
and result row.

**`verdict`** (`cards.rs:236-245`):

| Field | JSON type | Required |
|---|---|---|
| `complete` | boolean | required (serde) |
| `values` | integer | optional, default 0 |
| `rejected` | integer | optional, default 0 |
| `folds` | integer | optional, default 0 |

### Anchor (`cards.rs:247-284`, checked in `cards_verify.rs:45-211`)

| Field | JSON type | Required | Notes |
|---|---|---|---|
| `path` | string | required (serde) | The card field path the anchor supports. Must be unique within the bundle (`cards_verify.rs:50-53`). |
| `kind` | string | required (serde) | `"para"` or `"cell"`. Any other value is refused (`:207`). |
| `para_id` | string | `para`: required; default `""` | Must be a paragraph of the document (any role) (`:57-63`). |
| `quote` | string | `para`: required; default `""` | At least 4 whitespace-separated words, and a byte-exact substring of the paragraph's stored text. Offsets come from the first occurrence (`:71-82`; `MIN_QUOTE_WORDS`, `cards.rs:130`). |
| `element_id` | string | `cell`: required; default `""` | Must be a `table` element of the document, from `build-elements` (`:124-130`). |
| `row` | non-negative integer | `cell`: required | Missing on a cell anchor is refused (`:138-141`). |
| `col` | non-negative integer | `cell`: required | Same as `row`. |
| `cell` | string | `cell`: required; default `""` | Must equal the grid cell's text exactly (`:153-159`). |
| `fold` | string or null | optional | Stored as `""` when absent or null (`:54`). |
| `numeric` | boolean | optional, default false | Marks the anchor as supporting a number. |
| `value_text` | string | optional, default `""` | The number as written. |
| `box_text` | string | optional, default `""` | The printed token the box covers when the number touches punctuation. |
| `box` | object or null | optional | A word-tight box: `{"page": u32, "bbox": [x0, y0, x1, y1], "kind": string}`. `page` and `bbox` (exactly 4 numbers) are required inside it. `kind` is optional and the reader never uses it (`cards.rs:247-253`). |

The store checks itself as well. A paragraph whose stored slice no longer hashes to its `text_sha256` is
refused as a store defect. So is a table block that no longer hashes to its element's `text_sha256`
(`cards_verify.rs:64-70`, `:131-137`).

**Table grid used by cell anchors** (`cards_texts.rs:135-197`). The stored table block begins with the line
`[TABLE] Page N, R rows × C columns`, followed by markdown rows `| a | b |`. The reader drops the
separator row, where every cell is 3 or more `-` characters. Row 0 is the first markdown row, usually the
header, and row 1 is the first row after the separator. Cells are split on unescaped ` | ` and trimmed,
and `\|` becomes `|`. A `(row, col)` outside the grid is refused (`cards_verify.rs:149-152`).

### Result (`cards.rs:286-322`)

| Field | JSON type | Required |
|---|---|---|
| `result_id` | string | required (serde). Unique within the bundle (`cards_verify.rs:234-236`). |
| `study_id` | string | required (serde) |
| `quantity` | string | required (serde) |
| `metric_as_written` | string | required (serde) |
| `value_text` | string | required (serde) |
| `aggregate` | string | required (serde) |
| `source` | string | required (serde) |
| `anchor_path` | string | required (serde). Must equal the `path` of an anchor in the bundle (`cards_verify.rs:237-242`). |
| `cond_ids` | array of strings | optional, default `[]` |
| `measure`, `unit`, `unit_as_written`, `n_text` | string | optional, default `""` |
| `value`, `value_low`, `value_high` | number or null | optional, default null |
| `headline`, `approx`, `derived` | boolean | optional, default false |
| `spread`, `derivation` | any JSON | optional, default null. Stored as re-serialized JSON. |

### Write semantics

- The import replaces the document's card. It deletes the document's `study_cards`, `card_results`,
  `card_anchors` and `statistic` elements, then writes the new ones (`cards_import.rs:98-165`, `:201`).
- `study_cards.card_json` is `card` re-serialized by serde_json: compact, with object keys in serde_json's
  map order (`cards_import.rs:198`). It is not the file's bytes. See section 3 for why this matters.
- If the document's stored `card_json` differs from the new one by any byte, the import drops the
  document's `card_relevance` row (`cards_import.rs:199-203`).
- Result rows are keyed `<document_id>:<result_id>` (`cards_import.rs:284`).
- A `numeric: true` anchor with a `box` becomes a `doc_elements` row of kind `statistic`. Its text hash is
  the sha256 of `box_text` if that is set, else of `value_text`, else the quote's sha256
  (`cards_import.rs:332-387`).

### Minimal example (`doc-00000000-0000-0000-0000-000000000001.bundle.json`)

```json
{
  "format": "studycard-import-v1",
  "document_id": "doc-00000000-0000-0000-0000-000000000001",
  "schema_version": "studycard-v1",
  "provenance": {"model": "example-model", "run_id": "run-0001"},
  "verdict": {"complete": true, "values": 1, "rejected": 0, "folds": 0},
  "card": {"document_id": "doc-00000000-0000-0000-0000-000000000001"},
  "anchors": [
    {
      "path": "results.example",
      "kind": "para",
      "para_id": "para-00000000000000000000000000000001",
      "quote": "the mean error was 0.42 degrees",
      "numeric": true,
      "value_text": "0.42",
      "box": {"page": 3, "bbox": [100.0, 200.0, 120.0, 210.0]}
    }
  ],
  "results": [
    {
      "result_id": "R1",
      "study_id": "S1",
      "quantity": "accuracy",
      "metric_as_written": "mean error",
      "value_text": "0.42",
      "value": 0.42,
      "unit": "deg",
      "aggregate": "mean",
      "source": "text",
      "anchor_path": "results.example"
    }
  ]
}
```

## 3. `import-relevance <path> --app-context-sha256 <hex>`: format `card-relevance-v1`

Source: `src/command/corpus_index_cards.rs:77-181`, `crates/archon-knowledge/src/cards_relevance.rs:55-363`.
Invented examples of the shape: `crates/archon-knowledge/tests/fixtures/card_relevance/doc-*.json`. Next to
each one is the `.card_json` its `card_sha256` hashes.

### Arguments and files

- `--app-context-sha256` is trimmed, then must be exactly 64 lowercase hex characters. Otherwise the command
  aborts before any file is read (`src/command/corpus_index_cards.rs:102-111`).
- If `<path>` does not exist, the command aborts (`:78-80`).
- If `<path>` is a directory, the reader takes the regular files directly inside it whose name starts with
  `doc-` and ends with `.json`, in sorted order. Other files in the directory are ignored (`:84-96`).
- If `<path>` is not a directory, the reader takes it as one file (`:81-83`).
- If the directory selects no files, the command aborts (`:113-118`).
- The file name without `.json` is taken as the document id, even for a single file. So the file must be
  named `<document_id>.json` (`:122-126`).
- A file that cannot be read, or does not deserialize into `RelevanceFile`, is refused. Examples are a
  top-level value that is not an object, or a `format` that is not a string. The other files continue
  (`:127-134`).

### File (`cards_relevance.rs:145-156`)

| Field | JSON type | Required | Check |
|---|---|---|---|
| `format` | string | serde default `""`; effectively required | Must equal `card-relevance-v1` (`:276-278`). |
| `document_id` | string | serde default `""`; effectively required | Must be non-empty (`:279-281`) and equal the file name's document id (`:282-289`). |
| `row` | object | serde default none; effectively required | Missing or `null`: refused, "the file has no row" (`:290-293`). See below. |
| `card_sha256` | string | serde default `""`; effectively required | Must be non-empty (`:294-300`) and equal `sha256(study_cards.card_json)` of the store's card for this document (`:301-311`). |

The reader ignores the keys `block` and `provenance`, and any others (`:1-8`, `:145`).

### `row` (`cards_relevance.rs:57-70`, `:180-257`)

The reader takes `row` as an ordered key list. Its keys must be exactly these 10, in this order, each once.
Any missing, extra, repeated or reordered key refuses the file (`:180-211`).

| # | Key | JSON type | Further check |
|---|---|---|---|
| 1 | `document_id` | string | Must equal the file's `document_id` (`:237-242`). |
| 2 | `signals_json` | string | Must parse as a JSON array, for example `"[]"` (`:243-248`). |
| 3 | `transfer` | string | |
| 4 | `transfer_why` | string | |
| 5 | `contradicts` | string | |
| 6 | `deflationary` | boolean | The only non-string column (`:89-90`). |
| 7 | `note` | string | |
| 8 | `app_context_sha256` | string | Must equal `--app-context-sha256` exactly (`:249-255`). |
| 9 | `model` | string | |
| 10 | `run_id` | string | |

The import refuses a file whose column has the wrong JSON type. `null` counts as a wrong type
(`:217-236`). The reader checks no enum values for `transfer` or `contradicts`.

### The store side

- The document must already have a study card. Otherwise the file is refused with "has no study card in this
  store" (`:302-303`).
- `card_sha256` is the sha256 of the stored `study_cards.card_json` bytes. That string is serde_json's
  compact re-serialization of the bundle's `card` (section 2), not the bundle file's bytes. The fixture
  `.card_json` files show the form: no whitespace, with keys sorted, because serde_json's
  `preserve_order` feature is off in this workspace's builds (see the note at
  `crates/archon-tools/src/repeat_tool_guard.rs:379-387`).
- A file that passes is written with `:put` on `document_id`, so a re-import replaces that document's row.
  `card_sha256` is stored as the 11th column (`:317-363`).
- An older `card_relevance` without the `card_sha256` column is upgraded on the first write (`:335`).
- If any file was refused, the command exits non-zero at the end (`src/command/corpus_index_cards.rs:175-179`).

### Minimal example (`doc-00000000-0000-0000-0000-000000000001.json`)

```json
{
  "format": "card-relevance-v1",
  "document_id": "doc-00000000-0000-0000-0000-000000000001",
  "row": {
    "document_id": "doc-00000000-0000-0000-0000-000000000001",
    "signals_json": "[]",
    "transfer": "none",
    "transfer_why": "",
    "contradicts": "",
    "deflationary": false,
    "note": "",
    "app_context_sha256": "4444444444444444444444444444444444444444444444444444444444444444",
    "model": "example-model",
    "run_id": "run-0001"
  },
  "card_sha256": "5555555555555555555555555555555555555555555555555555555555555555"
}
```

## 4. `import-block-sizes <path>`: block-size JSONL

Source: `src/command/corpus_index_blocks.rs:223-288`, `crates/archon-docs/src/store/chunks.rs:285-313`,
`crates/archon-docs/src/schema.rs:266-281`.

### Files

- If `<path>` is a directory, the reader takes entries directly inside it whose name starts with `doc-` and
  whose extension is exactly `jsonl`, in sorted order (`src/command/corpus_index_blocks.rs:225-235`).
- If `<path>` is not a directory, the reader takes it as one file, whatever its name (`:236-238`).
- If the directory selects no files, the command aborts (`:239-244`).

### Rows: one JSON object per line

Lines that are blank or only whitespace are skipped. A line that is not valid JSON aborts the command at
that file (`:248-253`).

| Field | JSON type | Required | Behaviour |
|---|---|---|---|
| `chunk_id` | string | required | A store chunk id, as `dump-blocks` prints it. |
| `block_idx` | non-negative integer | required | Must be a JSON integer. `3.0` does not count (`as_u64`). |
| `font_size` | number | required | An integer or a float. |
| `lines` | non-negative integer | optional | Missing, negative or non-integer: 0. A row with `lines > 0` counts as a measured size (`:262-265`). |
| `source` | string | optional | Missing or not a string: `""` (`:271`). |

A row that is missing `chunk_id`, `block_idx` or `font_size`, or has the wrong type for one of them, is a
malformed line. The reader skips and counts it, keeps the file's good rows, and after all files exits
non-zero ("N malformed line(s)") (`:254-261`, `:284-286`). A file with no usable row at all aborts the
command (`:274-276`). Other keys are ignored.

### Write semantics

- Rows are upserted on `(chunk_id, block_idx)` into `doc_chunk_block_sizes`
  (`crates/archon-docs/src/store/chunks.rs:285-313`).
- The reader does not check that the chunk or block exists in the store.
- Absent rows mean "unknown size", never 0 (`crates/archon-docs/src/schema.rs:266-269`).
- `clear-layers` finds a document's rows by the prefix `chunk-<document_id>-`, so rows must use the
  store's real chunk ids (`crates/archon-knowledge/src/layers.rs:10-11`).

### Minimal example (`doc-00000000-0000-0000-0000-000000000001.jsonl`)

```json
{"chunk_id": "chunk-doc-00000000-0000-0000-0000-000000000001-0", "block_idx": 0, "font_size": 9.5, "lines": 3, "source": "example"}
```

## 5. `build-elements --figures <dir>`: figure-placement JSONL

Source: `src/cli_args/data_actions_corpus_index.rs` (`BuildElements`), `src/command/corpus_index_elements.rs:10-99`,
`crates/archon-knowledge/src/elements.rs:104-163`, `crates/archon-knowledge/src/elements_build.rs:169-196`, `:226-262`.

### Files

- `--figures` defaults to `.archon/figures`, relative to the working directory
  (`src/cli_args/data_actions_corpus_index.rs`).
- For each document being built (`--doc <id>`, or `--all` Ingested documents), the reader opens
  `<dir>/<document_id>.jsonl` (`src/command/corpus_index_elements.rs:37`).
- **Missing file:** this covers both no file and a path that is not a regular file. The reader prints a
  warning ("no figures file … tables only") and counts the document under "documents without a figures
  file". It builds the document with zero figures (`:63-70`).
- **Empty file:** the reader also builds zero figures, but prints no warning and counts nothing.
- In both cases the rebuild deletes the document's existing non-statistic elements before writing. Any
  figure rows written earlier are therefore removed (`elements_build.rs:226-262`).
- The document must be Ingested. Otherwise the command aborts (`elements_build.rs:31-38`).

### Rows: one JSON object per line (`src/command/corpus_index_elements.rs:38-62`)

Lines are filtered silently. Nothing is counted or reported for these cases:

- a line that does not start with `{` as its first character is ignored, including lines with leading
  whitespace;
- a line that is not valid JSON is ignored;
- **a line is kept only if it has a `skip` key whose value is `null`.** A line without `skip`, or with any
  non-null `skip` (a reason string), is dropped (`:43`);
- a kept line that fails the field rules below is dropped.

| Field | JSON type | Required | Behaviour |
|---|---|---|---|
| `skip` | null | required, and must be null | A placement that was kept. |
| `page` | non-negative integer | required | Same page numbering as the block layer, which captions are matched in. |
| `bbox` | array of exactly 4 numbers | required | `[x0, y0, x1, y1]` in the block layer's page coordinates. |
| `xref` | integer | optional, default -1 | Becomes the element's `text_sha256` as `"xref:<xref>"`, so it is part of the element id (`elements_build.rs:171`, `:178`). |
| `area_share` | number | optional, default 0.0 | Parsed into `FigureInput` but not used by the build (`elements.rs:104-111`). |

Other keys are ignored. Every kept line becomes one `figure` element, with `block_idx = -1` and
`source = "pymupdf"`, and with the nearest caption paragraph attached if there is one
(`elements_build.rs:169-196`). The element id is
`"el-" + sha256(doc_sha256 ␟ "figure" ␟ page ␟ bbox(2 dp) ␟ "xref:<xref>")[..32]`. Two lines with the same
page, bbox (to 2 decimal places) and xref collapse to one row (`elements.rs:146-163`).

### Minimal example (`doc-00000000-0000-0000-0000-000000000001.jsonl`)

```json
{"page": 4, "bbox": [72.0, 100.0, 300.0, 320.0], "xref": 12, "area_share": 0.18, "skip": null}
```

## Snapshot directory

`corpus-index export-snapshot` writes to `--out`, which defaults to `reports/snapshot` under the current
directory (`src/cli_args/data_actions_corpus_index.rs`, `ExportSnapshot`; a test there,
`snapshot_default_export_snapshot_out_is_reports_snapshot`, holds the default).
The output is one sorted JSONL file per relation, plus `counts.json` and `SHA256SUMS`
(`src/command/corpus_index_snapshot.rs:83-89`).

## Producers

The block sizes of §4 and the figure placements of §5 are written by the native ingest itself: with the
`hybrid` engine and the `pymupdf` engine, which a policy turns on ([the engines](ingestion/engines.md)),
`docs ingest` and `docs reprocess` store both in the
run that writes the chunks ([`ingestion/native-extraction.md`](ingestion/native-extraction.md)), and
`build-paragraphs` / `build-elements` read them from the store. The two PyMuPDF scripts that used to write
these folders (under `scripts/corpus-index/`) are retired: they measured the same
PDFs with the same library a second time.

The two readers stay, for a document whose ingest recorded neither: an ingest with the default engine, `tsv`, a flat-text ingest
(no sidecar) and a store made before the native extras. Such a document gets its sizes and placements by
`archon docs reprocess <document_id>` with the `hybrid` or `pymupdf` engine. A folder made earlier is still
read as it is: `archon corpus-index import-block-sizes <dir>` (§4) and `build-elements --figures <dir>` (§5;
`build-elements` reads the folder only for a document without a placements row). A producer written from
scratch to §4 or §5 is read the same way; `archon corpus-index dump-blocks --doc <id>` prints the
`chunk_id` and `block_idx` a block-size row needs, and the size row each block already has.

The producers of annotation records, study-card bundles and relevance blocks are not published. For
those three formats, this note is the contract.
