use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use archon_docs::errors::DocsError;
use archon_docs::vlm::factory::VlmProviderInitReport;
use archon_sdk::web::chat::{
    WebChatAttachment, WebChatBackend, WebChatBackendOutput, WebChatSubmitRequest,
};
use async_trait::async_trait;
use base64::Engine;
use cozo::DbInstance;

use crate::cli_args::Cli;
use crate::session::WebSessionHandle;

const MAX_SNIPPET_CHARS: usize = 12_000;
const MAX_CHUNKS_PER_ATTACHMENT: usize = 6;

pub(crate) struct WebChatBridge {
    session: Arc<WebSessionHandle>,
    cwd: PathBuf,
}

/// Where a turn reads its policy and keeps its uploads.
#[derive(Clone)]
pub(crate) struct TurnPlaces {
    /// The workspace whose policy applies.
    pub(crate) cwd: PathBuf,
    pub(crate) docs_db: PathBuf,
    /// Each message's files go to a folder of their own below this one.
    pub(crate) uploads: PathBuf,
}

impl WebChatBridge {
    pub(crate) async fn new(
        config: &archon_core::config::ArchonConfig,
        cli: &Cli,
        env_vars: &archon_core::env_vars::ArchonEnvVars,
        resolved_flags: &archon_core::cli_flags::ResolvedFlags,
    ) -> Result<Self> {
        let session_id = format!("web-{}", uuid::Uuid::new_v4());
        let session =
            crate::session::spawn_web_session(config, &session_id, cli, env_vars, resolved_flags)
                .await?;
        Ok(Self {
            session,
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        })
    }
}

#[async_trait]
impl WebChatBackend for WebChatBridge {
    async fn submit(
        &self,
        message_id: &str,
        request: WebChatSubmitRequest,
    ) -> Result<WebChatBackendOutput> {
        let places = TurnPlaces {
            cwd: self.cwd.clone(),
            docs_db: crate::command::docs_reprocess::docs_db_path(),
            uploads: upload_root()?,
        };
        run_turn(&places, message_id, &request, |prompt| {
            self.session.submit(prompt)
        })
        .await
    }
}

impl WebChatBridge {
    pub(crate) async fn begin_shutdown(&self) {
        self.session.begin_shutdown().await;
    }

    pub(crate) async fn finish_shutdown(&self) -> Result<()> {
        self.session.finish_shutdown().await
    }
}

/// One chat turn: the attachments are stored and ingested, then `send` hands the prompt to the
/// live session and returns its reply.
///
/// The returned attachments tell the browser what failed; the prompt tells the model. A fault of
/// the run (a missing PDF environment) stops the turn: it is named once, in
/// `policy_reason`, and the message is not sent.
pub(crate) async fn run_turn<F, R>(
    places: &TurnPlaces,
    message_id: &str,
    request: &WebChatSubmitRequest,
    send: F,
) -> Result<WebChatBackendOutput>
where
    F: FnOnce(String) -> R,
    R: Future<Output = Result<String>>,
{
    let handled = "chat message handled by the live Archon session";
    if request.attachments.is_empty() {
        return Ok(WebChatBackendOutput {
            accepted: true,
            reply: send(request.message.trim().to_string()).await?,
            policy_reason: handled.into(),
            attachments: Vec::new(),
        });
    }
    let taken = take_attachments(places, message_id, &request.attachments).await?;
    let told = |policy_reason| {
        let stored = taken.stored.iter();
        stored.map(|item| item.metadata(policy_reason)).collect()
    };
    if let Some(stopped) = &taken.stopped {
        tracing::warn!("web chat turn {message_id} stopped: {stopped}");
        return Ok(WebChatBackendOutput {
            accepted: false,
            reply: String::new(),
            policy_reason: format!("message not sent: {stopped}"),
            attachments: told("stored; the message was not sent"),
        });
    }
    let attachments = told("stored and forwarded to live session");
    let (accepted, reply, policy_reason) =
        match send(prompt_with_attachments(&request.message, taken)).await {
            Ok(reply) => (true, reply, handled.into()),
            Err(error) => (
                false,
                String::new(),
                format!("chat runtime failed: {error}"),
            ),
        };
    Ok(WebChatBackendOutput {
        accepted,
        reply,
        policy_reason,
        attachments,
    })
}

/// What became of a turn's attachments.
struct TakenAttachments {
    stored: Vec<StoredAttachment>,
    /// The file the run stopped on, with the fault.
    stopped: Option<String>,
    vlm: VlmProviderInitReport,
}

/// Stores and ingests the attachments of a turn, one after the other.
///
/// An accepted upload always finishes, also when the client has gone: the handler's future is then
/// dropped, but the work is on a blocking thread, which runs to the end. (`ingest_path` needs the
/// thread anyway: its progress callback is not `Send`.) The VLM provider is this run's own, so a
/// turn that starts or ends meanwhile cannot replace or clear it.
async fn take_attachments(
    places: &TurnPlaces,
    message_id: &str,
    attachments: &[WebChatAttachment],
) -> Result<TakenAttachments> {
    let (places, message_id) = (places.clone(), message_id.to_string());
    let attachments = attachments.to_vec();
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        // Policy first: a policy file that does not load ends the turn before anything is stored.
        let policy = crate::command::docs_reprocess::load_policy_in(&places.cwd)?;
        let db = archon_docs::acquire_docs_db(&places.docs_db)?;
        let _ = crate::command::docs_embedding::init_embedding(&db);
        // Kept until after `block_on`: its HTTP client is a blocking one, dropped outside async.
        let (provider, vlm) = archon_docs::vlm::factory::provider_for_run(&policy);
        let work = store_and_ingest_all(&places, &message_id, &attachments, &db, &policy);
        let work = archon_docs::vlm::in_run(Some(provider.clone()), work);
        let (stored, stopped) = runtime.block_on(work)?;
        for item in &stored {
            if let Some(failure) = item.failure() {
                tracing::warn!(attachment = %item.name, %failure, "web chat attachment failed");
            }
        }
        Ok(TakenAttachments {
            stored,
            stopped,
            vlm,
        })
    })
    .await
    .context("the attachments' ingest task did not finish")?
}

/// After a fault of the run the PDFs left are stored and not attempted: each would fail the same
/// way. The other files do not need what is missing and are ingested.
async fn store_and_ingest_all(
    places: &TurnPlaces,
    message_id: &str,
    attachments: &[WebChatAttachment],
    db: &Arc<DbInstance>,
    policy: &archon_policy::EffectivePolicy,
) -> Result<(Vec<StoredAttachment>, Option<String>)> {
    let mut stored = Vec::new();
    let mut stopped: Option<(String, String)> = None;
    for attachment in attachments {
        let name = &attachment.file_name;
        let mut item = store_attachment(places, message_id, attachment)
            .with_context(|| format!("failed to store {name}"))?;
        let is_pdf = archon_docs::ingest::detect_media_type(&item.path) == "application/pdf";
        item.ingest = match &stopped {
            Some((on, _)) if is_pdf => Err(anyhow!("not attempted: the turn stopped on {on}")),
            _ => ingest_attachment(db, &places.docs_db, &item.path, policy)
                .await
                .context("ingest failed"),
        };
        if let Err(error) = &item.ingest
            && let Some(fault) = error.downcast_ref::<DocsError>()
            && fault.stops_the_run()
        {
            stopped = Some((name.clone(), format!("{name}: {fault}")));
            item.ingest = Err(anyhow!(
                "ingest failed: the turn stopped on this file (the turn's error says why)"
            ));
        }
        stored.push(item);
    }
    Ok((stored, stopped.map(|(_, fault)| fault)))
}

fn prompt_with_attachments(message: &str, taken: TakenAttachments) -> String {
    let mut prompt = String::new();
    let message = message.trim();
    if message.is_empty() {
        prompt.push_str("Use the uploaded files as context.");
    } else {
        prompt.push_str(message);
    }
    prompt.push_str("\n\nUploaded files were stored locally and ingested into the Archon docs store. Use them as first-class context for this turn.\n");
    prompt.push_str(&format!(
        "VLM enrichment: {} ({})\n",
        taken.vlm.provider, taken.vlm.message
    ));

    for item in taken.stored {
        prompt.push_str(&format!(
            "\n## Attachment: {}\n- MIME: {}\n- Bytes: {}\n- Stored path: {}\n",
            item.name,
            item.mime,
            item.bytes,
            item.path.display()
        ));
        match item.ingest {
            Ok(summary) => {
                prompt.push_str(&format!(
                    "- Docs document_id: {} ({})\n",
                    summary.document_id,
                    if summary.was_new {
                        "new ingest"
                    } else {
                        "existing duplicate"
                    }
                ));
                for warning in summary.warnings.iter().chain(&summary.stage_failures) {
                    prompt.push_str(&format!("- Ingest warning: {warning}\n"));
                }
                append_chunks(&mut prompt, &summary.chunks);
            }
            Err(error) => {
                prompt.push_str(&format!("- Docs ingest: {error:#}\n"));
                if let Some(text) = item.text_preview {
                    prompt.push_str("\nExtracted text preview:\n");
                    prompt.push_str(&text);
                    if !text.ends_with('\n') {
                        prompt.push('\n');
                    }
                }
            }
        }
    }
    prompt
}

struct StoredAttachment {
    name: String,
    mime: String,
    bytes: usize,
    path: PathBuf,
    text_preview: Option<String>,
    ingest: Result<IngestSummary>,
}

impl StoredAttachment {
    fn metadata(&self, policy_reason: &str) -> WebChatAttachment {
        WebChatAttachment {
            file_name: self.name.clone(),
            size_bytes: self.bytes as u64,
            mime_type: self.mime.clone(),
            accepted: true,
            policy_reason: policy_reason.into(),
            data_base64: None,
            stored_path: Some(self.path.to_string_lossy().to_string()),
            document_id: self.document_id(),
            failure: self.failure(),
        }
    }

    /// Why the upload is not, or not fully, searchable: its ingest failed or was not attempted, or
    /// a stage after the ingest failed (the document then stays, with its id).
    fn failure(&self) -> Option<String> {
        match &self.ingest {
            Ok(summary) if summary.stage_failures.is_empty() => None,
            Ok(summary) => Some(summary.stage_failures.join("; ")),
            Err(error) => Some(format!("{error:#}")),
        }
    }

    /// The docs id ingest assigned, or `None` when the ingest failed. Never an
    /// empty string: "no id" and "the empty id" must not look the same in the
    /// browser.
    fn document_id(&self) -> Option<String> {
        self.ingest
            .as_ref()
            .ok()
            .map(|summary| summary.document_id.clone())
            .filter(|id| !id.is_empty())
    }
}

pub(crate) struct IngestSummary {
    pub(crate) document_id: String,
    pub(crate) was_new: bool,
    pub(crate) warnings: Vec<String>,
    /// Each reads `pipeline stage failed: <stage> [<document>]: <error>`.
    pub(crate) stage_failures: Vec<String>,
    pub(crate) chunks: Vec<String>,
}

/// Decodes an attachment and writes it to disk; its ingest is still to come.
fn store_attachment(
    places: &TurnPlaces,
    message_id: &str,
    attachment: &WebChatAttachment,
) -> Result<StoredAttachment> {
    let bytes = decode_attachment(attachment)?;
    let upload_dir = places.uploads.join(message_id);
    std::fs::create_dir_all(&upload_dir)?;
    let path = upload_dir.join(safe_file_name(&attachment.file_name, &attachment.mime_type));
    std::fs::write(&path, &bytes)?;
    let text_preview = text_preview(&attachment.mime_type, &bytes);
    Ok(StoredAttachment {
        name: attachment.file_name.clone(),
        mime: attachment.mime_type.clone(),
        bytes: bytes.len(),
        path,
        text_preview,
        ingest: Err(anyhow!("not attempted")),
    })
}

fn decode_attachment(attachment: &WebChatAttachment) -> Result<Vec<u8>> {
    let data = attachment
        .data_base64
        .as_deref()
        .context("attachment payload missing base64 bytes")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .context("attachment payload is not valid base64")?;
    if bytes.len() as u64 != attachment.size_bytes {
        bail!(
            "attachment size mismatch for {}: declared {}, decoded {}",
            attachment.file_name,
            attachment.size_bytes,
            bytes.len()
        );
    }
    Ok(bytes)
}

/// Ingests a stored upload through the default pipeline (`archon_knowledge::pipeline::ingest_path`)
/// with no opt-out, as `docs ingest` does: indexed with the completion audit, vector-compacted,
/// paragraph, block-size and element layers built.
/// A document that fails at ingest is an error, with the reason; a stage that fails after ingest is
/// named in the summary, and the stored chunks are still handed over.
pub(crate) async fn ingest_attachment(
    db: &Arc<DbInstance>,
    db_path: &Path,
    path: &Path,
    policy: &archon_policy::EffectivePolicy,
) -> Result<IngestSummary> {
    use archon_knowledge::pipeline::{IngestOutcome, IngestSource, PipelineOptions};
    let report = archon_knowledge::pipeline::ingest_path(
        db,
        Some(db_path),
        IngestSource::Path(path),
        policy,
        PipelineOptions::default(),
        &mut |_| {},
    )
    .await?;
    let result = match &report.ingest {
        IngestOutcome::File(result) => result,
        IngestOutcome::Directory(_) => bail!("an attachment is one file, not a directory"),
        IngestOutcome::Reprocess(_) | IngestOutcome::Stored => {
            bail!("a path ingest reported a reprocess or stored outcome")
        }
    };
    if !report.ingest_failures.is_empty() {
        // The report names the document and its status; why it failed is in the warnings.
        let why = result.warnings.join("; ");
        bail!("{} ({why})", report.ingest_failures.join("; "));
    }
    let stage_failures = report
        .stage_failures()
        .into_iter()
        .map(|failure| format!("pipeline stage failed: {failure}"))
        .collect();
    let mut chunks = archon_docs::store::list_chunks_for_doc(db, &result.document_id)?;
    chunks.sort_by_key(|chunk| chunk.chunk_index);
    Ok(IngestSummary {
        document_id: result.document_id.clone(),
        was_new: result.was_new,
        warnings: result.warnings.clone(),
        stage_failures,
        chunks: chunks
            .into_iter()
            .take(MAX_CHUNKS_PER_ATTACHMENT)
            .map(|chunk| truncate_chars(&chunk.content, MAX_SNIPPET_CHARS))
            .collect(),
    })
}

fn append_chunks(prompt: &mut String, chunks: &[String]) {
    if chunks.is_empty() {
        prompt.push_str("- Extracted docs chunks: none available\n");
        return;
    }
    prompt.push_str("\nExtracted docs chunks:\n");
    for (idx, chunk) in chunks.iter().enumerate() {
        prompt.push_str(&format!("\n### Chunk {}\n{}\n", idx + 1, chunk));
    }
}

fn text_preview(mime_type: &str, bytes: &[u8]) -> Option<String> {
    let is_text = mime_type.starts_with("text/")
        || matches!(
            mime_type,
            "application/json" | "application/x-yaml" | "application/yaml"
        );
    is_text.then(|| truncate_chars(&String::from_utf8_lossy(bytes), MAX_SNIPPET_CHARS))
}

fn truncate_chars(value: &str, limit: usize) -> String {
    let mut out: String = value.chars().take(limit).collect();
    if value.chars().count() > limit {
        out.push_str("\n[truncated]\n");
    }
    out
}

fn safe_file_name(name: &str, mime_type: &str) -> String {
    let mut safe: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe.trim_matches('.').is_empty() {
        safe = "upload".into();
    }
    if Path::new(&safe).extension().is_none()
        && let Some(ext) = extension_for_mime(mime_type)
    {
        safe.push('.');
        safe.push_str(ext);
    }
    safe
}

fn extension_for_mime(mime_type: &str) -> Option<&'static str> {
    match mime_type {
        "text/plain" => Some("txt"),
        "text/markdown" => Some("md"),
        "application/pdf" => Some("pdf"),
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/tiff" => Some("tiff"),
        "application/json" => Some("json"),
        "application/x-yaml" | "application/yaml" => Some("yaml"),
        _ => None,
    }
}

fn upload_root() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("home directory unavailable")?
        .join(".archon")
        .join("web")
        .join("uploads"))
}

#[cfg(test)]
#[path = "web_chat_tests.rs"]
mod tests;
