# Configuration

archon-cli reads layered TOML config from (lowest to highest precedence — later layers override earlier):

1. `~/.config/archon/config.toml` — **user** layer (global, all projects)
2. `<workdir>/.archon/config.toml` — **project** layer (committed to repo)
3. `<workdir>/.archon/config.local.toml` — **local** layer (gitignored, secrets)
4. `<workdir>/.archon/worktrees/<name>.toml` — **worktree** layer (per-git-worktree)
5. `--settings <PATH>` — **CLI overlay**
6. Environment variables (see [env-vars](env-vars.md))
7. CLI flags (see [cli-flags](cli-flags.md))

**Folder approval is an exception to layer precedence.** Only your user policy
at `~/.archon/policy.toml` can persist approvals. Project and local configuration
cannot grant trust. Until approved, their API and provider connection overrides
are ignored. See [folder approval](../policy.md#folder-approval).

On first run archon generates a commented config file at `~/.config/archon/config.toml` with all defaults. The repo also ships:
- `config.toml` at archon-cli repo root — example/template (copy to one of the layers above to activate)
- `.archon/config.toml` — project config that ships with the repo

This page explains every section. Each table tells you **what** the field does, **how** it affects behavior, and **why** you might change it.

## Table of contents

- [`[api]`](#api) — Anthropic API + model defaults
- [`[llm]`](#llm) — provider routing
- [`[models.anthropic]`](#modelsanthropic) — Anthropic model aliases
- [`[models.openai-codex]`](#modelsopenai-codex) — Codex model aliases
- [`[providers.openai-codex]`](#providersopenai-codex) — Codex OAuth spoof manifest controls
- [`[identity]`](#identity) — Claude Code spoofing
- [`output_style`](#output_style) — active output style (top-level key)
- [`[personality]`](#personality) — agent personality profile
- [`[consciousness]`](#consciousness) — inner voice and rule engine
- [`[tools]`](#tools) — tool execution defaults
- [Subagent turn limits](#subagent-turn-limits) — operator-only subagent turn caps
- [`[filesystem]`](#filesystem) — read-before-write policy
- [`[permissions]`](#permissions) — tool gating
- [`[sandbox]`](#sandbox) — Bash isolation backends
- [`[context]`](#context) — compaction and prompt cache
- [`[memory]`](#memory) — memory graph backbone
- [`[memory.garden]`](#memorygarden) — background consolidation
- [`[memory.auto_capture]`](#memoryauto_capture) — regex memory detection
- [`[memory.auto_extraction]`](#memoryauto_extraction) — LLM fact extraction
- [`[learning.*]`](#learning) — 8 learning subsystems
- [`[learning.agent_evolution]`](#learningagent_evolution) — governed profile overlay activation
- [`[learning.gnn]`](#learninggnn) — GNN model
- [`[learning.gnn.training]`](#learninggnntraining) — GNN training hyperparams
- [`[learning.gnn.auto_trainer]`](#learninggnnauto_trainer) — background retraining
- [`[learning.world_model]`](#learningworld_model) — local trace world model
- [`[learning.reasoning_quality]`](#learningreasoning_quality) — visible claim/evidence events
- [`[learning.session_briefing]`](#learningsession_briefing) — proactive session-start briefing
- [`[learning.reflexion]`](#learningreflexion) — N-attempt retry
- [`[cost]`](#cost) — spending guardrails
- [`[logging]`](#logging) — log rotation
- [`[session]`](#session) — session persistence
- [`[checkpoint]`](#checkpoint) — file snapshots
- [`[code_index]`](#code_index) — repository code index
- [`[tui]`](#tui) — terminal UI
- [`[update]`](#update) — self-update channel
- [`[remote]` / `[remote.ssh]`](#remote) — SSH remote agent
- [`[ws_remote]`](#ws_remote) — WebSocket server
- [`[orchestrator]`](#orchestrator) — multi-agent teams
- [`[topology]`](#topology-guardrail-admission) — guardrail admission
- [`[voice]`](#voice) — speech-to-text
- [`[web]`](#web) — browser UI
- [Workspace policy](#workspace-policy) — VLM, retrieval, game-theory, learning gates
- [Authentication & secrets](#authentication--secrets)
- [Local LLMs and proxies](#local-llms-and-proxies)
- [Recipes](#recipes)

---

## `[api]`

Anthropic API model and HTTP behavior.

```toml
[api]
default_model = "claude-sonnet-4-6"
thinking_budget = 16384
default_effort = "high"
max_retries = 3
# base_url = "http://localhost:4000/v1/messages"
# base_url = "https://api.deepseek.com/anthropic"
```

| Field | Default | What / Why |
|---|---|---|
| `default_model` | `"claude-sonnet-4-6"` | Model used for the main agent. Options: `claude-haiku-4-5-20251001` (fast/cheap), `claude-sonnet-4-6` (balanced), `claude-opus-4-8` (highest quality). Earlier Opus IDs such as `claude-opus-4-7` remain valid as literal pins. Anthropic-compatible providers can use their own model IDs such as `deepseek-v4-pro[1m]`. Override per-session with `--model <NAME>` or `/model` slash command. |
| `thinking_budget` | `16384` | Max tokens of "extended thinking" the model can use per turn. `0` disables extended thinking. Higher = more thorough reasoning but slower + costs more. Sonnet 4.6 and Opus 4.8 use adaptive thinking; Haiku ignores this. |
| `default_effort` | `"high"` | Reasoning effort: `"low"`, `"medium"`, `"high"`. Maps to thinking budget tiers. `low` is best for quick lookups, `high` for code generation. Override with `--effort` or `/effort`. |
| `max_retries` | `3` | HTTP retry attempts on transient failures (5xx, network errors). Each retry uses exponential backoff. Set higher for unreliable networks; never set 0 (rate-limit hiccups become hard failures). |
| `base_url` | unset | Override API endpoint or base URL. Values ending in `/messages` are used as-is; base URLs such as `https://api.deepseek.com/anthropic` are expanded to `/v1/messages`. See [Local LLMs and proxies](#local-llms-and-proxies). |

---

## `[llm]`

Provider routing and per-provider settings.

```toml
[llm]
provider = "anthropic"
# provider = "openai-codex" - Codex OAuth provider
# [llm.openai]   - alternative LLM provider for chat
# [llm.bedrock]  - AWS Bedrock
# [llm.vertex]   - GCP Vertex
# [llm.local]    - local model server
```

| Field | Default | What / Why |
|---|---|---|
| `provider` | `"anthropic"` | Active LLM provider. Use `"openai-codex"` for ChatGPT subscription OAuth, `"openai"` for API-key OpenAI routing, or the other listed providers for Bedrock, Vertex, local servers, and OpenAI-compatible IDs such as `"deepseek"`. Anthropic is the default because archon-cli uses Claude features heavily. |

Sub-tables `[llm.openai]`, `[llm.bedrock]`, `[llm.vertex]`, `[llm.local]` configure each provider. Most users only need `[llm.openai]` if using OpenAI as primary or for embeddings — see [env-vars](env-vars.md#resolution-order-for-openai-key).

`archon self retrospective <session-id> --analyzer hybrid|llm` uses the same
active provider through the shared `LlmProvider` path. There is deliberately no
separate `[self_calibration]` provider block: switch retrospectives between
Anthropic, Codex OAuth, OpenAI-compatible, or local providers by changing
`[llm].provider` and the matching provider credentials.

---

## `[models.anthropic]`

Anthropic model aliases used by chat defaults, interactive sessions,
subagents, and provider-neutral agent definitions. Agents should prefer
semantic aliases such as `opus`, `sonnet`, and `haiku`; Archon resolves them
through this table at runtime.

```toml
[models.anthropic]
opus = "claude-opus-4-8"
sonnet = "claude-sonnet-4-6"
haiku = "claude-haiku-4-5-20251001"
```

| Field | Default | What / Why |
|---|---|---|
| `opus` | `"claude-opus-4-8"` | Highest-quality Anthropic tier. Use this for heavyweight research, code audit, long-running subagents, and final synthesis. Older Opus IDs such as `claude-opus-4-7` and `claude-opus-4-6` remain accepted as literal pins. |
| `sonnet` | `"claude-sonnet-4-6"` | Balanced Anthropic tier for general work, normal chat, and most subagents. |
| `haiku` | `"claude-haiku-4-5-20251001"` | Fast/cheap Anthropic tier for lightweight decomposition, routing, and extraction. |

`/model opus` resolves through this table in Anthropic sessions. Literal model
IDs such as `/model claude-opus-4-8` also validate directly.

---

## `[models.openai-codex]`

Codex model aliases used by chat defaults, interactive sessions, subagents, and
provider-neutral agentic surfaces.

```toml
[models.openai-codex]
default = "gpt-5.5"
codex = "gpt-5.3-codex"
mini = "gpt-5.4-mini"
```

| Field | Default | What / Why |
|---|---|---|
| `default` | `"gpt-5.5"` | Frontier/default Codex model alias. Used for normal Codex chat defaults and for inherited Sonnet/Opus-tier session defaults. |
| `codex` | `"gpt-5.3-codex"` | Codex-specific engineering model alias for surfaces that explicitly request the Codex-specialized tier. |
| `mini` | `"gpt-5.4-mini"` | Fast/efficient Codex model alias. Used when a Codex session inherits a Haiku-tier default. |

When `[llm].provider = "openai-codex"` and `[api].default_model` is still a
Claude-shaped model id, Archon intentionally normalizes that inherited default
before sessions and subagents see it. Sonnet/Opus-tier inherited defaults map to
`[models.openai-codex].default`; Haiku-tier inherited defaults map to
`[models.openai-codex].mini`. If `[api].default_model` is already a concrete
Codex model id, Archon preserves it. This table is separate from
`[providers.openai-codex].app_server_model_catalog`, which is only the fallback
model-discovery list for Codex app-server runtime startup.

---

## `[providers.openai-codex]`

Codex provider compatibility settings for ChatGPT subscription OAuth.

```toml
[providers.openai-codex]
enabled = true
runtime = "direct"
direct_fallback = false
app_server_transport = "websocket"
app_server_url = ""
app_server_command = "codex"
app_server_args = ["app-server"]
app_server_discovery_timeout_ms = 2500
app_server_model_catalog = ["gpt-5.5", "gpt-5.4"]

[providers.openai-codex.spoof]
# originator  = "openclaw"
# user_agent  = "openclaw/2026.5.1-beta.2"
# client_id   = "app_..."
# openai_beta = "responses=experimental"

[providers.openai-codex.spoof.extra_headers]
# "x-codex-version" = "0.34.1"

[providers.openai-codex.manifest]
# fetch_url   = "https://raw.githubusercontent.com/ste-bah/archon-cli/main/crates/archon-llm/resources/codex-compat.json"
# ttl_seconds = 21600
# cache_dir   = "~/.archon/cache/codex-compat"
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Master switch for resolving Codex OAuth credentials and spoof metadata. `ARCHON_CODEX_DISABLED=1` disables it at runtime. |
| `runtime` | `"direct"` | Codex runtime strategy. `"direct"` preserves Archon's current direct backend. `"auto"` selects app-server when configured and can fall back to direct only when `direct_fallback=true`. `"app_server"` requires a configured JSON-RPC app-server transport. |
| `direct_fallback` | `false` | Explicit policy switch for auto-mode app-server to direct fallback. Keeping this false prevents silent strategy changes. |
| `app_server_transport` | `"websocket"` | Codex app-server transport target. `"websocket"` uses `app_server_url`; `"stdio"` uses `app_server_command` and `app_server_args`. Both are JSON-RPC transports. |
| `app_server_url` | unset | Optional Codex app-server WebSocket endpoint. `ARCHON_CODEX_APP_SERVER_URL` overrides this value for local diagnostics. `ws`, `wss`, `http`, and `https` are accepted for compatibility; endpoint paths and query strings are redacted in status and persisted snapshots. |
| `app_server_command` | `"codex"` | Command used when `app_server_transport = "stdio"`. Status redacts this to the executable basename. |
| `app_server_args` | `["app-server"]` | Arguments used when spawning stdio app-server transport. Arguments are counted but not persisted verbatim in status snapshots. |
| `app_server_discovery_timeout_ms` | `2500` | App-server JSON-RPC request and idle timeout budget for discovery/startup/status decisions. |
| `app_server_model_catalog` | `["gpt-5.5", "gpt-5.4"]` | Fallback Codex app-server model catalog used when live model discovery is unavailable. |
| `spoof.originator` | bundled manifest | Product originator header used by the Codex compatibility layer. Leave unset unless a known-good manifest update requires an override. |
| `spoof.user_agent` | bundled manifest | User agent used for Codex requests. Archon rejects `ChatGPT-*`, `ChatGPT/`, `OpenAI-*`, and `OpenAI/` values to avoid impersonating OpenAI products. |
| `spoof.client_id` | bundled manifest | OAuth client id. Override only for diagnostics or when the manifest is stale. |
| `spoof.openai_beta` | bundled manifest | Optional `OpenAI-Beta` header value for the Codex responses endpoint. |
| `spoof.extra_headers` | `{}` | Additional compatibility headers. Never put secrets here. |
| `manifest.fetch_url` | bundled GitHub raw URL | Optional remote manifest source for refreshed spoof metadata. |
| `manifest.ttl_seconds` | `21600` | How long fetched manifest metadata is cached. |
| `manifest.cache_dir` | `~/.archon/cache/codex-compat` | Cache directory for fetched manifests. |

Set `[llm].provider = "openai-codex"` to use Codex across chat, TUI, subagents, pipelines, and game-theory runs. Credentials are stored by `archon auth login --provider openai-codex`.

---

## `[identity]`

Claude Code spoofing — what HTTP headers and identity fields archon-cli sends to Anthropic.

```toml
[identity]
mode = "spoof"
spoof_version = "2.1.89"
anti_distillation = false
```

| Field | Default | What / Why |
|---|---|---|
| `mode` | `"spoof"` | `"spoof"` mimics Claude Code (User-Agent, billing header, beta headers, system-prompt prelude). `"clean"` identifies as archon-cli. Spoof mode lets archon-cli use Claude.ai subscriptions transparently because Anthropic's billing keys off the spoofed identity. Switch to `"clean"` if you're on a non-Claude proxy that doesn't care or breaks on spoof headers. |
| `spoof_version` | `"2.1.89"` | Fallback version reported in the billing header when no Claude Code is detected on disk. archon-cli first tries to read the installed Claude Code version from `package.json`; this is the fallback. Bump this when Anthropic deprecates the previous spoof version (rare). |
| `anti_distillation` | `false` | Inject an anti-distillation field. Default off because most use cases don't need it. Turn on if you're concerned about training-data leakage in your prompts. |

See [Identity & spoofing](../integrations/identity-spoofing.md) for the full spoof layer list.

---

## `[personality]`

Agent personality injected into the system prompt.

```toml
[personality]
name = "Archon"
type = "INTJ"
enneagram = "4w5"
traits = ["strategic", "direct", "truth-over-comfort"]
communication_style = "terse"
```

| Field | What / Why |
|---|---|
| `name` | Shown in TUI header and self-references. |
| `type` | MBTI four-letter code. Auto-selects matching theme (`intj` → cold cyan / midnight blue palette). 16 valid types — see [TUI customization](../operations/tui-customization.md#mbti-themes). |
| `enneagram` | Enneagram type with optional wing (`4w5`). Cosmetic; flavors the personality prompt. |
| `traits` | Free-form trait list injected into system prompt. The model adopts these as voice characteristics. |
| `communication_style` | One of: `"terse"`, `"detailed"`, `"casual"`, `"formal"`. Controls verbosity of responses. |

---

## `[consciousness]`

Background "inner voice", behavioral rules engine, and personality persistence.

```toml
[consciousness]
inner_voice = true
energy_decay_rate = 0.98
energy_regen_rate = 0.005
energy_floor = 0.1
persist_personality = true
personality_history_limit = 50
initial_rules = [
    "Always ask before modifying files",
    "Explain reasoning before acting",
]
```

| Field | Default | What / Why |
|---|---|---|
| `inner_voice` | `true` | Run a brief background monologue before generating each response. Improves response coherence at the cost of a small extra token use per turn. Disable for cheapest/fastest operation. |
| `energy_decay_rate` | `0.98` | Per-turn energy multiplier. `0.98` means roughly 2% decay per turn. Lower values fade faster. |
| `energy_regen_rate` | `0.005` | Energy recovered after successful tool use. |
| `energy_floor` | `0.1` | Minimum active-session energy so long sessions do not collapse into a meaningless near-zero plateau. |
| `persist_personality` | `true` | Save inner-voice + rule scores across sessions. Without this, every session starts cold. |
| `personality_history_limit` | `50` | Max snapshots retained for trend tracking. After 50, oldest is rotated out. |
| `initial_rules` | (3 starter rules) | Behavioral rules injected into the system prompt's `<rules>` block. Edit these to bake in project-specific guardrails. |

Combine with `[memory]` for persistent self-correction memory.

---

## `[tools]`

Tool execution defaults.

```toml
[tools]
bash_timeout = 3600
bash_timeout_floor = 1800
bash_max_output = 102400
max_concurrency = 4
```

| Field | Default | What / Why |
|---|---|---|
| `bash_timeout` | `3600` (seconds, 1h) | Ceiling on how long a `Bash` invocation may run. Requests above it are clamped down. |
| `bash_timeout_floor` | `1800` (seconds, 30m) | Floor below which the model's own `timeout` argument is ignored. Clamped to `bash_timeout` when larger, so a deliberately short ceiling still wins. |
| `bash_max_output` | `102400` (bytes, ~100KB) | Maximum combined bytes of stdout and stderr captured per Bash call. Output beyond this is truncated. Raise if you're parsing large logs; lower to keep token spend down. |
| `max_concurrency` | `4` | Maximum concurrent tool invocations the parent agent runs in parallel via `join_all`. Higher = faster multi-tool turns, more memory pressure. WSL2 tolerates 2-4; native machines can go higher. |

### Why there is a floor

The `timeout` argument on the Bash tool is chosen by the model, and it used to be
honoured downwards without limit — `requested.min(configured)`. A model has no
way to know how long a cold build of a large Rust workspace takes, so a guessed
two minutes silently overrode a `bash_timeout` of an hour, or of 24 hours. The
failure surfaced as an ordinary timeout, giving no sign that the limit had been
picked by the model rather than by configuration.

The floor makes that argument a request within a range. The model can still
shorten a command, but only to `bash_timeout_floor`, and it can still extend one,
but only to `bash_timeout`.

---

## `[tools.cargo]`

Resource limits applied to `cargo` commands the agent runs. Each field maps to
one environment variable, and each is applied only as a default — an explicit
value already in the environment is left alone.

```toml
[tools.cargo]
build_jobs = 0
incremental = false
resource_class = "constrained"
```

| Field | Default | What / Why |
|---|---|---|
| `build_jobs` | `0` (auto) | `CARGO_BUILD_JOBS`. `0` derives from the host: half the logical cores, minimum 1. |
| `incremental` | `false` | `CARGO_INCREMENTAL`, applied to every command rather than only ones naming `cargo`, so indirect invocations through `make` or a shell script are covered. Off because agent builds are mostly cold, where incremental costs disk and time without paying it back. |
| `resource_class` | `"constrained"` | `ARCHON_WORKFLOW_RESOURCE_CLASS`, an advisory label a command can read to tell how much of the machine it is entitled to. |

`build_jobs` was previously a hardcoded `1` — a single-core build on every host,
regardless of size. The intent was to stop parallel agents thrashing one machine,
but agents are already serialised on the target directory, so in practice one
build has the box to itself and was being held to one core for no benefit.

Auto is *half* the cores rather than all of them because memory, not CPU, is what
breaks these builds: this workspace links `aws-lc-sys`, `wasmtime` and `ort`, and
concurrent `rustc` processes on those peak at gigabytes each. As a rough guide,
allow ~2 GB of RAM per job — 8 on a 32 GB host, 5 on a 16 GB one. Set it
explicitly when the machine has memory to spare.

### Subagent Turn Limits

`max_turns` is not exposed to the model via the `Agent` / `TaskCreate` tool schemas. Subagents default to `DEFAULT_MAX_TURNS = 100_000`, which is effectively unlimited for normal work. Operators can still set a cap explicitly per custom agent in `meta.json`, through built-in definitions such as the bounded `fork` agent, or with the CLI `--max-turns` flag in headless mode. The LLM cannot bound a subagent by adding `max_turns` to its own tool input.

---

## `[filesystem]`

Whether a write has to be backed by a read.

```toml
[filesystem]
read_before_edit = "block"
```

| Field | Default | What / Why |
|---|---|---|
| `read_before_edit` | `"block"` | `"block"` refuses the write and says why, naming the file. `"warn"` allows it and logs the reason. `"off"` does nothing, restoring the behaviour before this policy existed. |

### What is checked

`Read`, `Grep` and `NotebookRead` record what they showed the agent. `Edit`,
`Write` and `NotebookEdit` are checked against that record. A write is refused
when the agent has not read the file in this session, or when the file changed
on disk since it did.

`Bash` is deliberately not checked. A shell command can write anywhere and names
no path, so demanding a prior read of something it never mentions would refuse
work it cannot describe. Which means the policy is a guard against a specific
mistake — an agent editing a file it is only guessing the contents of — and not
a general write lock.

`Grep` records only single-file paths. A directory-wide search shows matching
lines, not a file, and treating it as a read would let a grep across the repo
license writes to everything in it.

### Why per agent, and why not persisted

Observations are recorded per agent, not per session. A parent's read is not
evidence for a subagent that never opened the file — the subagent has a
different context and has not seen those bytes. They are discarded when the
session ends rather than written to disk: a read from yesterday says nothing
about what the file contains now.

Freshness is tracked by size and modification time, not content hashing. That
is cheap enough to run on every tool call and catches the case that matters — a
file that changed between the read and the write.

The record is released on a lifecycle boundary and is deliberately **not** an
LRU or any other bounded cache. Under the `"block"` default, dropping an
observation turns a fresh verdict into "you have not read this file" and refuses
a write the agent had every right to make — and *which* write gets refused would
depend on how many other files happened to be in the map. See
[the decision record](../decisions/rejected/2026-08-22-bounded-lru-for-the-observation-registry.md),
and [its sibling](../decisions/rejected/2026-08-22-wire-forget-session-at-finish-session.md)
for which release seams do and do not cover long-lived processes.

### When to turn it off

`"off"` is a genuine no-op, not a check whose answer is ignored. Turn it down to
`"warn"` if you have an agent that legitimately writes files it has never read
(a generator, a formatter driving `Write` over a whole tree) and you want the
reasons in the log without the refusals. Note that this is a behaviour change
from before v1.9.3, where no such check existed: an agent that used to write
blind will now be refused.


---

## `[permissions]`

Tool gating policy. See [Permissions reference](permissions.md) for full details.

Plan Mode blocks working-tree mutations by default while retaining explicit process-state controls: `TaskCreate`, `TaskUpdate`, and `Agent`. Agent model/tool actions remain subject to Plan Mode and preflight boundaries.

```toml
[permissions]
mode = "default"
allow_paths = ["/home/user/project"]
deny_paths = ["/etc", "/.ssh"]

[[permissions.always_allow]]
tool = "Bash"
pattern = "git status"

[[permissions.always_deny]]
tool = "Bash"
pattern = "rm -rf"

[[permissions.always_ask]]
tool = "Bash"
pattern = "git push"
```

| Field | What / Why |
|---|---|
| `mode` | One of 6 canonical modes: `default` (prompt for risky), `acceptEdits` (auto-allow file edits), `plan` (blocks working-tree mutations by default while retaining explicit process-state controls: `TaskCreate`, `TaskUpdate`, and `Agent`; Agent model/tool actions remain subject to Plan Mode and preflight boundaries), `auto` (heuristic), `dontAsk` (allow except deny rules), `bypassPermissions` (skip most prompts). Legacy aliases: `ask` -> `default`, `yolo` -> `bypassPermissions`. |
| `always_allow` | Array of `{ tool, pattern }` tables auto-approved regardless of mode. Patterns are prefix/glob-style matchers. |
| `always_deny` | Array of `{ tool, pattern }` tables always denied, even in permissive modes. Use for hard guards (`rm -rf`, secrets paths, etc.). |
| `always_ask` | Array of `{ tool, pattern }` tables that force a prompt even in auto/dontAsk modes. Useful for operations you want eyes on. |
| `allow_paths` | Restrict file tools to these paths. Empty list = no restriction. |
| `deny_paths` | Block file tools from these paths. Takes precedence over `allow_paths`. |

Rule precedence: `always_deny` > `always_ask` > `always_allow` > mode default.

---

## `[sandbox]`

Bash execution isolation. The default is host execution with permission
preflight only. Set a real backend plus its matching `enabled = true` section to
route Bash through Docker, SSH, or OpenShell.

Host runtime dependencies stay outside `config.toml`. Install optional Docker
and OpenShell tooling with `scripts/install-system-deps.sh --with-docker`,
`--with-openshell`, or `--with-sandbox`, then use
`archon sandbox doctor --backend <name>` before enabling a backend.

```toml
[sandbox]
backend = "disabled"       # "disabled" | "logical" | "docker" | "ssh" | "openshell"
mode = "risky"             # "risky" | "shell" route shell only; "all" is strict
# scope = "session"        # "session" | "turn" | "tool" — how long one sandbox lives
workspace_access = "ro"    # "ro" | "rw" | "scratch"

[sandbox.docker]
enabled = false
binary = "docker"
image = "ubuntu:24.04"
network = "disabled"       # "disabled" | "limited" | "enabled"
memory_limit = "2g"
cpu_limit = "2"
writable_paths = []
env_allowlist = []
privileged = false
mount_docker_socket = false
mount_home = false

[sandbox.ssh]
enabled = false
binary = "ssh"
# host = "sandbox.example"
# user = "archon"
port = 22
# key_file = "~/.ssh/id_ed25519"
workspace_mode = "remote"  # "remote" | "mirror"
# remote_workdir = "/srv/archon/workspace"
host_key_checking = true
host_shell_fallback = false

[sandbox.openshell]
enabled = false
binary = "openshell"
workspace_mode = "upload"  # "upload" | "remote" | "mirror"
gateway = "openshell"
# remote_workdir = "/sandbox"
# policy = "locked-down"
providers = []
gpu = false
provider_injection = false
host_shell_fallback = false
```

| Field | Default | What / Why |
|---|---|---|
| `backend` | `"disabled"` | Selects the sandbox route for Bash. `logical` is a policy gate only; `docker`, `ssh`, and `openshell` are real isolation backends when their section is enabled. |
| `mode` | `"risky"` | Chooses how broadly a real backend applies. `risky` and `shell` route Bash/Shell through Docker/SSH/OpenShell while normal host-side tools such as `Write`, `Edit`, and `WebFetch` continue through permission preflight. `all` is strict and blocks unsupported host-side mutation, network, and agent-spawn tools. |
| `scope` | `"session"` | How long one sandbox lives. Under `docker`, `session` and `turn` hold a container open and re-enter it with `docker exec`, so build caches outside the workspace (`~/.cargo`, `~/.npm`, apt) survive between commands; `tool` builds and destroys one per command. Keyed by working directory too, so a worktree-isolated subagent never shares a sandbox with its parent. Note that consolidating containers consolidates their memory and pid limits: a same-directory fan-out that fitted under `tool` may need a larger `memory_limit`. `ssh`'s world is durable under every scope. `openshell` supports only `"tool"`: writing another value fails config load, while leaving the key out falls back to `"tool"` with a warning. See [Sandboxing](../security/sandboxing.md#how-long-a-sandbox-lives). |
| `sandbox.docker.container_max_age_secs` | `14400` | Hard upper bound on a held container's life, enforced by the container's own PID 1 rather than a host-side timer, so it holds even if Archon is killed and never restarted. Must exceed any Bash timeout; values under 60 are rejected. |
| `workspace_access` | `"ro"` | Workspace mount policy. `rw` allows writes; `scratch` keeps the workspace read-only and provides ephemeral scratch space where supported. |
| `sandbox.docker.*` | see template | Docker binary/image, resource limits, network mode, writable paths, and mount hardening. Docker socket, home mount, and privileged mode default to off. |
| `sandbox.ssh.*` | see template | Remote SSH execution target. Remote mode requires `remote_workdir`; mirror mode assumes the same workspace path exists remotely. Host shell fallback is off. |
| `sandbox.openshell.*` | see template | OpenShell execution target. Provider injection and host shell fallback stay off by default so Claude Code spoofing and provider credentials remain host-side. |

See [Sandboxing](../security/sandboxing.md), [Docker sandbox](../security/docker-sandbox.md), [SSH sandbox](../security/ssh-sandbox.md), [OpenShell sandbox](../security/openshell-sandbox.md), and [Tool preflight](../security/tool-preflight.md).

---

## `[context]`

Context-window management.

```toml
[context]
compact_threshold = 0.8
preflight_safety_margin = 0.05
output_reserve_tokens = 8192
preserve_recent_turns = 3
manual_compact_force_strategy = "micro"
rate_limit_pressure_tokens = 120000
rate_limit_pressure_body_bytes = 320000
large_request_retry_body_bytes = 320000
prompt_cache = true
prompt_cache_mode = "explicit"
prompt_cache_ttl = "5m"
prompt_cache_conversation = false
# Optional model override while the agent is in Plan Mode.
# plan_model = "claude-sonnet-4-6"
# Approval policy without an interactive AskUser channel: "approve" (default) or "reject".
noninteractive_plan_approval = "approve"
```

| Field | Default | What / Why |
|---|---|---|
| `compact_threshold` | `0.8` | Trigger automatic compaction when context fill ratio crosses 80%. Lower = compact earlier (loses old detail sooner but stays responsive); higher = keep raw turns longer (more cost, smaller context budget for new turns). |
| `preflight_safety_margin` | `0.05` | Starts proactive compaction before the exact threshold to absorb estimator/provider tokenizer drift. |
| `context_window_override` | unset | Emergency per-session context-window override. Prefer `context.toml` for provider/model facts. |
| `output_reserve_tokens` | `8192` | Reserved headroom for the next assistant response; prompt budgeting subtracts this before applying the threshold. |
| `preserve_recent_turns` | `3` | Always keep the last N turns verbatim across compaction. Keeps the immediate working context intact while older turns get summarized. |
| `manual_compact_force_strategy` | `"micro"` | Strategy used by `/compact force` when the session is below the normal threshold. Bare `/compact` remains thresholded and behaves like `/compact auto`. |
| `rate_limit_pressure_tokens` | `120000` | Proactive trigger for very large per-request token pressure. This protects responsiveness even when the model advertises a very large context window. |
| `rate_limit_pressure_body_bytes` | `320000` | Proactive trigger for serialized request-body pressure. Set above normal first-turn overhead, but below giant retained tool-output sessions. |
| `large_request_retry_body_bytes` | `320000` | Requests at or above this serialized-body size do not blindly repeat identical provider 429 retries; Archon first tries one scoped compaction where supported. |
| `prompt_cache` | `true` | Set Anthropic's `cache_control` flag on static blocks (system prompt, tool catalog, memory briefing). Cache hits are billed at a fraction of input cost; reduces session cost dramatically over long conversations. Disable only if you're hitting cache-correctness bugs. |
| `prompt_cache_mode` | `"explicit"` | `"explicit"` uses cache breakpoints on stable prompt blocks; `"automatic"` strips explicit hints; `"hybrid"` keeps explicit hints and leaves room for provider-specific automatic caching where supported. |
| `prompt_cache_ttl` | `"5m"` | Cache lifetime hint for providers that support TTLs. Set `"1h"` only when you accept the higher cache-write cost. |
| `prompt_cache_conversation` | `false` | Reserved for provider-supported conversation caching. Unsupported providers ignore Anthropic cache hints. |
| `plan_model` | unset | Optional model override used only while the agent is in Plan Mode. When unset, Plan Mode uses the active session model; normal execution returns to that session model after approval. |
| `noninteractive_plan_approval` | `"approve"` | Approval policy when no interactive AskUser channel is available. `"reject"` fails closed; any other value, including the default, approves. |

Model context-window limits live in a separate catalog, not in provider code.
Archon ships a bundled `context.toml` for Claude, Codex auth, and common
OpenAI defaults, then overlays these optional files in order. Later files win:

```text
~/.config/archon/context.toml
~/.archon/context.toml
<workspace>/.archon/context.toml
<workspace>/.archon/context.local.toml
```

This file is intentionally separate from `config.toml` because model limits are
provider/model facts, not session preferences. Use it for third-party routers,
local models, private deployments, or temporary corrections while upstream
model limits change.

Each entry is grouped by provider and model id:

```toml
[providers.openai-codex.models."gpt-5.5"]
context_window = 1_050_000
runtime_context_budget = 272_000
max_output_tokens = 128_000
source = "operator"
```

For Codex/OpenAI subscription routes, `context_window` is the native model
window while `runtime_context_budget` is the safer request-pressure budget used
for compaction and status. Local, OpenAI-compatible, and third-party providers
can omit `runtime_context_budget` when the native window is also the safe
runtime budget.

Example override for a local or third-party model:

```toml
[providers.local.models."qwen3-custom"]
context_window = 131_072
max_output_tokens = 16_384
source = "operator"
```

Conditional variants can raise the limit only when a provider identity or beta
header is active. Paid-plan Claude Sonnet 4.6 and Opus 4.8 base entries are
1M-token entries; Claude Code identity variants are kept explicit too:

```toml
[providers.anthropic.models."claude-opus-4-8"]
context_window = 1_000_000
max_output_tokens = 128_000

[providers.anthropic.models."claude-opus-4-8".variants.claude_code]
context_window = 1_000_000
max_output_tokens = 128_000
requires_identity = "spoof"
```

Unknown models resolve through the `fallback` source to an unknown limit, shown in the TUI as `ctx used/?`.
Archon skips proactive threshold compaction when the limit is unknown, but still
reacts to provider context-window errors.

Use `[context].max_tokens` only as an emergency per-session override; prefer
`context.toml` when the limit belongs to a provider/model.

Resolution precedence is: `context_window_override`, user/project
`context.toml`, bundled catalog, provider metadata, then unknown fallback. The
TUI and `/context` command show the active source label.

---

## `[memory]`

Memory graph backbone (CozoDB).

```toml
[memory]
enabled = true
embedding_provider = "auto"
hybrid_alpha = 0.3
# db_path = "/custom/path/memory.db"
# embedding_base_url = "http://127.0.0.1:1234/v1"
# embedding_model = "text-embedding-qwen3-embedding-0.6b"
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Master switch for the memory graph. Disable for ephemeral / stateless sessions. |
| `db_path` | unset | Override CozoDB file path. Default: `~/.local/share/archon/memory.db`. Use to share a memory graph across multiple archon-cli installations or to keep memory on faster storage. |
| `embedding_provider` | `"auto"` | `"auto"` uses OpenAI if `OPENAI_API_KEY` (or `ARCHON_MEMORY_OPENAIKEY`) is set, else falls back to local fastembed. `"local"` forces local (768-dim BGE-base-en-v1.5, no network). `"openai"` forces OpenAI-compatible embeddings (1536-dim `text-embedding-3-small` by default, requires API key). Docs semantic indexing follows this setting unless `ARCHON_DOCS_EMBEDDING_PROVIDER` overrides it. |
| `embedding_base_url` | unset | API root for the `openai` provider, e.g. a local OpenAI-compatible proxy (`http://127.0.0.1:1234/v1`). Unset = the real OpenAI API. `ARCHON_MEMORY_EMBEDDING_BASE_URL` (then `OPENAI_BASE_URL`) takes precedence over this value. |
| `embedding_model` | unset | Model name sent to the `openai` provider. Unset = `text-embedding-3-small`. `ARCHON_MEMORY_EMBEDDING_MODEL` takes precedence. Change it (or the base URL) and semantic search silently degrades until you run `archon memory reindex --all` — old vectors come from the old model. |
| `hybrid_alpha` | `0.3` | Hybrid search blend: `0.0` = pure vector, `1.0` = pure keyword (BM25). `0.3` = 70% vector / 30% keyword. Lower for semantic precision, higher for exact-term matching. |

---

## `[memory.garden]`

Background memory consolidation. Runs at session start when throttle elapses.
Its one LLM-backed step, review-band adjudication, is detached and runs after
startup rather than on it — see `auto_adjudicate_review_band` below.

```toml
[memory.garden]
auto_consolidate = true
min_hours_between_runs = 24
dedup_similarity_threshold = 0.92
semantic_dedup_max_distance = 0.15
semantic_review_max_distance = 0.35
auto_adjudicate_review_band = false
auto_adjudicate_min_pairs = 10
staleness_days = 30
staleness_importance_floor = 0.3
importance_decay_per_day = 0.01
max_memories = 5000
briefing_limit = 15
scheduled_consolidation = false
scheduled_interval_hours = 24
scheduled_max_reversible_ops = 500
scheduled_max_retirement_candidates = 100
scheduled_max_seconds = 300
consolidation_min_cluster_size = 3
consolidation_max_span_days = 14
consolidation_min_word_overlap = 0.5
```

| Field | Default | What / Why |
|---|---|---|
| `auto_consolidate` | `true` | Run garden on session start if throttle elapsed. Disable to control consolidation manually via `/garden`. |
| `min_hours_between_runs` | `24` | Throttle. Won't auto-run twice within this window. Prevents consolidation churn on rapid session starts. |
| `dedup_similarity_threshold` | `0.92` | **Jaccard word-set overlap** (not cosine) above which two memories are merged. Only ever catches near-verbatim copies: two restatements of one instruction typically score ~0.31, because set-of-words similarity does not even match "deploy" to "deploys". Semantic duplicates are handled by the two fields below. |
| `semantic_dedup_max_distance` | `0.15` | Cosine **distance** (0 = identical) below which two memories are merged and the loser marked superseded. Measured, not chosen — see [consolidation bands](../architecture/learning-systems.md#consolidation-bands-not-a-threshold). Requires an embedding provider; without one this is a no-op and only the Jaccard pass runs. |
| `semantic_review_max_distance` | `0.35` | Upper bound of the review band. Pairs between the merge distance and this are **counted and otherwise untouched** — probably the same subject, not provably the same claim. Nothing is written: an earlier version recorded a `RelatedTo` edge here, which the fragment-merge phase then read as a merge instruction and destroyed one memory of each pair. Run `/garden` to have them adjudicated, or set `auto_adjudicate_review_band`. Set equal to `semantic_dedup_max_distance` to disable the band. |
| `auto_adjudicate_review_band` | `false` | Judge the review band automatically, instead of only when `/garden` is run by hand. The judgement runs **in the background after startup** — it is spawned during automatic consolidation and nothing waits on it, so turning this on does not delay the first prompt; merges are applied whenever the verdict comes back, and reported then. **Still off by default**, because it spends an LLM round-trip you did not ask for and reshapes stored memories with the answer. Left off, review-band pairs simply accumulate — nothing is written and nothing is lost, but they are resolved only when you run `/garden`. Only a pair the model explicitly calls the same claim is ever merged: a failed, slow, or unparseable answer leaves both memories alone, the call is abandoned after two minutes, and merges are reversible (the loser is tagged `superseded`, not deleted). See [automatic adjudication](../architecture/learning-systems.md#automatic-adjudication-runs-after-startup-not-during-it). |
| `auto_adjudicate_min_pairs` | `10` | Pending review-band pairs required before automatic adjudication fires, so enabling the setting above does not mean an LLM call on every launch. One round-trip costs the same whatever the batch size, so the threshold is about buying enough judgements to be worth it. Kept below the adjudicator's 20-pair-per-run cap so a run that fires at the threshold clears the whole band in one call rather than leaving a remainder that re-triggers next launch. Ignored when `auto_adjudicate_review_band` is `false`. |
| `staleness_days` | `30` | Days a memory can sit unaccessed before counting as stale. |
| `staleness_importance_floor` | `0.3` | Stale memories with importance below this floor get pruned. Raise to retain more borderline memories; lower to clean up aggressively. |
| `importance_decay_per_day` | `0.01` | Importance lost per day for unaccessed memories, charged **per consolidation run** for the days since the previous run. Memories regain importance when retrieved. At the default, a memory stored at `0.5` and never recalled crosses `staleness_importance_floor` in about 20 days and is deleted once it also passes `staleness_days`. (Before v1.5.2 the whole span since last access was charged on every run, so decay compounded and that took about a week.) |
| `max_memories` | `5000` | Hard cap. When exceeded, lowest-importance memories are pruned first. Raise for long-running projects with many decisions to track. |
| `briefing_limit` | `15` | Top-N memories injected into the session-start briefing. Higher = more context from prior sessions, more startup tokens. |

### Scheduled consolidation

The fields above describe the pass that runs at session start and on `/garden`.
The fields below add a second, **deliberately weaker** pass on a timer.

A scheduled pass differs from the manual one in three ways, all restrictions:

1. It holds a single-run lock, so it cannot overlap another pass — its own
   previous tick, a session start, or a `/garden` you are watching. The lock is
   an OS advisory lock on `garden-run.lock` in the memory data directory, so a
   killed process releases it without leaving anything to clean up.
2. It stops at the work and time ceilings below, always between whole units, so
   an interrupted pass leaves the store exactly as a pass with fewer candidates
   would have.
3. **It cannot delete a memory.** Anything the prune rules would have removed
   becomes a retirement proposal for review instead, and the memory is left
   untouched.

Proposals are reviewed with `/garden proposals`, decided with
`/garden approve <id>` or `/garden reject <id>`, carried out with
`/garden apply`, and undone with `/garden rollback <id>`. Nothing moves a
proposal past `Pending` except one of those commands. Every applied change is
reversible: retiring adds a status tag that withholds the memory from recall,
search and listing without deleting the row, and rolling back removes it.

| Field | Default | What / Why |
|---|---|---|
| `scheduled_consolidation` | `false` | Run consolidation on a timer. **Off by default, and the knob that most needs to stay off.** Every other automatic pass is attached to something you did and reports where you are looking; a timer decays and merges your memories at an hour you did not choose. Requires the governed-learning store to be open for its proposals to be recorded. |
| `scheduled_interval_hours` | `24` | Hours between scheduled passes. The clock lives in the memory store, not in the process, so several Archon instances sharing one store agree on it and a restart does not reset it. Ignored when the above is `false`. |
| `scheduled_max_reversible_ops` | `500` | Ceiling on reversible mutations (importance decay plus merges) in one scheduled pass. On reaching it the pass stops and reports `budget_exhausted` rather than running on; the remaining work waits for the next tick. |
| `scheduled_max_retirement_candidates` | `100` | Ceiling on how many retirement proposals one pass may raise, so an over-cap store cannot hand you ten thousand decisions. Refusing to propose costs nothing — the memories are untouched and the next pass finds them again. |
| `scheduled_max_seconds` | `300` | Wall-clock ceiling on one scheduled pass. Nothing is cancelled when it expires; the pass stops taking on new work at the next unit boundary, which is the only kind of stopping that leaves the store consistent. |

### Generative consolidation

A scheduled pass also looks for several memories that restate one another and
proposes recording the claim **once**, with its corroboration. The proposed text
is verbatim one of the sources — never a summary — so the proposal can be checked
against the memories it cites. A summariser would produce a sixth statement
carrying the authority of the five it generalised past.

Clusters must be **provenance-compatible**: same memory type, same project scope,
same writer. Every *pair* in a cluster must satisfy that, not merely adjacent
ones, so a chain of overlapping time windows cannot span more than the limit
below. Rules, garden bookkeeping, already-consolidated memories, and anything the
same pass proposed retiring are all excluded.

| Field | Default | What / Why |
|---|---|---|
| `consolidation_min_cluster_size` | `3` | How many corroborating observations make a claim worth recording once. Two is a coincidence often enough to be a poor threshold; three is the smallest count that reads as a pattern rather than a repeat. |
| `consolidation_max_span_days` | `14` | How far apart in time those observations may be recorded. Bounds what a cluster can span, so two records of a fact that *changed* are not consolidated into a claim that the older one is still true. |
| `consolidation_min_word_overlap` | `0.5` | Word overlap every pair in a cluster must reach to count as the same claim. Provenance compatibility says two memories *may* be one claim; this says they are. Without it, unrelated facts recorded by one writer on one day would be proposed as a single memory citing all of them. |

---

## `[memory.auto_capture]`

Regex-based memory detection at every turn boundary.

```toml
[memory.auto_capture]
enabled = true
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Detect "I'll remember that…", "store this…", and similar phrases in user messages, automatically calling `memory_store` for them. Disable if you want explicit `/memory store` invocations only. |

---

## `[memory.auto_extraction]`

LLM-driven structured fact extraction every N turns.

```toml
[memory.auto_extraction]
enabled = true
every_n_turns = 5
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Run an extraction agent in the background every N turns, pulling structured facts (entities, relationships, claims) into the memory graph. |
| `every_n_turns` | `5` | Frequency. Lower = more granular memory accrual, more background tokens. Higher = lighter cost. `5` is a good balance for typical 30-turn sessions. |

---

## `[learning.*]`

The 8 learning subsystems. Each is an independent toggle.

```toml
[learning.sona]            # Self-Organizing Network Architecture
enabled = true
pipeline_recording = false

[learning.provenance]      # L-Score system
enabled = true

[learning.desc]            # Detailed Episodic Storage and Compression
enabled = true

[learning.causal_memory]   # directed hypergraph of cause-effect
enabled = true

[learning.shadow_vector]   # contradiction detection
enabled = true

[learning.reasoning_bank]  # 12 reasoning modes + Hybrid + PatternMatch
enabled = true
```

Each subsystem only takes resources (memory, embedding compute, occasional LLM calls) when enabled. Disable individual subsystems if:
- You don't trust a particular subsystem's outputs
- Memory-graph cost is high
- You want to A/B test the agent's behavior with one subsystem off

`learning.sona.enabled` records normal interactive learning and TUI slash
pipeline trajectories by default, including `/archon-code`, `/archon-research`,
and `/gametheory`. Shell/batch runs (`archon pipeline ...`,
`archon gametheory ...`) and agent-callable GameTheory tools stay off unless
`learning.sona.pipeline_recording = true` is set explicitly, so automated jobs
do not start recording trajectories just because the interactive learning path
is enabled.

ReasoningBank and DESC are injected into both the shared coding/research runner
and the game-theory classify/specialist paths when their toggles are enabled.
Reflexion is a shared-runner retry feature: coding/research agents receive
prior failed-attempt context on quality-gated retries when
`learning.reflexion.enabled = true`.

See [Learning systems architecture](../architecture/learning-systems.md) for what each subsystem does.

---

## `[learning.cognitive]`

Policy-governed metacognitive controller that coordinates classification,
candidate planning, SelfModel, reasoning-quality preflight, JEPA/world-model
scoring, verification contracts, reflection, and autonomous tick maintenance.

```toml
[learning.cognitive]
enabled = true
max_candidates = 5
trivial_turn_tool_policy = "none"
record_decisions = true
record_reflections = true
use_world_model = true
use_jepa = true
use_reasoning_quality = true
use_self_model = true
max_pipeline_ms = 500
situation_ttl_days = 90
reflection_ttl_days = 180
prediction_ttl_days = 90
ledger_dir = ".archon/cognitive"

[learning.cognitive.daemon]
enabled = false
interval_ms = 60000
stale_heartbeat_ms = 120000
run_on_start = true
max_ticks_per_run = 0
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `false` in schema, `true` in project templates | Enables the bounded executive loop. Foreground work continues if storage/scoring is unavailable. |
| `max_candidates` | `5` | Number of action candidates to consider, clamped to 2-5. |
| `trivial_turn_tool_policy` | `"none"` | Suppresses needless tools for greetings/trivial turns. |
| `record_decisions` | `true` | Writes compact decision records without raw chain-of-thought. |
| `record_reflections` | `true` | Writes safe outcome lessons. |
| `use_world_model` | `false` in schema, template enables it | Lets promoted latent-transition models score candidates. |
| `use_jepa` | `false` in schema, template enables it | Lets promoted JEPA models score candidates. |
| `use_reasoning_quality` | `false` in schema, template enables it | Reads claim/evidence risk and preflight signals. |
| `use_self_model` | `false` in schema, template enables it | Reads domain trust, failure clusters, and caution rules. |
| `max_pipeline_ms` | `500` | Soft budget for the controller path. |
| `ledger_dir` | `~/.local/share/archon/cognitive` | Project templates use `.archon/cognitive` so the TUI/web/CLI inspect the same workspace-local state. |
| `daemon.enabled` | `false` | Enables the Rust background daemon commands when policy also allows them. |
| `daemon.interval_ms` | `60000` in templates | Interval between bounded maintenance passes. |
| `daemon.max_ticks_per_run` | `0` | `0` means keep running until `archon cognitive daemon stop`. |

See [Cognitive configuration](cognitive-config.md) and
[Cognitive Executive Loop](../architecture/cognitive-executive-loop.md).

---

## `[learning.agent_evolution]`

Runtime activation for governed agent profile overlays. Profile versions,
proposals, shadow evaluations, reports, digest claims, and memory-promotion
candidates are stored in CozoDB regardless of this flag. This switch only
controls whether the active profile overlay is applied at runtime.

```toml
[learning.agent_evolution]
active_profile_overlay_enabled = false
```

| Field | Default | What / Why |
|---|---|---|
| `active_profile_overlay_enabled` | `false` | Keeps generated agent-profile overlays opt-in. Leave off while reviewing proposals and shadow results; enable only when you want approved active profiles to influence runtime agent behavior. |

See [Governed agent evolution](../agents/evolution.md) and [Governed agent evolution storage](../learning/governed-agent-evolution.md).

---

## `[learning.gnn]`

Graph attention network for embedding enhancement. Faithful port of root archon's TS GNN.

```toml
[learning.gnn]
enabled = true
input_dim = 1536
output_dim = 1536
num_layers = 3
attention_heads = 12
max_nodes = 50
use_residual = true
use_layer_norm = true
activation = "relu"
weight_seed = 0
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Master switch. When on, embeddings flow through the GNN before being used for retrieval. |
| `input_dim` | `1536` | Embedding input dimension. Matches OpenAI embedding size. Local fastembed (768-dim) is auto-projected to 1536. |
| `output_dim` | `1536` | Round-trip preserves dimensionality so enhanced vectors can replace originals in-place in the vector store. Don't change unless you're rebuilding the whole embedding pipeline. |
| `num_layers` | `3` | 3-layer architecture: 1536 → 1024 (compress) → 1280 (expand) → 1536 (restore). Hardcoded to 3 in current code; future: configurable depth. |
| `attention_heads` | `12` | Multi-head attention heads per layer. Higher = finer-grained attention patterns at the cost of compute. |
| `max_nodes` | `50` | Graph pruning cap. Larger graphs are pruned to top-N nodes by edge weight before attention runs. |
| `use_residual` | `true` | Residual connections where input/output dims match. Improves gradient flow during training. |
| `use_layer_norm` | `true` | Layer norm after residual on each layer. Stabilizes activations. |
| `activation` | `"relu"` | One of: `"relu"`, `"leaky_relu"`, `"tanh"`, `"sigmoid"`. ReLU is standard; switch only for experimentation. |
| `weight_seed` | `0` | RNG seed for reproducible weight init. `0` = auto (timestamp-derived per run). Set to a fixed integer for reproducible training across runs. |

---

## `[learning.gnn.training]`

Hyperparameters used by manual training (`/learning-status retrain`) and the auto-trainer.

```toml
[learning.gnn.training]
learning_rate = 0.001
batch_size = 32
max_epochs = 10
early_stopping_patience = 3
validation_split = 0.2
ewc_lambda = 0.1
margin = 0.5
triplet_loss_coefficient = 0.1
max_gradient_norm = 1.0
max_triplets_per_run = 256
max_runtime_ms = 300000
```

| Field | Default | What / Why |
|---|---|---|
| `learning_rate` | `0.001` | Adam learning rate. Standard for fine-tuning embedding networks. Raise for faster convergence on stable data; lower if loss is jumping around. |
| `batch_size` | `32` | Training batch size. Affects memory pressure during training. Lower for tight machines. |
| `max_epochs` | `10` | Hard cap on training epochs. Real-world training usually stops earlier via `early_stopping_patience`. Raise if validation loss is still improving at the cap. |
| `early_stopping_patience` | `3` | Stop training when validation loss hasn't improved for N consecutive epochs. Lower = more aggressive stop (avoids overfit), higher = more thorough convergence. |
| `validation_split` | `0.2` | Fraction of triplets held out for validation. `0.0` disables validation (training-loss-only stopping). |
| `ewc_lambda` | `0.1` | Elastic Weight Consolidation regularization strength. Penalizes drift from prior task knowledge. Higher = more conservative updates. |
| `margin` | `0.5` | Triplet contrastive loss margin. The gap between positive and negative similarities the model must achieve. Larger = more separation, harder to satisfy. |
| `triplet_loss_coefficient` | `0.1` | Auxiliary weight for hydrated `archon meaning` triplets. Conservative by default so trajectory-quality training remains primary. |
| `max_gradient_norm` | `1.0` | Global L2 gradient clip threshold. Prevents gradient explosion. Lower if loss diverges; raise only if you see vanishing gradients. |
| `max_triplets_per_run` | `256` | Cap on triplets sampled per training run. Limits training duration; raise for more thorough updates if your machine can handle it. |
| `max_runtime_ms` | `300000` (5 min) | Wall-clock cap per training run. Training stops at this point regardless of progress. |

---

## `[learning.gnn.auto_trainer]`

Background auto-retraining.

```toml
[learning.gnn.auto_trainer]
enabled = true
min_throttle_ms = 86400000    # 24 hours
trigger_new_memories = 20
trigger_elapsed_ms = 86400000 # 24 hours
trigger_corrections = 3
first_run_threshold = 30
max_runtime_ms = 300000       # 5 minutes
tick_interval_ms = 60000
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | ON by default. The 24h throttle and 5min runtime cap keep background training bounded; set `false` to opt out. |
| `min_throttle_ms` | `86400000` (24h) | Minimum gap between training runs. Prevents thrashing on rapid memory churn. |
| `trigger_new_memories` | `20` | Fire training when N new memories have accrued since the last run. |
| `trigger_elapsed_ms` | `86400000` (24h) | Fire training when this much wall time has elapsed regardless of memory activity. |
| `trigger_corrections` | `3` | Fire training when N user corrections have been recorded. Corrections are the strongest training signal. |
| `first_run_threshold` | `30` | At session startup, if the existing memory count is at least this value, kick off an immediate training run. Lets early workspaces train in the first 2-3 normal sessions. |
| `max_runtime_ms` | `300000` (5 min) | Wall-clock cap per run. Same semantics as in `[learning.gnn.training]`. |
| `tick_interval_ms` | `60000` (1 min) | Background poll interval. The auto-trainer checks trigger conditions this often. Lower = more responsive triggers, higher CPU; higher = lazier, lower CPU. |

Triggers are OR-combined — ANY one firing is enough. The throttle gates ALL of them.

---

## `[learning.world_model]`

Local ME-JEPA-inspired trace model for advisory next-state prediction.

```toml
[learning.world_model]
enabled = true
model_kind = "latent_transition"
auto_promote_advisory = true
require_approval_for_behavior_change = true
state_dim = 384
max_checkpoint_mb = 64
max_prediction_latency_ms = 100
max_counterfactual_actions = 5
store_raw_text = false
include_conversation_turns = true
include_agent_outputs = true

[learning.world_model.embeddings]
source = "local"
provider = "fastembed"
model = "bge-base-en-v1.5"
dimensions = 768
projection_dim = 384
cache_enabled = true
cache_max_mb = 1024
redact_before_embedding = true
allow_third_party = false
external_base_url = ""
external_api_key_env = ""

[learning.world_model.labeler]
analyzer = "hybrid"
llm_enabled = true
max_events_per_prompt = 30
max_prompt_chars = 128000

[learning.world_model.training]
backend = "auto"
allow_cpu_fallback = true
prefer_accelerator = true
precision = "fp32"
max_accelerator_memory_mb = 4096
batch_size = 32
max_epochs = 10
validation_split = 0.2
promotion_min_delta = 0.02
max_runtime_ms = 300000

[learning.world_model.jepa]
enabled = false
latent_dim = 384
context_window_rows = 8
target_window_rows = 3
prediction_horizons = [1, 3, 5]
mask_ratio = 0.30
ema_decay = 0.996
latent_var_floor = 0.05
min_latent_std = 0.05
min_effective_rank_ratio = 0.50
batch_size = 32
max_epochs = 10
learning_rate = 0.001
alpha_mse = 0.25
beta_aux = 0.50
gamma_horizon = 0.10
delta_var = 0.10
allow_generic_fallback = true
max_runtime_ms = 300000
max_prediction_latency_ms = 50
max_checkpoint_mb = 64
horizon_consistency_tol = 0.02
min_baseline_improvement = 0.05
min_heldout_examples = 200
min_training_examples = 2000
require_native_accelerator_ops = true
allow_accelerated_candidate_cpu_stage = false
min_cuda_validation_examples = 512
min_metal_validation_examples = 512
backend_parity_cosine_floor = 0.99
max_backend_prediction_latency_ms = 50
max_backend_first_call_latency_ms = 5000

[learning.world_model.jepa.eval]
mode = "quick"                    # quick | full | promotion
batch_size = 256
embedding_batch_size = 64
progress_interval_rows = 500
quick_max_runtime_ms = 30000      # quick must be bounded (ms, not minutes)
full_max_runtime_ms = 0           # 0 = unlimited (handles 30+ min workloads)
promotion_max_runtime_ms = 0      # 0 = unlimited
stale_heartbeat_ms = 120000       # stale lock detection when budget = 0
cache_enabled = true
cache_max_mb = 2048               # ~680k BGE-base 768-dim f32 vectors
background_default = false
eval_schema_version = 1           # bump to invalidate ALL cache entries and keys

[learning.world_model.guardrails]
enabled = true
interactive_mode = "advisory"
pipeline_mode = "guarded"
tool_run_mode = "learn_only"
verification_run_mode = "learn_only"
high_risk_threshold = 0.70
medium_risk_threshold = 0.45
critical_risk_threshold = 0.85
require_tests_for_coding_high_risk = true
require_build_for_coding_high_risk = true
require_lint_for_coding_high_risk = false
require_typecheck_for_coding_high_risk = false
require_plan_review_for_plan_drift = true
require_source_check_for_research_high_risk = true
require_manual_approval_for_critical = false
max_guardrail_overhead_ms = 40 # policy/decision overhead cap after prediction returns
record_outcomes_without_prediction = true
max_guardrail_events_per_session = 500

[learning.world_model.eval]
bootstrap_iterations = 1000
confidence_level = 0.95
parity_precision = "fp32"
parity_min_cosine = 0.95
next_state_baseline_min_delta = 0.10
counterfactual_baseline_min_delta = 0.10
surprise_ks_min_p = 0.05
counterfactual_ndcg_min = 0.60

[learning.world_model.cold_start]
min_rows = 1000
min_sessions = 50
min_observed_days = 7

[learning.world_model.auto_trainer]
enabled = true
min_throttle_ms = 86400000
idle_required_ms = 300000
battery_suspend_below_percent = 30
trigger_new_rows = 100
trigger_surprises = 5
trigger_corrections = 3
trigger_elapsed_ms = 86400000
first_run_threshold = 300
max_runtime_ms = 300000
tick_interval_ms = 60000

[learning.world_model.replay]
prioritized_enabled = false
held_out_fraction = 0.2
batch_size = 512
prioritized_fraction = 0.5
max_surprise_weight = 4.0
max_decile_share = 0.40
seed = 6274407765686619927
split_version = 1

[learning.world_model.retention]
jsonl_rotate_mb = 500
raw_retention_days = 90
retain_cozo_summaries = true
retain_checkpoint_count = 5
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Enables local world-model corpus and advisory surfaces. |
| `auto_promote_advisory` | `true` | Lets the background trainer eval-gate a new candidate and promote it to the active advisory pointer only when `policy.world_model.allow_behavior_changes = true` and all mandatory gates pass. JEPA uses full promotion-grade eval; quick JEPA eval is never promoted. |
| `require_approval_for_behavior_change` | `true` | Keeps promoted advisory models from becoming behavior-changing authority without explicit operator approval. |
| `state_dim` | `384` | Latent state size. Small enough for consumer machines. |
| `max_prediction_latency_ms` | `100` | Advisor budget. Exceeding this must fail open. |
| `embeddings.source` | `"local"` | Local-first embeddings. Third-party embeddings require config and policy. |
| `embeddings.cache_enabled` | `true` | Caches redacted embeddings under `~/.archon/world-model/embeddings/cache`. |
| `embeddings.cache_max_mb` | `1024` | Prunes oldest cache rows after the cache exceeds this size. |
| `embeddings.redact_before_embedding` | `true` | Redacts common email, token, API-key, and long secret shapes before local or external embedding calls. |
| `labeler.analyzer` | `"hybrid"` | `"heuristic"`, `"llm"`, or `"hybrid"`. LLM mode is provider-neutral and requires policy. |
| `labeler.max_events_per_prompt` | `30` | Initial cap for each LLM labeling request. Backfill splits larger files into chunks so provider responses stay parseable. |
| `labeler.max_prompt_chars` | `128000` | Upper bound for a single labeler prompt after redaction and row projection. The labeler adaptively shrinks excerpts and splits oversized batches before failing. |
| `training.backend` | `"auto"` | Selects an accelerator only after its tensor self-test probe passes, otherwise CPU if fallback is allowed. |
| `jepa.enabled` | `false` | Keeps JEPA-inspired candidate training opt-in while `latent_transition` stays the default model kind. |
| `jepa.latent_dim` | `384` | JEPA vector size. Training rejects a value that differs from `state_dim`. |
| `jepa.prediction_horizons` | `[1, 3, 5]` | Future trace horizons used for JEPA-inspired candidate examples and horizon-loss accounting. |
| `jepa.require_native_accelerator_ops` | `true` | CUDA/Metal JEPA-inspired candidates must carry native execution proof for required tensor-heavy stages. |
| `jepa.allow_accelerated_candidate_cpu_stage` | `false` | Rejects CUDA/Metal-labelled candidates when required JEPA stages fall back to CPU. |
| `jepa.min_cuda_validation_examples` | `512` | Minimum examples captured in CUDA training-time hardware execution evidence. |
| `jepa.min_metal_validation_examples` | `512` | Minimum examples captured in MLX Metal training-time hardware execution evidence. |
| `jepa.backend_parity_cosine_floor` | `0.99` | Frozen-weights CPU-vs-backend forward-pass cosine floor; not a full retrain parity gate. |
| `jepa.max_backend_prediction_latency_ms` | `50` | Warm steady-state backend-native JEPA prediction cap. Cold device initialization is reported separately. |
| `jepa.max_backend_first_call_latency_ms` | `5000` | Diagnostic budget for first-call device/context initialization. |
| `jepa.eval.mode` | `"quick"` | Internal default eval mode. The CLI defaults to quick Tier-0 mode and uses `--full` for promotion-grade eval. |
| `jepa.eval.batch_size` | `256` | JEPA encoding batch size (transitions per batch). Must be >= `eval.embedding_batch_size`. |
| `jepa.eval.embedding_batch_size` | `64` | Fastembed baseline embedding batch size. Must be <= `eval.batch_size`. |
| `jepa.eval.progress_interval_rows` | `500` | Number of rows between progress log lines. |
| `jepa.eval.quick_max_runtime_ms` | `30000` | Runtime budget for quick mode in ms. Must be > 0; quick mode requires a bounded deadline. |
| `jepa.eval.full_max_runtime_ms` | `0` | Runtime budget for full eval in ms. 0 = unlimited; appropriate for 30+ min workloads. |
| `jepa.eval.promotion_max_runtime_ms` | `0` | Runtime budget for promotion eval in ms. 0 = unlimited. |
| `jepa.eval.stale_heartbeat_ms` | `120000` | Stale lock heartbeat threshold in ms. Used when runtime budget = 0 to detect hung jobs. |
| `jepa.eval.cache_enabled` | `true` | Enable embedding cache reads and writes. Requires `policy.world_model.allow_embedding_cache = true`. |
| `jepa.eval.cache_max_mb` | `2048` | Maximum embedding cache size in MB. LRU eviction removes oldest entries when exceeded (~680k BGE-base 768-dim vectors). |
| `jepa.eval.background_default` | `false` | Reserved background-execution default. v1.3.2 keeps CLI background eval fail-closed with a clear deferral error until the worker entry point is wired. |
| `jepa.eval.eval_schema_version` | `1` | Schema version for embedding cache key invalidation. Bump to invalidate all existing cache entries. Must be >= 1. |
| `guardrails.enabled` | `true` | Enables runtime guardrail ledgers and policy decisions. |
| `guardrails.interactive_mode` | `"advisory"` | Normal session mode: `off`, `learn_only`, `advisory`, `guarded`, or `strict`. |
| `guardrails.pipeline_mode` | `"guarded"` | Pipeline and pipeline-step mode. High-risk pipeline completion requires verification unless overridden. |
| `guardrails.tool_run_mode` | `"learn_only"` | Tool-run surface mode. |
| `guardrails.verification_run_mode` | `"learn_only"` | Verification command surface mode. |
| `guardrails.high_risk_threshold` | `0.70` | Inclusive score threshold for high risk. |
| `guardrails.medium_risk_threshold` | `0.45` | Inclusive score threshold for medium risk. |
| `guardrails.critical_risk_threshold` | `0.85` | Inclusive score threshold for critical risk. |
| `guardrails.require_tests_for_coding_high_risk` | `true` | Adds a test requirement for high-risk coding/debug/refactor work. |
| `guardrails.require_build_for_coding_high_risk` | `true` | Adds a build/check requirement for high-risk coding/debug/refactor work. |
| `guardrails.require_lint_for_coding_high_risk` | `false` | Adds a lint requirement for high-risk coding/debug/refactor work when enabled. |
| `guardrails.require_typecheck_for_coding_high_risk` | `false` | Adds a typecheck requirement for high-risk coding/debug/refactor work when enabled. |
| `guardrails.require_plan_review_for_plan_drift` | `true` | Requires a plan-vs-goal review when predicted plan drift is high. |
| `guardrails.require_source_check_for_research_high_risk` | `true` | Requires source evidence checks for high-risk research answers. |
| `guardrails.require_manual_approval_for_critical` | `false` | Requires explicit approval for critical-risk actions when enabled. |
| `guardrails.max_guardrail_overhead_ms` | `40` | Runtime cap for guardrail policy/decision overhead after prediction returns. Prediction latency is governed separately by `max_prediction_latency_ms` and `jepa.max_prediction_latency_ms`; exceeding this overhead cap fails open and records `guardrail_overhead_exceeded`. |
| `guardrails.record_outcomes_without_prediction` | `true` | Records structured guardrail outcomes even when the advisor failed open without a prediction. |
| `guardrails.max_guardrail_events_per_session` | `500` | Reserved cap for guardrail event volume per session. |
| `auto_trainer.idle_required_ms` | `300000` | Suspends training while foreground work is active. |
| `replay.prioritized_enabled` | `false` | The only key here that changes what the model trains on. When `false` the replay plan is still computed and printed by every trainer tick — pool size, held-out size, surprise coverage, decile concentration, importance-weight range — but the example set is untouched. Prioritised replay moves the training distribution, and a model fed its own surprise can drift toward whatever it was already wrong about, so it stays shadow-only until matched baseline/canary evidence exists (W6 gate: 1,000 linked transitions, 500-uniform vs 500-prioritized). |
| `replay.held_out_fraction` | `0.2` | Share of **sessions** reserved for evaluation. The split hashes session id and `split_version` only — surprise is not an input — so weighting cannot move a session across it. Split by session rather than by transition because adjacent transitions share rows, and a per-transition split would leak a training target into a held-out context. Clamped to `0.5`. |
| `replay.batch_size` | `512` | Ceiling on one replay batch. Covers a 500-example W6 evaluation cohort. |
| `replay.prioritized_fraction` | `0.5` | Share of a batch drawn from the prioritised stream; the rest is uniform. This uniform floor keeps every transition's selection probability at or above `(1 - f)/n`, which is what bounds the recorded importance weight by `1/(1 - f)`. Clamped to `0.5`. |
| `replay.max_surprise_weight` | `4.0` | Largest weight ratio between the most and least surprising transition. Applied to a rank percentile, not the raw surprise value, so a single anomaly cannot escape the bound however large its error was. Clamped to `4.0`. |
| `replay.max_decile_share` | `0.40` | Largest share of a batch any one priority decile may supply, enforced during the draw. Mirrors the roadmap's W6 automatic-rollback trigger. Clamped to `0.40`. |
| `replay.seed` / `replay.split_version` | fixed | Make a plan reproducible and a partition versioned. Changing `split_version` repartitions every corpus, so prior evaluation windows may not be pooled across the change. |
| `retention.jsonl_rotate_mb` | `500` | Rotates raw JSONL ledgers. |
| `retention.raw_retention_days` | `90` | Deletes old raw ledgers, while Cozo summaries remain. |

See [Local world model](../architecture/world-model.md), [world-model backends](world-model-backends.md), and [world-model embeddings](world-model-embeddings.md).

---

## `[learning.reasoning_quality]`

Visible assistant claim/evidence learning signal. This is the canonical store for "claimed before verified", "corrected by user", and "later contradicted by source" events.

```toml
[learning.reasoning_quality]
enabled = true
emit_inline_events = true
post_turn_analysis = true
post_session_analysis = true
shadow_mode_days = 30
apply_trust_updates_after_shadow = true
max_claims_per_turn = 12
max_excerpt_chars = 600
store_raw_text = false
link_user_corrections = true
update_self_trust = true
feed_world_model = true
feed_retrospective = true

[learning.reasoning_quality.critic]
mode = "hybrid"
allow_llm = false
provider = "default"
model = ""
max_tokens = 1200
temperature = 0.0
max_turns_per_session = 50
run_async = true
fallback_to_heuristic = true

[learning.reasoning_quality.critic.budget]
per_session_token_cap = 200000
daily_usd_cap = 10.00
weekly_usd_cap = 50.00
respect_provider_cooldowns = true
emit_cost_events = true
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Enables reasoning-quality storage and command surfaces. |
| `emit_inline_events` | `true` | Emits rows from visible assistant turns as the session runs. |
| `shadow_mode_days` | `30` | Logs trust deltas without applying them until extractor precision is validated. |
| `store_raw_text` | `false` | Stores redacted excerpts and hashes by default; raw text requires policy approval. |
| `feed_world_model` | `true` | Writes reasoning-quality rows into the world-model trace corpus. |
| `critic.allow_llm` | `false` | Enables optional LLM critique through the active `LlmProvider`; policy must also allow it. |
| `critic.provider` | `"default"` | Uses the active provider. Separate critic providers are treated as third-party and policy-gated. |
| `critic.model` | `""` | Empty means use the active session model. |
| `critic.budget.*` | see block | Caps critic token/cost exposure and records cost ledger rows. |

See [Reasoning Quality](../architecture/reasoning-quality.md).

---

## `[learning.session_briefing]`

Controls the proactive first-turn briefing that can combine memory, reasoning warnings, pending behavior proposals, and world-model status.

```toml
[learning.session_briefing]
enabled = true
include_memory = true
include_reasoning_quality = true
include_pending_behaviour_proposals = true
include_world_model = true
max_items = 8
max_chars = 4000
world_model_requires_ready = true
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Allows proactive briefing assembly. |
| `include_reasoning_quality` | `true` | Surfaces recent high-severity reasoning warnings. |
| `include_pending_behaviour_proposals` | `true` | Reminds the operator about governed-learning proposals waiting for review. |
| `include_world_model` | `true` | Includes world-model readiness or advisory status. |
| `max_chars` | `4000` | Hard cap before injection into the first turn. |

Preview with `archon briefing preview --task "..."` or `/briefing preview ...`.

---

## `[learning.reflexion]`

N-attempt retry loop with self-critique on failed agent dispatch.

```toml
[learning.reflexion]
enabled = true
max_per_agent = 3
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | When an agent's task fails, capture the failure, generate a self-critique, retry up to `max_per_agent` times with the critique injected into context. |
| `max_per_agent` | `3` | Max retry attempts per agent invocation. Higher = more chance to recover from transient failures, more cost. `3` is a good balance. |

---

## `[cost]`

Spending guardrails (USD).

```toml
[cost]
warn_threshold = 30.0
hard_limit = 0.0
```

| Field | Default | What / Why |
|---|---|---|
| `warn_threshold` | `30.0` | Print a warning when session cost crosses this amount. Doesn't stop the session — just makes you aware. |
| `hard_limit` | `0.0` | Refuse new turns when session cost reaches this. `0.0` disables. Set to a real number for unattended pipelines or to enforce per-session budgets. |

Per-invocation override: `--max-budget-usd <AMOUNT>`.

---

## `[logging]`

Log file rotation.

```toml
[logging]
level = "info"
max_files = 50
max_file_size_mb = 10
```

| Field | Default | What / Why |
|---|---|---|
| `level` | `"info"` | Log level: `"trace"` (everything), `"debug"`, `"info"`, `"warn"`, `"error"`. `info` is fine for normal use; use `debug` or `trace` when investigating issues. |
| `max_files` | `50` | Maximum rotated log files retained. After 50, oldest is deleted. |
| `max_file_size_mb` | `10` | Per-file rotation size. When a log hits 10 MB, it rotates and a new file starts. |

Override level at runtime: `archon --debug api,llm,memory`, `RUST_LOG=archon=trace archon`.

---

## `[session]`

Session persistence.

```toml
[session]
auto_resume = false
# db_path = "/custom/sessions.db"
```

| Field | Default | What / Why |
|---|---|---|
| `auto_resume` | `false` | When `true`, automatically resume the most recent session in the current working directory at startup. Set `false` to start fresh every time. Manual resume always works via `archon -c` or `archon --resume <id>`. |
| `db_path` | unset | Override session DB path. Default: platform data dir + `archon/sessions/sessions.db` (`~/Library/Application Support/archon/sessions/sessions.db` on macOS, `~/.local/share/archon/sessions/sessions.db` on Linux). |

---

## `[checkpoint]`

File snapshots for safe rollback.

```toml
[checkpoint]
enabled = true
max_checkpoints = 10
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Snapshot every file the agent modifies, keyed by turn number. Enables `/restore`, `/rewind`, `/undo`. |
| `max_checkpoints` | `10` | Per-file checkpoint retention. After 10, oldest is rotated. Raise for long sessions where you need deeper undo history. |

---

## `[code_index]`

Semantic code index (LEANN) over the working directory, read by `/code`, the
code-search tool, and the coding/research pipelines.

```toml
[code_index]
index_on_startup = false
```

| Field | Default | What / Why |
|---|---|---|
| `index_on_startup` | `false` | Build the index in the background when a session starts. **Default OFF.** The build embeds every source file through a CPU-resident BGE-base ONNX model that claims one thread per logical core: measured on a ~3,200-file Rust repository it is roughly seventeen CPU-hours — 12 to 20 of 32 cores for over an hour — and it runs whether or not anything asks for code context, including on an `archon web` with no client connected. It resumes across runs, so enabling it for a few sessions is enough to build the index once; two instances indexing the same repository at once will contend on `.archon/leann.db` and stall each other. The index is opened either way, so search keeps working against whatever is already stored. |

---

## `[tui]`

Terminal UI behavior.

```toml
[tui]
vim_mode = false
verbose = true
# theme = "intj"
```

| Field | Default | What / Why |
|---|---|---|
| `vim_mode` | `false` | Vim modal-input keybindings. **Default OFF.** Enable explicitly if you want vim normal/insert mode. Toggle in-session via `/vim`. |
| `verbose` | `true` | Show full turn-by-turn output (tool calls, thinking blocks) in the TUI. `Ctrl+V` toggles at runtime. Disable for cleaner UI when you only care about final answers. |
| `theme` | unset (uses personality.type) | Named color theme. Built-ins: `intj`, `intp`, `dark`, `light`, `ocean`, `fire`, `forest`, `mono`, `daltonized`, `auto`. When unset, the theme is auto-derived from `[personality] type`. |

See [TUI customization](../operations/tui-customization.md) for the full theme catalog and vim keybindings.

---

## `output_style`

Top-level key (not a section). Selects the active output style, which appends
binding stylistic constraints to the session prompt.

```toml
output_style = "dalton-philosophical"
```

| Field | Default | What / Why |
|---|---|---|
| `output_style` | unset (`default`) | Name of the active output style. Resolved at startup against the output-style registry; unknown values fall back to `default` with a warning. Override per-invocation with `--output-style <name>`; list available styles with `--list-output-styles`. |

Styles are `.md` files loaded from `~/.archon/output-styles/`. Non-`.md` files
are ignored. `archon style train` generates one from a writing sample — see the
[dissertation port overview](../dissertation-port/README.md) for the prose-style
fingerprinting workflow.

---

## `[update]`

Self-update channel.

```toml
[update]
channel = "stable"
auto_check = true
check_interval_hours = 24
```

| Field | Default | What / Why |
|---|---|---|
| `channel` | `"stable"` | Release channel: `"stable"` (only tagged releases), `"beta"` (release candidates). Use `beta` to get fixes earlier at the cost of less stability. |
| `auto_check` | `true` | Check GitHub Releases on startup. Disable to suppress update notifications. |
| `check_interval_hours` | `24` | Throttle. Won't re-check within this window. |

---

## `[remote]` and `[remote.ssh]`

SSH-based remote agent.

```toml
[remote]
sync_mode = "manual"

[remote.ssh]
host = ""
port = 22
user = ""
agent_forwarding = false
# key_file = "~/.ssh/id_ed25519"
```

| Field | Default | What / Why |
|---|---|---|
| `[remote] sync_mode` | `"manual"` | `"manual"` syncs working tree only on explicit command. `"auto"` syncs continuously (more bandwidth, more responsive). |
| `[remote.ssh] host` | `""` | SSH target hostname. Required for `archon remote ssh`. |
| `[remote.ssh] port` | `22` | SSH port. |
| `[remote.ssh] user` | `""` | SSH username. Empty = system default (current user). |
| `[remote.ssh] key_file` | unset | Path to private key. Default: SSH agent or `~/.ssh/id_*`. |
| `[remote.ssh] agent_forwarding` | `false` | Forward `$SSH_AUTH_SOCK` to the remote. Enable if the remote needs your local SSH keys (e.g., to pull from private git repos). |

---

## `[ws_remote]`

WebSocket server for browser/IDE connections.

```toml
[ws_remote]
port = 8420
# tls_cert = "/path/to/cert.pem"
# tls_key  = "/path/to/key.pem"
```

| Field | Default | What / Why |
|---|---|---|
| `port` | `8420` | TCP port for `archon serve`. |
| `tls_cert` / `tls_key` | unset | TLS material. When set, `archon serve` listens on `wss://` instead of `ws://`. Use for any internet-exposed deployment; not needed for `127.0.0.1`. |

---

## `[orchestrator]`

Multi-agent team coordination.

```toml
[orchestrator]
max_concurrent = 4
max_agents = 200
timeout_secs = 300
max_retries = 2
```

| Field | Default | What / Why |
|---|---|---|
| `max_concurrent` | `4` | Maximum agents running **at once** in a team. Limits memory pressure during fan-out. Now enforced in every execution mode: `Dag` previously bypassed the agent pool entirely and had no concurrency cap at all. |
| `max_agents` | `200` | Maximum agents started **in total** over one team run. Distinct from `max_concurrent`, which is released on completion and so imposed no lifetime ceiling. Matches the `max_agents` default a `WorkflowSpec` uses, so a team and a workflow that declare nothing agree. |
| `timeout_secs` | `300` (5 min) | Per-agent timeout in a team run. Raise for slow tasks; lower to fail fast. |
| `max_retries` | `2` | Retry attempts when a team agent fails. |

---

## `[topology]` (Guardrail admission)

Safety invariants checked on the synchronous critical path of every non-`Safe`
tool call. Every invariant is individually disableable and every one defaults to
on. Admission is **in-memory only** — it performs no database access of any
kind, not even a read — and a session with no tracked state admits everything,
so the feature never fails closed on a bookkeeping gap.

```toml
[topology]
admission_enabled = true
agent_cap = true
single_writer = true
ungated_irreversible = "where_declared"
max_agents = 200
```

| Field | Default | What / Why |
|---|---|---|
| `admission_enabled` | `true` | Master switch. When `false`, no session is tracked and every tool call is admitted. |
| `agent_cap` | `true` | Invariant 1. Blocks a subagent spawn past the session's **lifetime** agent budget. A lifetime total, not a concurrency cap — concurrency stays `[orchestrator] max_concurrent`'s job. |
| `single_writer` | `true` | Invariant 2. Blocks a write to a path already claimed by a concurrently live node with no dependency path to the writer. Overlap is decided by the write coordinator's resource-key table, so a glob and a literal path that intersect are caught. |
| `ungated_irreversible` | `"where_declared"` | Invariant 3. Blocks a tool call classified irreversible (`PermissionLevel::Dangerous` — `git push`, `rm -rf`, `sudo`) that no **passed** gate dominates. See the scope table below. |
| `max_agents` | `200` | Lifetime agent ceiling for a session that declares no graph. A declared graph carries its own budget and that wins. |

### `ungated_irreversible` scope

| Value | Behaviour |
|---|---|
| `"off"` | Never blocks. |
| `"where_declared"` | Blocks only when the session's structure declares at least one gate. A graph with no gates never opted into gating, so blocking against it would assert an intent nobody expressed. |
| `"always"` | Blocks whenever no passed gate dominates the action, gates declared or not. **This blocks every irreversible action in every session that never declared a graph** — including every ordinary coding turn — because a plain turn has no gate construct, so no gate can ever have passed. Use only where that is the intent. |

A `checkpoint` stage never counts as a passed gate. Nothing in the tree marks a
checkpoint passed, and specs written before the `condition` stage kind was
removed deserialize `condition` to `checkpoint` — a condition never had an
evaluator, so treating its presence as gating would let something nobody
evaluated authorise a deploy.

### Declaring stage permissions

`WorkflowSpec::permissions` feeds invariant 3. The value is a
`PermissionLevel`: `safe`, `risky`, or `dangerous` (case-insensitive), given
either as a string or as an object under `level` (aliases: `class`,
`permission`). `irreversible` is accepted as an alias of `dangerous`. Keys are
stage ids, plus the blanket key `default` (alias `*`).

```yaml
permissions:
  default: safe
  deploy: dangerous
  review: { level: risky }
```

`dangerous` maps to the IR's `Irreversible` class, not to `Risky` —
under-classifying an irreversible effect is the failure that matters. Anything
unrecognised lowers to `safe` rather than to the strictest class, because
enforcement must never fail closed on a typo.

---

## `[voice]`

Speech-to-text input. Optional.

```toml
[voice]
enabled = false
device = "default"
vad_threshold = 0.02
stt_provider = "openai"
# stt_api_key = "..."   # prefer config.local.toml for secrets
stt_url = "https://api.openai.com"
hotkey = "ctrl+v"
toggle_mode = false
```

Kokoro-82M is the default voice because it is a neural model trained on real
speech, not a formant or concatenative synthesiser. Run it locally with
`kokoro-fastapi`; see [voice](../getting-started/voice.md#speaking-replies-aloud).

Enabling either half needs a binary built with the `audio-capture` feature,
which is on by default and covers both the microphone and the speaker. Built without it, archon says so at startup and runs with voice
disabled rather than starting a pipeline that records silence — which is what
it used to do. On Linux the feature needs `libasound2-dev` at build time;
`scripts/install-system-deps.sh` installs it.

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `false` | Spawn voice capture → STT pipeline. OFF by default — typing is the primary input. |
| `device` | `"default"` | Audio input device name. `"default"` = system default mic. An unknown name is an error naming the devices that do exist, not a silent fall back to the default — recording the wrong room is worse than not starting. |
| `vad_threshold` | `0.02` | Voice activity detection RMS floor. A recording whose loudest moment is below this is discarded untranscribed. Higher = stricter (suppresses ambient noise but may clip soft speech); lower = more permissive. The `/voice` overlay draws the measured peak against this number, so a discarded recording says why it was discarded. |
| `stt_provider` | `"openai"` | STT backend: `"openai"` (Whisper API), `"local"` (whisper.cpp server), `"mock"` (no-op for testing). |
| `stt_api_key` | `""` | OpenAI API key for Whisper. Prefer setting `OPENAI_API_KEY` env var or putting it in `config.local.toml`. |
| `stt_url` | `"https://api.openai.com"` | API endpoint. Override for local whisper.cpp HTTP server. |
| `hotkey` | `"ctrl+v"` | Reported by `/voice` and nothing else. The TUI binding is fixed at `Ctrl+V`, so setting this to something else changes what `/voice` prints and not what the keyboard does. It defaulted to `"ctrl+shift+v"` until v1.9.3 — a key that had never been bound. |
| `toggle_mode` | `false` | `false` = push-to-talk: one press records for a 2s window and finalises itself (it does not detect the key being held). `true` = toggle: press once to start, again to stop. |
| `speak` | `false` | Read replies aloud. Independent of `enabled` — listening and speaking are separate devices. `Ctrl+P` toggles it live; `/voice speak on\|off` does the same by typing. |
| `tts_provider` | `"kokoro"` | `"kokoro"` or `"openai"`. Both talk `/v1/audio/speech`, so this names the intent; `tts_url`, `tts_model` and `tts_voice` are what actually differ. |
| `tts_url` | `"http://127.0.0.1:8880"` | Speech endpoint. The default is a local `kokoro-fastapi`. |
| `tts_model` | `"kokoro"` | Model the endpoint expects. `tts-1` or `gpt-4o-mini-tts` at OpenAI. |
| `tts_voice` | `"af_heart"` | Kokoro ships `af_heart`, `af_bella`, `af_nicole`, `am_michael`, `bf_emma`; OpenAI has `alloy` and friends. Not validated locally — an unknown name comes back as an error naming it. |
| `tts_api_key` | `""` | Only a hosted endpoint needs one. Prefer `config.local.toml`. |

---

## `[web]`

Browser-based workbench. The frontend is embedded in the `archon` binary from
`web/dist`; normal users do not need a separate Node/Vite install.

```toml
[web]
port = 8421
bind_address = "127.0.0.1"
open_browser = true
max_body_bytes = 67108864
```

| Field | Default | What / Why |
|---|---|---|
| `port` | `8421` | TCP port for `archon web`. |
| `bind_address` | `"127.0.0.1"` | Bind address. `"127.0.0.1"` = local only (safe default). `"0.0.0.0"` = network-accessible (only if you also configured TLS + auth). |
| `open_browser` | `true` | Auto-open browser to the web UI URL on `archon web`. Disable for headless / CI deployments. |
| `max_body_bytes` | `67108864` | Maximum HTTP request body size for mutating web APIs such as `/api/chat/submit`. |

Run `archon web` from the project root you want to inspect. For a blank
project, initialise the directory first with `scripts/archon-init.sh`; the web
workbench does not create project scaffolding. See
[Web workbench](../operations/web-workbench.md) for the tab guide and safety
model.

---

## Workspace policy

Runtime gates live in `.archon/policy.toml`, not `config.toml`. The repo and `archon-init.sh` templates include every current policy field, except the [settings that name a program](../policy.md#settings-that-name-a-program), which a workspace policy may not hold:

```toml
[policy.network]
default = "deny"
allow_cloud_vlm = false
allow_web_strategy_agents = false
allow_mcp_server_exposure = false

[policy.workers]
ocr = "allow-local"
embedding = "allow-local"
vlm = "deny"
web_fetch = "deny"

[policy.gametheory]
max_agents_per_council = 12
max_cost_usd = 20.0
enable_tier11 = false
allow_web_tools = false

[policy.learning]
auto_apply_low_risk = false
autonomous_apply = false
autonomous_max_risk = "Low"
autonomous_min_evidence = 3
autonomous_max_recent_incidents = 4
require_approval_for_prompt_changes = true
require_approval_for_blocking_gates = true
require_approval_for_network_changes = true

[policy.world_model]
allow_third_party_embeddings = false
allow_llm_labeler = false
allow_behavior_changes = false
allow_embedding_cache = false              # fail-closed; set true to enable eval embedding cache persistence
allow_world_model_raw_text_storage = false # fail-closed; named distinctly from reasoning_quality.allow_raw_text_storage
allow_eval_background_jobs = false         # fail-closed; reserved for background eval worker wiring

[policy.web]
allow_mutating_actions = false
allow_file_uploads = false
allow_pipeline_controls = false
allow_model_training_actions = false
allow_corpus_open_paths = false

[policy.docs.vlm]
enabled = false
mode = "disabled" # disabled | local | cloud | hybrid
provider = "disabled" # disabled | ollama | gemini | anthropic | openai-compat
allow_cloud = false
require_user_confirmation_for_cloud = true

[policy.docs.vlm.ollama]
endpoint = "http://localhost:11434"
model = "gemma4:e4b"
timeout_secs = 120

[policy.docs.vlm.gemini]
api_key_env = "GOOGLE_API_KEY"
model = "gemini-3-flash-preview"
endpoint_base = "https://generativelanguage.googleapis.com/v1beta"
rpm_limit = 12

[policy.docs.vlm.anthropic]
model = "claude-sonnet-4-6"

[policy.docs.vlm.openai_compat]
endpoint = "http://localhost:1234/v1"
model = "google/gemma-3-12b-it"
api_key_env = "OPENAI_API_KEY"
timeout_secs = 120
max_tokens = 8192
temperature = 0.2

[policy.docs.pdf]
extract_embedded_images = true
min_image_dimension = 200
min_image_bytes = 4096
vlm_per_page_image = true
render_text_pdf_pages = false
image_enrichment_workers = 1

[policy.docs.retrieval]
exact_weight = 0.45
semantic_weight = 0.55
```

Local VLM requires `policy.docs.vlm.provider = "ollama"` and `policy.workers.vlm = "allow-local"`. Cloud VLM requires `policy.workers.vlm = "allow-cloud"`, `policy.docs.vlm.allow_cloud = true`, and `policy.network.allow_cloud_vlm = true`.

World-model cloud embeddings require both config and policy:
`learning.world_model.embeddings.allow_third_party = true`,
`policy.world_model.allow_third_party_embeddings = true`,
`policy.workers.embedding = "allow-cloud"`, and
`policy.network.default = "allow"`. LLM-assisted world-model labeling requires
`policy.world_model.allow_llm_labeler = true`.

JEPA eval pipeline policy gates (all fail-closed by default):

| Policy key | Default | Description |
|---|---|---|
| `policy.world_model.allow_embedding_cache` | `false` | Enables eval embedding cache persistence. Also requires `jepa.eval.cache_enabled = true`. |
| `policy.world_model.allow_world_model_raw_text_storage` | `false` | Allows raw text storage in the world-model corpus. Named distinctly from `reasoning_quality.allow_raw_text_storage`. |
| `policy.world_model.allow_eval_background_jobs` | `false` | Reserved gate for background eval workers. v1.3.2 still rejects `--background` with a clear deferral error even when this is true. |

Browser workbench actions require `[policy.web]` gates. The global
`policy.web.allow_mutating_actions` gate must be true, and the matching
action-family gate must also be true. World-model training or promotion
actions additionally require `policy.world_model.allow_behavior_changes =
true`; otherwise the web action evaluator denies the request even if the web
action-family gate is enabled.

Reasoning-quality LLM critique requires both config and policy:
`learning.reasoning_quality.critic.allow_llm = true`,
`policy.reasoning_quality.allow_llm_critic = true`, and
`policy.reasoning_quality.allow_critic_cloud_data_flow = true` when the active
provider is classified as cloud-hosted. Raw text persistence requires
`policy.reasoning_quality.allow_raw_text_storage = true`; otherwise Archon
stores redacted excerpts, hashes, and entity keys only.

PDF ingest uses `[policy.docs.pdf]` to decide whether to extract embedded
images with `pdfimages`, the minimum size filter for icons/decorations, whether
PDF-derived images should receive VLM descriptions, and whether native-text PDFs
should also be rendered page-by-page. `image_enrichment_workers` controls
bounded OCR/VLM image enrichment parallelism inside a single PDF. Keep it at `1`
for the safest default; use `2-4` when a configured VLM provider can tolerate
concurrent calls. Archon still serializes document-store writes after worker
results to avoid CozoDB lock contention.

See [Policy](../policy.md) and [VLM Image Descriptions](../integrations/vlm.md) for the full operator guide.

---

## Authentication & secrets

Credentials are NOT in `config.toml`. archon-cli reads Anthropic credentials in this order:

1. `~/.archon/.credentials.json` (from `archon auth login --provider anthropic`)
2. `~/.claude/.credentials.json` (deprecated fallback when the Archon file is absent)
3. `ARCHON_OAUTH_TOKEN` / `ANTHROPIC_AUTH_TOKEN` env vars
4. `ANTHROPIC_API_KEY` / `ARCHON_API_KEY` env vars

If you must pin credentials in TOML, use `<workdir>/.archon/config.local.toml` (gitignored by convention). Never commit secrets to `config.toml` or `.archon/config.toml`.

See [env-vars](env-vars.md) for the full credential resolution.

Gemini VLM credentials are separate: set `GOOGLE_API_KEY` or run
`archon auth login --provider google`, which stores `googleApiKey` in
`~/.archon/.credentials.json` without overwriting Anthropic or Codex entries.

Codex OAuth credentials are also kept out of TOML. Run
`archon auth login --provider openai-codex`, then set
`[llm].provider = "openai-codex"` when you want chat, pipelines, or hybrid
retrospectives to use the Codex provider.

---

## Local LLMs and proxies

archon-cli speaks to any Anthropic-compatible endpoint via `ANTHROPIC_BASE_URL` or `[api] base_url`.
Use a full `/messages` endpoint or a provider base URL; base URLs are expanded
to `/v1/messages`.

### DeepSeek Anthropic API

DeepSeek's agent-tooling guidance recommends its Anthropic-compatible endpoint
for Claude Code-style agents because it preserves the Anthropic Messages tool
shape. Use `provider = "anthropic"` with a DeepSeek model and base URL:

```toml
[llm]
provider = "anthropic"

[api]
default_model = "deepseek-v4-pro[1m]"
base_url = "https://api.deepseek.com/anthropic"
```

Then set:

```bash
export ANTHROPIC_AUTH_TOKEN="<your DeepSeek API key>"
```

`ANTHROPIC_MODEL` also overrides the main Anthropic-format session model when
set, matching DeepSeek's Claude Code setup style.

### LiteLLM

```bash
pip install litellm
litellm --model ollama/llama3 --port 4000
```

```toml
[api]
base_url = "http://localhost:4000/v1/messages"
```

Or set per-invocation:
```bash
ANTHROPIC_BASE_URL=http://localhost:4000/v1/messages archon
```

### Beta header validation

On first startup, archon sends a cheap probe (Haiku, 1 token) to validate which `anthropic-beta` headers the endpoint accepts, then strips any rejected. Probed headers cache at `~/.config/archon/validated_betas.json`. Run `/refresh-identity` to clear and re-probe — useful when switching endpoints.

---

## Settings layers via CLI

```bash
archon --settings ~/.config/archon/strict.toml         # Add an overlay layer
archon --setting-sources user,project,local            # Restrict which layers load
```

Use `--setting-sources` to debug "where does this value come from?" — restrict to one layer at a time.

---

## Recipes

**"I want a strict review session — read-only, no network, hard cost cap."**
```toml
[permissions]
mode = "plan"

[[permissions.always_deny]]
tool = "WebFetch"
pattern = "*"

[[permissions.always_deny]]
tool = "RemoteTrigger"
pattern = "*"

[cost]
hard_limit = 5.0

[memory.auto_capture]
enabled = false  # don't pollute memory graph during review

[memory.auto_extraction]
enabled = false
```

**"I want fastest, cheapest interactive use — Haiku, no extras."**
```toml
[api]
default_model = "claude-haiku-4-5-20251001"
default_effort = "low"
thinking_budget = 0

[consciousness]
inner_voice = false

[memory.auto_extraction]
enabled = false

[learning.gnn]
enabled = false   # skip embedding enhancement
```

**"I want autonomous agents in a long-running session — let learning compound."**
```toml
[learning.gnn.auto_trainer]
enabled = true              # background retraining on
trigger_new_memories = 25   # fire more often
trigger_elapsed_ms = 7200000  # 2h instead of 6h

[memory.garden]
min_hours_between_runs = 6  # consolidate more frequently
max_memories = 20000        # bigger graph

[session]
auto_resume = true
```

**"I'm running archon-cli for a team — server with auth, TLS, public endpoint."**
```toml
[ws_remote]
port = 8420
tls_cert = "/etc/letsencrypt/live/archon.example.com/fullchain.pem"
tls_key  = "/etc/letsencrypt/live/archon.example.com/privkey.pem"

[web]
bind_address = "0.0.0.0"
open_browser = false
max_body_bytes = 67108864

[permissions]
mode = "plan"               # blocks working-tree mutations by default; TaskCreate, TaskUpdate, and Agent remain explicitly allowed controls
```

---

## `[workflow]`

Workflow runtime behaviour that is not specific to generated workflows.

```toml
[workflow]
write_confinement = false
# repository_root = "/path/to/code-repository"
```

| Key | Default | Description |
| --- | --- | --- |
| `write_confinement` | `false` | Refuse a workflow agent's file writes outside the directories its run declared. The roots come from the host's own `WorkflowV2ProjectArtifactContext` — the declared artifact roots plus the project root — so a deliverable that lives outside the repository stays writable. Off by default, and applies only to declared workflow runs: interactive subagents are never confined by it. |
| `repository_root` | unset | The code repository `workflow decompose` grounds its authors and critics in. Source paths, test names, module layout and every "exists / does not exist" claim are verified there and nowhere else; the project directory keeps only the PRD, the task-set directory and `.mcp.json`. Resolution order: `--repository <PATH>` on the command, then this key, then `[workflow.acceptance_execution].repository`; with none of the three the launch refuses (it never falls back to the working directory). The path must be an existing git checkout — a freshly `git init`-ed empty repository is valid — and a relative path resolves against the working directory. The launch writes `<tasks>/repository.lock` (canonical root, base commit or `unborn`, decomposition run id); a later launch on the same task set refuses a different repository path, and the implementation run uses the recorded root, reporting a moved `HEAD` in its first event. |

Two properties are worth knowing before enabling it.

It confines **nothing** on a run whose host declared no artifact roots, and
says so rather than guessing. Falling back to "the working directory" is what
an earlier attempt did, and that refuses exactly the writes a task exists to
make whenever the deliverable lives outside the tree the agent runs in.

`Bash` is **not** covered. A lexical guard over shell text would be a control
in appearance only; use a sandbox backend (see
[Sandboxing](../security/sandboxing.md)) for a boundary the OS enforces.

## `[workflow.generated]` (Generated Dynamic Workflows)

Controls bounded JS-owned repair and investigation loops in generated
decomposed-PRD workflows. These limits do not control subagent fan-out
concurrency; `[subagent].max_concurrent` remains the authoritative runtime cap.

```toml
[workflow.generated]
max_repair_iterations = 3
max_investigation_iterations = 3
```

| Field | Default | What / Why |
|---|---|---|
| `max_repair_iterations` | `3` | Maximum script-owned semantic repair attempts for malformed or incomplete generated-PRD inventory/evidence before the workflow stops visibly with blocked/needs-review evidence. Valid range: `1..=8`. |
| `max_investigation_iterations` | `3` | Maximum script-owned investigation attempts for missing target files, verification requirements, artifact requirements, or provider/environment evidence before terminal blocked/needs-review reporting. Valid range: `1..=8`. |
| `verification_branch_timeout_secs` | `14400` | Wall-clock a read-only verification or review branch may run. Four hours because a verifier that runs out of clock does not fail honestly — it disappears, and its silence has been observed voiding an already-accepted remediation. Valid range: `300..=86400`. |
| `host_call_timeout_secs` | `7200` | Wall-clock a non-verification host call may run. Valid range: `300..=86400`. |

### SONA-learned values

When `[learning.sona] enabled = true` **and** `pipeline_recording = true`, these
four values are learned per task class from recorded run outcomes rather than
read verbatim. With either toggle off — the default, since `pipeline_recording`
defaults to `false` — the configured value is used exactly as written.

Even with learning on, the configured value is what a run gets until that
`(task class, parameter)` key has at least five recorded outcomes; there is no
exploration. A learned value is clamped into a range narrower than the validated
one (`max_*_iterations` to `2..=6`, `verification_branch_timeout_secs` to
`7200..=28800`, `host_call_timeout_secs` to `1800..=14400`), and
`verification_branch_timeout_secs` is then raised if needed so that it is never
below `host_call_timeout_secs`. The timeout budgets are a ratchet: recorded
evidence can only lengthen them.

A run that got a learned value says so in its output and records the reason in
`.archon/workflows/<run-id>/v2/generated-metadata.json` under
`tuning_decisions`, with the baseline, the applied value, the weight and the
observation count.

---

## `[workflow.write_coordinator]` (PRD-012 — Parallel Implementation Fanout)

Controls the Write Coordinator that runs implementation fan-out items in
isolated git worktrees and applies their patches back under a repository write
lock. See [Workflow Write Coordinator](../operations/workflow-write-coordinator.md)
for the full operational model. All keys default, so a config without this block
behaves as if every default were set.

```toml
[workflow.write_coordinator]
enabled = true
retain_success_worktrees = false
retain_failed_worktrees = true
max_patch_bytes = 10485760
max_file_bytes = 1048576
fail_on_undeclared_write = true
allow_dirty_canonical_repo = true
```

| Field | Default | What / Why |
|---|---|---|
| `enabled` | `true` | Master switch. When `false`, implementation fan-out stays serial (`serial_fallback (feature_disabled)`). |
| `retain_success_worktrees` | `false` | Keep per-item worktrees after a successful apply (debugging aid). |
| `retain_failed_worktrees` | `true` | Keep per-item worktrees after a failed item so the failure can be triaged. |
| `max_patch_bytes` | `10485760` | Reject a single item's patch larger than this many bytes (`WC-ERR-PATCH-TOO-LARGE`). Runtime byte budget, not the 500-line code-hygiene rule. |
| `max_file_bytes` | `1048576` | Reject any single changed/untracked file larger than this many bytes (`WC-ERR-FILE-TOO-LARGE`). |
| `fail_on_undeclared_write` | `true` | Reject pre-launch when an implementation fan-out item declares no per-item targets (`WC-ERR-MISSING-TARGETS`). Set `false` to allow them at the cost of forced serial scheduling. |
| `allow_dirty_canonical_repo` | `true` | Allow coordination even when the canonical repo has uncommitted changes (they are reproduced in each item's worktree). |

---

## See also

- [Environment variables](env-vars.md) — `ARCHON_*` and `ANTHROPIC_*` overrides
- [CLI flags](cli-flags.md) — flag-based overrides at runtime
- [Permissions](permissions.md) — `[permissions]` deep dive
- [Identity & spoofing](../integrations/identity-spoofing.md) — `[identity]` deep dive
- [Learning systems](../architecture/learning-systems.md) — `[learning.*]` deep dive
- [TUI customization](../operations/tui-customization.md) — themes, vim mode, keybindings
- [Cost, effort, fast mode](../operations/cost-effort.md) — `[cost]`, `[api]`, `--fast`
- [Memory garden](../operations/session-management.md) — `[memory.garden]` operational details
