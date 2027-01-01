//! Which store and which policy a command that stores text uses: `kb reprocess` the store that
//! `kb ingest` wrote, and a policy file that does not load is an error before anything is stored,
//! never the default policy.

use super::*;

use archon_docs::models::DocumentStatus;
use archon_sdk::web::chat::{WebChatAttachment, WebChatSubmitRequest};

/// A workspace whose policy file is there and does not load: it does not parse, it cannot be read
/// (a folder is in its place, which holds on every platform), or it names a program to run.
fn workspaces_with_a_bad_policy(tmp: &Path) -> Vec<(&'static str, PathBuf)> {
    let workspace = |name: &str| {
        let archon = tmp.join(name).join(".archon");
        std::fs::create_dir_all(&archon).unwrap();
        (tmp.join(name), archon.join("policy.toml"))
    };
    let (garbled, file) = workspace("garbled");
    std::fs::write(file, "[policy.docs.pdf\npdf_native_engine = \"ts").unwrap();
    let (unreadable, file) = workspace("unreadable");
    std::fs::create_dir(file).unwrap();
    let (program, file) = workspace("program");
    std::fs::write(file, "[policy.docs.pdf]\npdf_native_python = \"tool\"\n").unwrap();
    vec![
        ("garbled", garbled),
        ("unreadable", unreadable),
        ("program", program),
    ]
}

#[test]
#[serial(pipeline_embed)]
fn kb_reprocess_works_on_the_store_that_kb_ingest_wrote() {
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let kb_store = store_path(&tmp.path().join("kb"));
    let docs_store = store_path(&tmp.path().join("docs"));
    let _env = DocsDbEnv::set(&docs_store);
    let text = tmp.path().join("page.txt");
    std::fs::write(&text, "Archon keeps a page. It keeps its source.").unwrap();
    let ingest = ["kb", "ingest", &arg(&text), "--kb", "corpus"];
    run_kb(&kb_store, &ingest);
    let db = open_store(&kb_store);
    let document = only_document(&db);
    // Only a run on this store turns it back.
    let failed = DocumentStatus::Failed;
    archon_docs::store::update_doc_status(&db, &document.document_id, &failed).unwrap();

    let action = kb_action(&["kb", "reprocess", "--kb", "corpus"]);
    runtime()
        .block_on(crate::command::kb::handle_kb_command_at(&kb_store, action))
        .unwrap_or_else(|e| panic!("kb reprocess: {e:#}"));
    assert_eq!(only_document(&db).document_id, document.document_id);
    assert_eq!(only_document(&db).status, DocumentStatus::Ingested);
    assert!(!docs_store.exists(), "the other store was opened");
}

#[test]
#[serial(pipeline_embed)]
fn kb_ingest_and_kb_reprocess_refuse_a_policy_that_does_not_load() {
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let text = tmp.path().join("page.txt");
    std::fs::write(&text, "Archon keeps a page.").unwrap();
    for (what, workspace) in workspaces_with_a_bad_policy(tmp.path()) {
        let db_path = store_path(&tmp.path().join(format!("{what}-store")));
        let file = arg(&text);
        let ingest = vec!["kb", "ingest", &file];
        let reprocess = vec!["kb", "reprocess", "--kb", "corpus"];
        for args in [ingest, reprocess] {
            let policy = || crate::command::docs_reprocess::load_policy_in(&workspace);
            let run = crate::command::kb::handle_kb_command_in(&db_path, policy, kb_action(&args));
            let said = match runtime().block_on(run) {
                Ok(()) => panic!("{what}: {args:?} ran"),
                Err(e) => format!("{e:#}"),
            };
            assert!(said.contains("policy.toml"), "{what}: {args:?}: {said}");
            assert!(!db_path.exists(), "{what}: {args:?} opened the store");
        }
        // A command that extracts nothing needs no policy.
        let policy = || crate::command::docs_reprocess::load_policy_in(&workspace);
        let list = kb_action(&["kb", "list"]);
        let run = crate::command::kb::handle_kb_command_in(&db_path, policy, list);
        runtime().block_on(run).unwrap();
    }
}

#[test]
#[serial(pipeline_embed)]
fn a_web_chat_turn_with_an_upload_refuses_a_policy_that_does_not_load() {
    use base64::Engine;

    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let request = WebChatSubmitRequest {
        message: "What does the page say?".into(),
        attachments: vec![WebChatAttachment {
            file_name: "page.txt".into(),
            size_bytes: 20,
            mime_type: "text/plain".into(),
            accepted: true,
            policy_reason: String::new(),
            data_base64: Some(
                base64::engine::general_purpose::STANDARD.encode("Archon keeps a page."),
            ),
            stored_path: None,
            document_id: None,
            failure: None,
        }],
    };
    for (what, workspace) in workspaces_with_a_bad_policy(tmp.path()) {
        let db_path = store_path(&tmp.path().join(format!("{what}-store")));
        let uploads = tmp.path().join(format!("{what}-uploads"));
        let places = crate::command::web_chat::TurnPlaces {
            cwd: workspace,
            docs_db: db_path.clone(),
            uploads: uploads.clone(),
        };
        let turn = crate::command::web_chat::run_turn(
            &places,
            "message-1",
            &request,
            |prompt| async move { anyhow::bail!("the message was sent: {prompt}") },
        );
        let said = match runtime().block_on(turn) {
            Ok(output) => panic!("{what}: the turn went on: {}", output.policy_reason),
            Err(e) => format!("{e:#}"),
        };
        assert!(said.contains("policy.toml"), "{what}: {said}");
        assert!(!db_path.exists(), "{what}: the store was opened");
        assert!(!uploads.exists(), "{what}: a file was stored");
    }
}
