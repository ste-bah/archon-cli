//! One web chat turn, from the request to what the browser is told: a failed ingest or stage
//! is in the returned attachment, a fault of the run stops the turn before the message is sent, an
//! accepted upload finishes without its client, and a turn keeps its own VLM provider. The live
//! session is a closure that notes the prompts it gets; the rest is the production code.

use super::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use archon_docs::models::DocumentStatus;
use archon_sdk::web::chat::{WebChatAttachment, WebChatBackendOutput, WebChatSubmitRequest};
use base64::Engine;

use crate::command::web_chat::{TurnPlaces, run_turn};

const MISSING: &str = "a required dependency is missing";

/// A workspace below `tmp` with `policy` as its policy file, and a store beside it.
fn places(tmp: &Path, policy: &str) -> TurnPlaces {
    let cwd = tmp.join("workspace");
    std::fs::create_dir_all(cwd.join(".archon")).unwrap();
    std::fs::write(cwd.join(".archon").join("policy.toml"), policy).unwrap();
    TurnPlaces {
        cwd,
        docs_db: store_path(tmp),
        uploads: tmp.join("uploads"),
    }
}

fn file(name: &str, mime: &str, bytes: &[u8]) -> WebChatAttachment {
    WebChatAttachment {
        file_name: name.into(),
        size_bytes: bytes.len() as u64,
        mime_type: mime.into(),
        accepted: true,
        policy_reason: "ok".into(),
        data_base64: Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
        stored_path: None,
        document_id: None,
        failure: None,
    }
}

/// The fixture PDF, made a document of its own by a trailing comment.
fn pdf(name: &str) -> WebChatAttachment {
    let mut bytes = table_pdf();
    bytes.extend_from_slice(format!("% {name}\n").as_bytes());
    file(name, "application/pdf", &bytes)
}

fn notes(name: &str) -> WebChatAttachment {
    let text = format!("# {name}\n\nA note about energeia, long enough to be a chunk of text.\n");
    file(name, "text/markdown", text.as_bytes())
}

fn request(attachments: Vec<WebChatAttachment>) -> WebChatSubmitRequest {
    WebChatSubmitRequest {
        message: "summarise these".into(),
        attachments,
    }
}

/// Runs one turn and returns its result with the prompts the session got.
fn turn(
    places: &TurnPlaces,
    attachments: Vec<WebChatAttachment>,
    reply: Result<&str, &str>,
) -> (anyhow::Result<WebChatBackendOutput>, Vec<String>) {
    let sent = Mutex::new(Vec::new());
    let request = request(attachments);
    let output = runtime().block_on(run_turn(places, "webmsg_test", &request, |prompt| {
        sent.lock().unwrap().push(prompt);
        let reply = reply
            .map(str::to_string)
            .map_err(|e| anyhow::anyhow!("{e}"));
        async move { reply }
    }));
    (output, sent.into_inner().unwrap())
}

fn failure(attachment: &WebChatAttachment) -> &str {
    attachment.failure.as_deref().unwrap_or("no failure told")
}

/// `(file name, status)` of every document in the store, by name.
fn documents(places: &TurnPlaces) -> Vec<(String, DocumentStatus)> {
    let docs = archon_docs::store::list_doc_sources(&open_store(&places.docs_db)).unwrap();
    let name = |p: &str| Path::new(p).file_name().unwrap().to_str().unwrap().into();
    let mut docs: Vec<_> = docs
        .into_iter()
        .map(|d| (name(&d.source_path), d.status))
        .collect();
    docs.sort_by(|a: &(String, _), b| a.0.cmp(&b.0));
    docs
}

#[test]
#[serial(pipeline_embed)]
fn a_failed_ingest_and_a_failed_stage_are_told_to_the_browser() {
    let _provider = install_failing_provider();
    let tmp = tempfile::tempdir().unwrap();
    let places = places(tmp.path(), "");
    let sheet = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    let files = vec![
        file("broken.xlsx", sheet, b"not a workbook"),
        file("blob.bin", "application/octet-stream", b"\x00\x01"),
        notes("notes.md"),
    ];
    let (output, sent) = turn(&places, files, Ok("done"));

    let output = output.unwrap();
    assert!(output.accepted, "{output:?}");
    let [broken, blob, notes] = &output.attachments[..] else {
        panic!("three attachments: {output:?}");
    };
    // The ingest failed: the browser gets the reason, not only the status.
    assert!(failure(broken).starts_with("ingest failed: "), "{broken:?}");
    assert!(
        failure(broken).contains("spreadsheet workbook"),
        "{broken:?}"
    );
    assert!(failure(blob).contains("Unsupported media type"), "{blob:?}");
    assert!(broken.document_id.is_none() && blob.document_id.is_none());
    // A stage failed after the text was stored: the document stays, the stage is named.
    let stage = "pipeline stage failed: audit ";
    assert!(failure(notes).contains(stage), "{notes:?}");
    assert!(notes.document_id.is_some(), "{notes:?}");
    let stored = documents(&places);
    assert!(
        stored.contains(&("notes.md".into(), DocumentStatus::Ingested)),
        "{stored:?}"
    );
    // The prompt keeps its lines.
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].contains("- Docs ingest: ingest failed: "),
        "{}",
        sent[0]
    );
    assert!(
        sent[0].contains(&format!("- Ingest warning: {stage}")),
        "{}",
        sent[0]
    );
}

#[test]
#[serial(pipeline_embed)]
fn an_attached_pdf_named_in_capitals_is_ingested() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let places = places(tmp.path(), "");
    let (output, sent) = turn(&places, vec![pdf("REPORT.PDF")], Ok("done"));
    let output = output.unwrap();
    assert_eq!(output.attachments[0].failure, None);
    assert!(output.attachments[0].document_id.is_some(), "{output:?}");
    let stored = documents(&places);
    assert_eq!(stored, [("REPORT.PDF".into(), DocumentStatus::Ingested)]);
    assert!(sent[0].contains("## Attachment: REPORT.PDF"), "{}", sent[0]);
}

#[test]
#[serial(pipeline_embed)]
fn a_session_that_fails_still_tells_what_became_of_the_files() {
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let files = vec![file("blob.bin", "application/octet-stream", b"\x00\x01")];
    let (output, sent) = turn(&places(tmp.path(), ""), files, Err("permission required"));
    assert_eq!(sent.len(), 1);
    let output = output.expect("the attachments are returned with the session's error");
    assert!(!output.accepted);
    assert_eq!(
        output.policy_reason,
        "chat runtime failed: permission required"
    );
    assert!(failure(&output.attachments[0]).contains("Unsupported media type"));
}

/// A variable of the process for one test, put back as it was on drop.
struct Variable(&'static str, Option<std::ffi::OsString>);

impl Variable {
    fn set(name: &'static str, value: &Path) -> Self {
        let before = std::env::var_os(name);
        unsafe { std::env::set_var(name, value) };
        Self(name, before)
    }
}

impl Drop for Variable {
    fn drop(&mut self) {
        match self.1.take() {
            Some(before) => unsafe { std::env::set_var(self.0, before) },
            None => unsafe { std::env::remove_var(self.0) },
        }
    }
}

/// Named once, the message is not sent, a later PDF is not attempted, another file is.
#[test]
#[serial(pipeline_embed)]
fn a_missing_interpreter_stops_the_turn_and_is_named_once() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let python = tmp.path().join("no_such_python");
    let _python = Variable::set("ARCHON_PDF_NATIVE_PYTHON", &python);
    let places = places(tmp.path(), "");
    let files = vec![pdf("a.pdf"), notes("notes.md"), pdf("b.pdf")];
    let (output, sent) = turn(&places, files, Ok("done"));

    assert_eq!(sent, Vec::<String>::new(), "the message is not sent");
    let output = output.unwrap();
    assert!(!output.accepted, "{output:?}");
    let reason = &output.policy_reason;
    assert!(reason.starts_with("message not sent: a.pdf: "), "{reason}");
    assert!(reason.contains("install-system-deps"), "{reason}");
    let told = format!("{output:?}");
    assert_eq!(told.matches(MISSING).count(), 1, "{told}");

    let [a, notes, b] = &output.attachments[..] else {
        panic!("three attachments: {output:?}");
    };
    assert!(failure(a).starts_with("ingest failed: "), "{a:?}");
    assert!(
        notes.failure.is_none() && notes.document_id.is_some(),
        "{notes:?}"
    );
    assert!(failure(b).starts_with("not attempted: "), "{b:?}");
    for attachment in &output.attachments {
        assert!(
            !attachment.policy_reason.contains("forwarded"),
            "{attachment:?}"
        );
        assert!(Path::new(attachment.stored_path.as_deref().unwrap()).is_file());
    }
    let left = [
        ("a.pdf".to_string(), DocumentStatus::Failed),
        ("notes.md".to_string(), DocumentStatus::Ingested),
    ];
    assert_eq!(documents(&places), left);
}

/// The sidecar here is a Python script that notes each start and exits 4 (a missing dependency).
/// The interpreter is the real sidecar's, which takes the flags every interpreter is started with.
#[test]
#[serial(pipeline_embed)]
fn two_pdfs_without_an_environment_start_the_sidecar_once() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let (script, starts) = (tmp.path().join("sidecar.py"), tmp.path().join("starts"));
    let body = format!(
        "with open({:?}, 'a') as starts:\n    print('start', file=starts)\nraise SystemExit(4)\n",
        arg(&starts)
    );
    std::fs::write(&script, body).unwrap();
    let _script = Variable::set("ARCHON_PDF_NATIVE_SCRIPT", &script);
    let places = places(tmp.path(), "");
    let (output, sent) = turn(&places, vec![pdf("a.pdf"), pdf("b.pdf")], Ok("done"));
    let starts = std::fs::read_to_string(&starts).unwrap();
    assert_eq!(starts.lines().count(), 1, "sidecar starts");
    assert_eq!(sent.len(), 0, "the message is not sent");
    assert!(output.unwrap().policy_reason.contains(MISSING));
}

#[test]
#[serial(pipeline_embed)]
fn an_accepted_upload_finishes_when_the_client_has_gone() {
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let places = places(tmp.path(), "");
    let request = request(vec![notes("a.md"), notes("b.md")]);
    let rt = runtime();
    let dropped = rt.block_on(async {
        let send = |_| async { panic!("a turn without its client sends nothing") };
        // One poll, then the future is dropped, as axum drops it for a client that went away.
        tokio::time::timeout(
            Duration::ZERO,
            run_turn(&places, "webmsg_test", &request, send),
        )
        .await
    });
    assert!(dropped.is_err(), "the turn was dropped before it ended");

    let done = [
        ("a.md".to_string(), DocumentStatus::Ingested),
        ("b.md".to_string(), DocumentStatus::Ingested),
    ];
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while documents(&places) != done && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(documents(&places), done);
    drop(rt); // waits for the ingest thread
    let pending = archon_docs::store::count_unindexed_ingested_chunks(&open_store(&places.docs_db));
    assert_eq!(pending.unwrap(), 0, "the stages ran too");
}

struct SecondTurn;

impl archon_docs::vlm::VlmDescriptionProvider for SecondTurn {
    fn describe_image(
        &self,
        _: &[u8],
        _: Option<&str>,
    ) -> Result<String, archon_docs::errors::DocsError> {
        Ok("described by the second turn".into())
    }
}

/// Answers a description, and meanwhile a second turn registers its own provider.
struct WhileASecondTurnStarts;

impl wiremock::Respond for WhileASecondTurnStarts {
    fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
        archon_docs::vlm::set_provider(Box::new(SecondTurn));
        let said = serde_json::json!({"message": {"content": "described by the first turn"}});
        wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({"choices": [said]}))
    }
}

#[test]
#[serial(pipeline_embed)]
fn a_second_turn_does_not_change_the_first_turns_vlm_provider() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let _provider = install_provider();
    let rt = runtime();
    let server = rt.block_on(async {
        let server = MockServer::start().await;
        let models = serde_json::json!({"data": [{"id": "eyes"}]});
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(models))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(WhileASecondTurnStarts)
            .mount(&server)
            .await;
        server
    });
    let tmp = tempfile::tempdir().unwrap();
    let policy = format!(
        "[policy.docs.vlm]\nenabled = true\nmode = \"local\"\nprovider = \"openai-compat\"\n\
         [policy.docs.vlm.openai_compat]\nendpoint = \"{}/v1\"\nmodel = \"eyes\"\n\
         [policy.workers]\nvlm = \"allow-local\"\n",
        server.uri()
    );
    let places = places(tmp.path(), &policy);
    // A project's VLM provider is used only from a folder the user approved (the workspace
    // approval of `archon_policy::workspace`); this one is approved for the process.
    archon_policy::workspace::review(&places.cwd)
        .unwrap()
        .for_session()
        .unwrap();
    let png = |tag: &str| {
        let bytes = [b"\x89PNG\r\n\x1a\n", tag.as_bytes()].concat();
        file(&format!("{tag}.png"), "image/png", &bytes)
    };
    let (output, sent) = turn(&places, vec![png("first"), png("second")], Ok("done"));
    let registered: Option<Arc<_>> = archon_docs::vlm::get_registered_provider();
    archon_docs::vlm::clear_provider();

    assert!(output.unwrap().accepted);
    let db = open_store(&places.docs_db);
    for doc in archon_docs::store::list_doc_sources(&db).unwrap() {
        let described =
            archon_docs::store::list_image_descriptions_for_doc(&db, &doc.document_id).unwrap();
        let described: Vec<_> = described.iter().map(|d| d.description.as_str()).collect();
        let source = &doc.source_path;
        assert_eq!(
            described,
            ["described by the first turn"],
            "{source}\n{sent:?}"
        );
    }
    assert!(registered.is_some(), "the second turn keeps its provider");
}
