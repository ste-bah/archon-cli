//! A hermetic environment for spawning the real `archon` binary in a smoke
//! test: a scratch home, a scratch configuration that selects the `local`
//! (OpenAI-compatible) provider, and an in-process stub on 127.0.0.1
//! that answers that protocol with one fixed, tool-free reply and records every
//! request it receives.
//!
//! Without this the spawned binary read the host user's configuration and
//! credentials and made a live provider call, in which the agent could take a
//! tool turn on the host.

use std::path::{Path, PathBuf};

use tokio::process::Command;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The only text the stub ever answers with.
pub const STUB_REPLY_TEXT: &str = "STUB_PROVIDER_REPLY_152";
/// The model name the scratch configuration asks for.
pub const STUB_MODEL: &str = "stub-model";
/// Chat requests land here.
pub const CHAT_PATH: &str = "/v1/chat/completions";
/// The local provider probes this for the context window.
pub const MODELS_PATH: &str = "/v1/models";

/// The stub's streamed chat reply: one text delta, a `stop` finish reason, a
/// usage chunk and `[DONE]`. It carries no `tool_calls`, so the agent has
/// nothing to execute.
pub fn stub_chat_sse() -> String {
    let created = 0;
    let chunks = [
        serde_json::json!({
            "id": "chatcmpl-stub", "object": "chat.completion.chunk", "created": created,
            "model": STUB_MODEL,
            "choices": [{"index": 0, "delta": {"role": "assistant", "content": STUB_REPLY_TEXT},
                         "finish_reason": null}]
        }),
        serde_json::json!({
            "id": "chatcmpl-stub", "object": "chat.completion.chunk", "created": created,
            "model": STUB_MODEL,
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]
        }),
        serde_json::json!({
            "id": "chatcmpl-stub", "object": "chat.completion.chunk", "created": created,
            "model": STUB_MODEL, "choices": [],
            "usage": {"prompt_tokens": 8, "completion_tokens": 4, "total_tokens": 12}
        }),
    ];
    let mut body = String::new();
    for chunk in chunks {
        body.push_str("data: ");
        body.push_str(&chunk.to_string());
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    body
}

/// One request the stub received.
#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub body: String,
}

/// The in-process provider stub.
pub struct StubProvider {
    server: MockServer,
}

impl StubProvider {
    pub async fn start() -> Self {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(CHAT_PATH))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw(stub_chat_sse(), "text/event-stream"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(MODELS_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "object": "list",
                "data": [{"id": STUB_MODEL, "object": "model", "max_model_len": 32768}]
            })))
            .mount(&server)
            .await;
        let stub = Self { server };
        assert!(
            stub.server.uri().starts_with("http://127.0.0.1:"),
            "the stub must listen on loopback only, got {}",
            stub.server.uri()
        );
        stub
    }

    /// The OpenAI-compatible base URL the scratch configuration points at.
    pub fn base_url(&self) -> String {
        format!("{}/v1", self.server.uri())
    }

    /// Every request received so far, in arrival order (unmatched ones too).
    pub async fn requests(&self) -> Vec<RecordedRequest> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|request| RecordedRequest {
                method: request.method.to_string(),
                path: request.url.path().to_string(),
                body: String::from_utf8_lossy(&request.body).into_owned(),
            })
            .collect()
    }
}

/// Scratch home, configuration, data and log directories for one spawn.
pub struct IsolatedHome {
    root: tempfile::TempDir,
}

impl IsolatedHome {
    /// Creates the directories and writes a user configuration that selects
    /// the `local` provider at `base_url`. Any Anthropic-protocol call would
    /// also be sent to `base_url`, where the stub records it as unmatched.
    pub fn new(base_url: &str) -> Self {
        let root = tempfile::tempdir().expect("create scratch root");
        let home = Self { root };
        for dir in [
            home.home(),
            home.config_dir(),
            home.data_dir(),
            home.log_dir(),
            home.work_dir(),
            home.tmp_dir(),
        ] {
            std::fs::create_dir_all(&dir).expect("create scratch dir");
        }
        let config = format!(
            r#"[api]
base_url = "{base_url}/messages"

[llm]
provider = "local"

[llm.local]
base_url = "{base_url}"
model = "{STUB_MODEL}"
timeout_secs = 20
pull_if_missing = false
"#
        );
        std::fs::write(home.config_dir().join("config.toml"), config)
            .expect("write scratch config");
        home
    }

    pub fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }
    fn xdg_config(&self) -> PathBuf {
        self.root.path().join("xdg-config")
    }
    pub fn config_dir(&self) -> PathBuf {
        self.xdg_config().join("archon")
    }
    fn xdg_data(&self) -> PathBuf {
        self.root.path().join("xdg-data")
    }
    pub fn data_dir(&self) -> PathBuf {
        self.xdg_data().join("archon")
    }
    pub fn log_dir(&self) -> PathBuf {
        self.root.path().join("logs")
    }
    /// The child's working directory: empty, so no project `.archon/` layer
    /// (configuration, hooks, agents) from the checkout is read.
    pub fn work_dir(&self) -> PathBuf {
        self.root.path().join("work")
    }
    fn tmp_dir(&self) -> PathBuf {
        self.root.path().join("tmp")
    }

    /// A command for `bin` with the parent environment cleared and only an
    /// explicit allow-list set: no inherited provider keys, tokens, base URLs,
    /// proxies or `ARCHON_*` settings reach the child.
    pub fn command(&self, bin: &Path) -> Command {
        let mut cmd = Command::new(bin);
        cmd.env_clear().current_dir(self.work_dir());
        // Inherited by name only, and only what a process needs to start:
        // PATH for any helper it looks up, and on Windows the system
        // directories without which sockets and DLL loading fail.
        for name in [
            "PATH",
            "SystemRoot",
            "SYSTEMROOT",
            "windir",
            "PATHEXT",
            "ComSpec",
        ] {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        let home = self.home();
        cmd.env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", self.xdg_config())
            .env("XDG_DATA_HOME", self.xdg_data())
            .env("XDG_CACHE_HOME", self.root.path().join("xdg-cache"))
            .env("XDG_STATE_HOME", self.root.path().join("xdg-state"))
            .env("APPDATA", self.xdg_config())
            .env("LOCALAPPDATA", self.xdg_data())
            .env("TMPDIR", self.tmp_dir())
            .env("TEMP", self.tmp_dir())
            .env("TMP", self.tmp_dir())
            // `dirs` reads the known-folder API on Windows, not the variables
            // above; these overrides are the binary's own redirections.
            .env("ARCHON_CONFIG_DIR", self.config_dir())
            .env("ARCHON_DATA_DIR", self.data_dir())
            .env("ARCHON_LOG_DIR", self.log_dir())
            .env(
                "ARCHON_CREDENTIALS_FILE",
                home.join(".archon").join(".credentials.json"),
            )
            .env(
                "ARCHON_CODEX_AUTH_FILE",
                home.join(".codex").join("auth.json"),
            )
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env("no_proxy", "127.0.0.1,localhost");
        cmd
    }
}
