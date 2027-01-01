# Ingest entry points

Every way of adding a source runs one pipeline, `archon_knowledge::pipeline::ingest_path`:
ingest → index with the completion audit → vector-compact → paragraphs → block sizes →
paragraphs (heading rule) → elements. The only opt-outs are `--defer-index` and `--defer-layers`
on the CLI commands; no other caller switches a stage off.

| Entry point | Code location | How it reaches `ingest_path` | Test that proves it |
|-------------|---------------|------------------------------|---------------------|
| `archon docs ingest <path>` | `src/command/docs.rs` (`handle_ingest_inner`), dispatched from `src/command/docs/dispatch.rs` | Calls `ingest_path` with `IngestSource::Path` and the options from its two flags (`docs/pipeline_output.rs::options`); the stage rows are printed by `pipeline_output::print_stage` and the exit status comes from `pipeline_output::finish` | `entry_point_parity_docs_ingest_runs_every_stage` |
| `archon docs reprocess <target>` | `src/command/docs_reprocess.rs` (`reprocess_documents`) | Calls `ingest_path` with `IngestSource::Reprocess` on the matched documents | `entry_point_parity_docs_reprocess_runs_every_stage` |
| `archon kb ingest <file or directory>` | `src/command/docs/kb_ingest.rs` (`ingest_source`), dispatched from `src/command/kb.rs` | `pipeline_output::run` with `IngestSource::Path` | `entry_point_parity_kb_ingest_file_runs_every_stage` |
| `archon kb ingest <url>` | `src/command/docs/kb_ingest.rs` (`ingest_source`), fetch in `src/command/kb_url.rs` | The page is fetched and stored by `kb_url::ingest_url`; then `pipeline_output::run` with `IngestSource::Stored` runs the stages after ingest on it | `entry_point_parity_kb_ingest_url_runs_every_stage` (a loopback server) |
| `archon kb reprocess <kb>` | `src/command/kb_reprocess.rs` | `docs_reprocess::reprocess_documents`, as `docs reprocess`, on the store that `kb ingest` writes (`ARCHON_KB_DB_PATH`, else the shared store) | `entry_point_parity_kb_reprocess_runs_every_stage`; the store by `kb_reprocess_works_on_the_store_that_kb_ingest_wrote` |
| Web chat attachment | `src/command/web_chat.rs` (`ingest_attachment`) | Calls `ingest_path` with `IngestSource::Path` on the stored upload and `PipelineOptions::default()`: no opt-out. The chat prompt takes the document id, warnings and chunks from the report's `IngestOutcome::File`; a failed ingest or stage is named in the prompt and in the attachment returned to the browser ([what a failure does](native-extraction-resolution.md#a-file-attached-in-the-web-chat)) | `entry_point_parity_web_chat_attachment_runs_every_stage`; the whole turn: `web_chat_turn` |
| `POST /api/ingest/run` (targets `docs`, `document`, `kb`) | `crates/archon-sdk/src/web/ingest_jobs.rs` (`command_args`, `start_job`) | Spawns the binary as `archon docs ingest <source>` or `archon kb ingest <source>`, so it runs the rows above; it passes no flag | `entry_point_parity_web_ingest_run_spawns_docs_and_kb_ingest_without_an_opt_out` (archon-sdk) |
| `DocIngest` tool | `crates/archon-tools/src/docs.rs` (`ingest_args`), spawned by `evidence_cli::run_archon` | Spawns `archon docs ingest <path>`; the tool's only input is `path`, so nothing can add a flag | `entry_point_parity_doc_ingest_spawns_docs_ingest_without_an_opt_out` (archon-tools) |

`kb ingest`, `kb reprocess`, `docs reprocess` and a web chat turn with an attachment read the
workspace's policy before they open the store. A policy file that cannot be read or does not parse
ends them with an error that names it, and nothing is stored; the default policy stands in for an
absent file only. [A file that does not load](../policy.md#a-file-that-does-not-load) lists what else stops.

## What the tests check

The in-process tests live in the binary, `src/command/entry_point_parity_tests.rs`, because the
handlers are `pub(crate)`. Each one parses the command line with the real CLI parser, makes one
call to the handler against a scratch store (`<tmp>/store/archon-data.db`, the vector store
beside it), and reads the store's relations afterwards: chunks stored and none left pending
(the completion audit's own check), `doc_paragraphs` rows and `doc_elements` rows present. The
layer stages run for a document only when its audit row passed, so the layer rows are the
audit's verdict as well. The fixture is a one-page born-digital PDF built in code (a paragraph,
a captioned ruled table and a second paragraph). A deterministic embedding provider is
installed before the call, so no embedding model is resolved or downloaded; everything else is
the production code, the native Python sidecar included.

`entry_point_parity_docs_ingest_and_kb_ingest_agree` ingests the same bytes through `docs ingest`
and `kb ingest` into two fresh stores and checks the same content hash and the same `para_id`
set. The document id is not compared: it is a fresh UUID per store, so two fresh stores never
share one; the content hash is the document's identity across stores, and each `para_id` is
derived from it. `entry_point_parity_cli_defaults_switch_nothing_off` checks that the four commands parse to
no opt-out without a flag. The web chat test also checks that no stage failed: its handler returns a
failed stage beside the document, where the CLI handlers exit non-zero.

`/api/ingest/run` and `DocIngest` spawn the `archon` binary, so a test process cannot hand them
an embedding provider; there is no end-to-end run of them. Their tests pin the argument vector
they spawn (`docs ingest <path>`, `kb ingest <source>`, no `--defer-index`, no `--defer-layers`)
and fail if a flag is added. That the spawned commands run every stage is what the in-process
tests above prove.

The PDF tests run the native sidecar with the default engine, `tsv`, on every platform, and check that it was that
engine. A host without poppler or Python skips them with a `SKIP` line that names what is missing. Where
`ARCHON_TEST_REQUIRE_PDF_TOOLS=1` is set they fail instead, because a skip there would prove nothing; whether `CI` is
set does not matter.

Run them with:

```
cargo test -p archon-cli-workspace --bin archon entry_point_parity -- --test-threads=1
cargo test -p archon-sdk --lib web::ingest_jobs
cargo test -p archon-tools --lib docs
```
