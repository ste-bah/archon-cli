//! Entry-point parity: every caller that adds a source reaches
//! `archon_knowledge::pipeline::ingest_path` with nothing switched off. Each in-process test
//! makes ONE call to the entry point as the binary makes it (argv parsed by the real CLI, then
//! the real handler) against a scratch store, and reads the store's relations afterwards:
//! chunks stored and none pending, `doc_paragraphs` and `doc_elements` rows present.
//!
//! `archon_knowledge::pipeline::tests` proves the pipeline itself; these prove the callers.
//! `/api/ingest/run` and the `DocIngest` tool spawn the binary, so their parity tests pin the
//! spawned argument vector in `archon-sdk` (`web::ingest_jobs`) and `archon-tools` (`docs`).
//! The table of entry points is `docs/ingestion/entry-points.md`.
//!
//! The PDF tests run the native Python sidecar, on every platform, on its default engine,
//! `tsv`, as a workspace without a policy file does. Each first asks [`host_runs_the_sidecar`]: a
//! host without poppler's pdftotext or a Python skips the test with a line naming the test and
//! what is missing, and a runner that sets `ARCHON_TEST_REQUIRE_PDF_TOOLS=1` fails it instead,
//! because a skip there would prove nothing.

mod names_in_capitals;
mod run_faults;
mod store_and_policy;
mod support;
mod web_chat_turn;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use clap::Parser;
use serial_test::serial;

use crate::cli_args::{Cli, Commands, DocsAction, KbAction};
use support::*;

/// `ARCHON_DOCS_DB_PATH` set to a scratch store for one test, under the lock every test that
/// sets it holds, and put back as it was on drop (a failing assertion included).
struct DocsDbEnv {
    previous: Option<OsString>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl DocsDbEnv {
    fn set(db_path: &Path) -> Self {
        let lock = crate::command::store_paths::DOCS_DB_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let previous = std::env::var_os("ARCHON_DOCS_DB_PATH");
        // SAFETY: DOCS_DB_ENV_LOCK, held until drop, serialises the tests that set this variable.
        unsafe { std::env::set_var("ARCHON_DOCS_DB_PATH", db_path) };
        Self {
            previous,
            _lock: lock,
        }
    }
}

impl Drop for DocsDbEnv {
    fn drop(&mut self) {
        // SAFETY: the lock is still held (fields drop after this body).
        unsafe {
            match self.previous.take() {
                Some(v) => std::env::set_var("ARCHON_DOCS_DB_PATH", v),
                None => std::env::remove_var("ARCHON_DOCS_DB_PATH"),
            }
        }
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn parse(args: &[&str]) -> Commands {
    Cli::try_parse_from(std::iter::once("archon").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("archon {args:?} does not parse: {e}"))
        .command
        .expect("a subcommand")
}

fn docs_action(args: &[&str]) -> DocsAction {
    match parse(args) {
        Commands::Docs { action } => action,
        _ => panic!("archon {args:?} is not a docs command"),
    }
}

fn kb_action(args: &[&str]) -> KbAction {
    match parse(args) {
        Commands::Kb { action } => action,
        _ => panic!("archon {args:?} is not a kb command"),
    }
}

/// `archon docs <args>` through the binary's docs dispatcher, on the store `ARCHON_DOCS_DB_PATH`
/// names (the caller holds [`DocsDbEnv`]).
fn run_docs(args: &[&str]) {
    let action = docs_action(args);
    let config = archon_core::config::ArchonConfig::default();
    let env_vars = archon_core::env_vars::load_env_vars_from(&Default::default());
    runtime()
        .block_on(crate::command::docs::handle_docs_command(
            action, &config, &env_vars,
        ))
        .unwrap_or_else(|e| panic!("archon {args:?} failed: {e:#}"));
}

/// `archon kb <args>` through the binary's kb dispatcher, on the store at `db_path`.
fn run_kb(db_path: &Path, args: &[&str]) {
    let action = kb_action(args);
    runtime()
        .block_on(crate::command::kb::handle_kb_command_at(db_path, action))
        .unwrap_or_else(|e| panic!("archon {args:?} failed: {e:#}"));
}

fn arg(path: &Path) -> String {
    path.to_str().expect("a UTF-8 temp path").to_string()
}

/// Whether this host runs the native sidecar's default engine: poppler's pdftotext on the PATH,
/// and the interpreter the sidecar resolves, which needs no package. Otherwise the test
/// is skipped with a `SKIP <test>: this host lacks <tool>` line written past libtest's capture,
/// and where `ARCHON_TEST_REQUIRE_PDF_TOOLS=1` it fails naming the tool instead
/// (`archon_test_support::pdf_test_gate`).
fn host_runs_the_sidecar() -> bool {
    let pdf = archon_policy::EffectivePolicy::default().docs.pdf;
    let python = archon_docs::pdf_native_source::PdfNativeSource::interpreter_for(&pdf).0;
    use archon_test_support::pdf_test_gate::{Lack, PdfTool};
    let mut lacks = Vec::new();
    if std::process::Command::new("pdftotext")
        .arg("-v")
        .output()
        .is_err()
    {
        lacks.push(Lack::new(PdfTool::Poppler, "poppler's pdftotext"));
    }
    lacks.extend(archon_test_support::pdf_test_gate::missing_python(
        &python, &python, None,
    ));
    let test = archon_test_support::pdf_test_gate::this_test();
    archon_test_support::pdf_test_gate::pdf_tools_present(&test, &lacks)
}

/// `archon docs ingest <pdf> --yes` into a fresh store; the store's path and document id.
/// `--yes` only skips the enrichment-plan prompt an interactive terminal would show; it is not
/// a pipeline option.
fn docs_ingest_into(tmp: &Path) -> (PathBuf, String) {
    let db_path = store_path(tmp);
    let pdf = write_pdf(tmp, "paper.pdf");
    let _env = DocsDbEnv::set(&db_path);
    run_docs(&["docs", "ingest", &arg(&pdf), "--yes"]);
    let id = only_document(&open_store(&db_path)).document_id;
    (db_path, id)
}

/// `archon kb ingest <pdf>` into a fresh store; the store's path and document id.
fn kb_ingest_into(tmp: &Path) -> (PathBuf, String) {
    let db_path = store_path(tmp);
    let pdf = write_pdf(tmp, "paper.pdf");
    run_kb(&db_path, &["kb", "ingest", &arg(&pdf)]);
    let id = only_document(&open_store(&db_path)).document_id;
    (db_path, id)
}

/// A document stored by the bare ingest, as an older binary left it: chunks, no layers. Its id.
fn store_without_layers(db: &cozo::DbInstance, tmp: &Path) -> String {
    let pdf = write_pdf(tmp, "paper.pdf");
    let policy = archon_policy::EffectivePolicy::default();
    let stored = runtime()
        .block_on(archon_docs::ingest::ingest_file_with_policy(
            db, &pdf, &policy,
        ))
        .unwrap();
    let before = store_state(db, &stored.document_id);
    assert!(before.chunks > 0, "the setup stored chunks: {before:?}");
    assert!(
        before.paragraphs.is_empty() && before.elements.is_empty(),
        "the setup built no layer: {before:?}"
    );
    stored.document_id
}

#[test]
#[serial(pipeline_embed)]
fn entry_point_parity_docs_ingest_runs_every_stage() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db_path, id) = docs_ingest_into(tmp.path());
    assert_every_stage_ran("docs ingest", &open_store(&db_path), &id);
}

#[test]
#[serial(pipeline_embed)]
fn entry_point_parity_docs_reprocess_runs_every_stage() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let db_path = store_path(tmp.path());
    let db = open_store(&db_path);
    let id = store_without_layers(&db, tmp.path());

    let _env = DocsDbEnv::set(&db_path);
    run_docs(&["docs", "reprocess", &id]);
    assert_every_stage_ran("docs reprocess", &db, &id);
}

#[test]
#[serial(pipeline_embed)]
fn entry_point_parity_kb_reprocess_runs_every_stage() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let db_path = store_path(tmp.path());
    let db = open_store(&db_path);
    let id = store_without_layers(&db, tmp.path());
    archon_docs::store::assign_document_to_kb(&db, "parity", &id).unwrap();

    // `kb reprocess` opens the store `ARCHON_DOCS_DB_PATH` names, as `docs reprocess` does.
    let _env = DocsDbEnv::set(&db_path);
    run_kb(&db_path, &["kb", "reprocess", "--kb", "parity"]);
    assert_every_stage_ran("kb reprocess", &db, &id);
}

#[test]
#[serial(pipeline_embed)]
fn entry_point_parity_kb_ingest_file_runs_every_stage() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (db_path, id) = kb_ingest_into(tmp.path());
    assert_every_stage_ran("kb ingest <file>", &open_store(&db_path), &id);
}

#[test]
#[serial(pipeline_embed)]
fn entry_point_parity_kb_ingest_url_runs_every_stage() {
    if !host_runs_the_sidecar() {
        return;
    }
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let _provider = install_provider();
    let rt = runtime();
    // A loopback server for the one request `kb ingest <url>` makes.
    let server = rt.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/paper.pdf"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "application/pdf")
                    .set_body_bytes(table_pdf()),
            )
            .expect(1)
            .mount(&server)
            .await;
        server
    });
    let tmp = tempfile::tempdir().unwrap();
    let db_path = store_path(tmp.path());
    let url = format!("{}/paper.pdf", server.uri());
    let action = kb_action(&["kb", "ingest", &url]);
    rt.block_on(crate::command::kb::handle_kb_command_at(&db_path, action))
        .unwrap_or_else(|e| panic!("archon kb ingest {url} failed: {e:#}"));
    let db = open_store(&db_path);
    let id = only_document(&db).document_id;
    assert_every_stage_ran("kb ingest <url>", &db, &id);
    rt.block_on(server.verify());
}

#[test]
#[serial(pipeline_embed)]
fn entry_point_parity_web_chat_attachment_runs_every_stage() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let db_path = store_path(tmp.path());
    // The attachment as `store_and_ingest_attachment` leaves it: decoded and written to disk.
    let pdf = write_pdf(tmp.path(), "upload.pdf");
    let db = open_store(&db_path);
    let policy = archon_policy::EffectivePolicy::default();
    let summary = runtime()
        .block_on(crate::command::web_chat::ingest_attachment(
            &db, &db_path, &pdf, &policy,
        ))
        .unwrap_or_else(|e| panic!("the web chat attachment ingest failed: {e:#}"));
    assert!(summary.was_new, "a fresh store: the attachment is new");
    assert!(!summary.chunks.is_empty(), "the chat prompt gets chunks");
    // The store below shows the index and two layers; a failed compact, block-size or heading
    // stage shows only here.
    assert_eq!(summary.stage_failures, Vec::<String>::new());
    assert_eq!(only_document(&db).document_id, summary.document_id);
    assert_every_stage_ran("web chat attachment", &db, &summary.document_id);
}

#[test]
#[serial(pipeline_embed)]
fn entry_point_parity_docs_ingest_and_kb_ingest_agree() {
    // A document id is a fresh UUID per store (`archon_docs::ingest`), so two fresh stores never
    // share one; the document's identity across stores is its content hash, and every `para_id`
    // is derived from that hash, the page, the ordinal and the paragraph text.
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (docs_db, docs_id) = docs_ingest_into(a.path());
    let (kb_db, kb_id) = kb_ingest_into(b.path());
    let (docs_db, kb_db) = (open_store(&docs_db), open_store(&kb_db));
    assert_eq!(
        only_document(&docs_db).content_hash,
        only_document(&kb_db).content_hash,
        "the same bytes are the same document"
    );
    let docs_paras = layer_keys(&docs_db, "doc_paragraphs", &docs_id);
    let kb_paras = layer_keys(&kb_db, "doc_paragraphs", &kb_id);
    assert!(!docs_paras.is_empty(), "docs ingest built paragraphs");
    assert_eq!(
        docs_paras, kb_paras,
        "the same para_id set from both entry points"
    );
}

/// The CLI's defaults: `docs ingest`, `docs reprocess`, `kb ingest` and `kb reprocess` without a
/// flag parse to no opt-out, and each of the two flags parses to its own. Runs on every platform.
#[test]
fn entry_point_parity_cli_defaults_switch_nothing_off() {
    let ingest = |args: &[&str]| match docs_action(args) {
        DocsAction::Ingest(a) => (a.defer_index, a.defer_layers),
        other => panic!("{other:?}"),
    };
    let reprocess = |args: &[&str]| match docs_action(args) {
        DocsAction::Reprocess(a) => (a.defer_index, a.defer_layers),
        other => panic!("{other:?}"),
    };
    let kb = |args: &[&str]| match kb_action(args) {
        KbAction::Ingest {
            defer_index,
            defer_layers,
            ..
        }
        | KbAction::Reprocess {
            defer_index,
            defer_layers,
            ..
        } => (defer_index, defer_layers),
        other => panic!("{other:?}"),
    };
    assert_eq!(ingest(&["docs", "ingest", "p.pdf"]), (false, false));
    assert_eq!(reprocess(&["docs", "reprocess", "doc-1"]), (false, false));
    assert_eq!(kb(&["kb", "ingest", "p.pdf"]), (false, false));
    assert_eq!(
        kb(&["kb", "ingest", "https://example.org/p.pdf"]),
        (false, false)
    );
    assert_eq!(kb(&["kb", "reprocess", "--kb", "notes"]), (false, false));
    assert_eq!(
        kb(&["kb", "reprocess", "--kb", "notes", "--defer-index"]),
        (true, false)
    );
    assert_eq!(
        ingest(&["docs", "ingest", "p.pdf", "--defer-index"]),
        (true, false)
    );
    assert_eq!(
        reprocess(&["docs", "reprocess", "doc-1", "--defer-layers"]),
        (false, true)
    );
    assert_eq!(
        kb(&["kb", "ingest", "p.pdf", "--defer-layers"]),
        (false, true)
    );
}
