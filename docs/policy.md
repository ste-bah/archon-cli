# Archon Policy

Archon policy is a TOML gate for features that can change behaviour, use
networked providers, expose services, store raw text, or auto-apply learned
updates.

There is currently no `archon policy` CLI namespace. Policy is loaded by the
feature gates that need it.

## Folder approval

Archon stores permanent approvals in **your** `~/.archon/policy.toml`. Each
approval belongs to one exact, resolved directory. Parent folders, subfolders,
sibling projects and separate worktrees need their own approval. A project
cannot grant trust through its own config or policy, even if you have already
approved that project.

### Approve two folders

Inspect the project files and the programs they name first. In a terminal run
each command separately, substituting your own paths. Use the same operating
system account that will run Archon.

```sh
archon trust add "/path/to/project one"
archon trust add "/path/to/project two"
archon trust list
```

Type `yes` after reviewing each summary. From the project root, `archon trust add`
with no path reviews the current folder. On Windows use a path such as
`archon trust add "C:\Projects\Example"`. A WSL installation reads its Linux
user policy independently.

When you start `archon` interactively in an unknown or changed folder, choose
**p** to save approval, **s** for this process only, or **r** to restrict the
project for this session. Pressing Enter selects restricted mode. Session-only
approval leaves any earlier permanent approval unchanged. Starting a new
process requires a new check.

### Review changes

`archon trust list` reports each saved folder as approved, review required or
unavailable. Run `archon trust add "/path/to/project one"` again to review and
replace its saved approval. The summary identifies added, removed and changed
settings by file and field. Values stay hidden. Inspect the files locally
before accepting. If settings change during review, repeat the review.

| Change | Needs another review |
|---|---|
| Source, tests, PRDs, ordinary documentation, API token budget or image model temperature | No |
| Project hook commands, event definitions, local overrides or agent hooks | Yes |
| MCP server command, arguments, environment, URL, headers or tool policy | Yes |
| API destinations, authentication, provider configuration or credential references | Yes |
| Document model destination, provider, key reference or Marker interpreter, sidecar or URL | Yes |
| The interpreter or script of the native PDF reader, or the video downloader | Yes |
| Project OpenBB interpreter installation, replacement or path change | Yes |

An approval records SHA-256 fingerprints under
`[policy.workspace.trusted_folders]`, keyed by canonical path. Manage these
records with the commands above. They store no raw command arguments or key
values. Review covers settings and the OpenBB interpreter. It does not freeze
every script, dependency or file an approved command might use. An approved
program runs with your account's privileges. Review the code as well.

### Unattended work and revocation

Print mode, workflows and other subcommands never answer the interactive trust
prompt. Without approval, Archon keeps ordinary project settings and user
defaults. It can read tool declarations while planning. It skips unapproved
project hooks, MCP startup and OpenBB probes, and ignores unapproved provider
and document execution settings. Changes block the affected group until review.
Unchanged groups can continue. A workflow that needs a blocked tool may fail
until you approve it. For a trading `--target`, approve the resolved project root.

```sh
archon trust remove "/path/to/project one"
archon trust list
```

Revocation leaves other projects alone. Restart running sessions to stop using
programs or settings loaded earlier. `--bare` and `ARCHON_DISABLE_HOOKS=1`
disable session hooks even for approved projects. `--bare` also skips automatic
MCP startup. Neither option grants trust.

## Locations

For ordinary policy settings, later files take precedence. The user-only
approval records above are read separately. Project execution and provider
settings must match an approval before they can override earlier settings.

1. `/etc/archon/policy.toml`
2. `~/.archon/policy.toml`
3. `<workspace>/.archon/policy.toml`

If no policy file exists, Archon uses default-deny for network, VLM,
game-theory Tier 11, MCP exposure, cloud learning workers, and governed-learning
auto-apply.

### A file that does not load

When a policy file is there but archon cannot read it or it does not parse, archon does not know what the file
forbids. So these do not go on with the default policy. They stop with the same sentence, which names the file:

- `docs ingest`, `docs reprocess`, `docs search`, `docs doctor`, `kb ingest`, `kb reprocess` and `video ingest`
- the tools `DocIngest` and `DocSearch` of a session
- a web chat message with files
- the dashboard, with `archon web` and with `/web`: it does not start

```text
Error: policy failed to load for workspace /work — refusing to fall back to the default policy: policy parse error at /work/.archon/policy.toml: …
```

A link that leads to no file, and a folder that you may not open, are faults too. Only a file that is not there
counts as no policy. Some other commands, among them those of the world model, still go on with the default policy.

### Settings that name a program

A project folder is often somebody else's, so it does not choose which programs archon runs. These settings are
taken from `/etc/archon/policy.toml` and `~/.archon/policy.toml`, and from `<workspace>/.archon/policy.toml` only
while you have approved that folder as it is ([Folder approval](#folder-approval)); the approval records each of them:

| Setting | Program | Variable for the same |
|---|---|---|
| `policy.docs.pdf.pdf_native_python` | the Python that reads PDFs with real text | `ARCHON_PDF_NATIVE_PYTHON` |
| `policy.docs.pdf.pdf_native_script` | the script it runs | `ARCHON_PDF_NATIVE_SCRIPT` |
| `policy.docs.pdf.marker_python` | the Python of Marker | none |
| `policy.docs.pdf.marker_sidecar` | the script of Marker | none |
| `policy.video.acquire.external_downloader_bin` | the video downloader | `ARCHON_YTDLP_BIN` |

Write the full path, in an approved project's file too. The name of a command without a folder, such as `python3.12`, is looked up on the `PATH` and is fine
too, but not for the two scripts. Any other relative path is refused, also in your own file: it would mean
another file in each folder you start archon in. `~` is not expanded.

When `<workspace>/.archon/policy.toml` of a folder that is not approved, or that changed since, has one of these
settings, archon does not use it:

- `docs ingest`, `docs reprocess`, `kb ingest`, `kb reprocess` and a web chat message with files stop because of one of
  the first four, and `video ingest` because of the last. They stop before they open the store, so nothing is ingested
  and no stored document changes.
- `archon docs doctor` lists the setting as `refused`. For the first four it ends with an error.
- Every other command gives one warning and uses the rest of the file.

```text
Error: nothing was ingested and no stored document was changed. /work/.archon/policy.toml: policy.docs.pdf.marker_python is not used: it names a program, and a project folder does not choose which program archon runs unless you approved the folder as it is (`archon trust add`). Delete it from this file. If it is yours, write it in your own policy, /home/you/.archon/policy.toml, with the full path.
```

A value that is already in force, from your own file or built in, is passed over without a word.

On Windows, your own file is `%USERPROFILE%\.archon\policy.toml`; the `/etc` file cannot name a program there.

### Settings that archon does not read

Every table except the older `[vlm]` starts with `policy.`. A table or key that this version of
archon does not read has no effect. Archon warns of it and uses the rest of the file, so one file
can serve several versions of archon. For example, a file with the table `[docs.pdf]` and the
misspelt key `pdf_engine` in `[policy.docs.pdf]` gives:

```text
warning: /work/.archon/policy.toml: this version of archon does not read [docs.pdf] (did you mean [policy.docs.pdf]?), policy.docs.pdf.pdf_engine; the rest of the file is used
```

Each file gives one such line in a run, on standard error and in the log. The terminal interface
writes it before it opens; while it is open, a new warning goes to the log only. `archon docs
doctor` also lists the ignored settings in its report. A wrong value for a setting that archon
does read, such as an unknown `pdf_native_engine`, is still an error.

## Example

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
max_cost_usd = 20.00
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

[policy.cognitive]
enabled = true
allow_autonomous_tick = true
allow_background_daemon = false
allow_tool_suppression = true
allow_jepa_action_scoring = true
allow_self_model_updates = true
allow_autonomous_low_risk_apply = false
max_autonomous_risk = "Low"
require_human_for_prompt_changes = true
require_human_for_policy_changes = true
require_human_for_network_changes = true
require_human_for_blocking_gate_changes = true
store_raw_turn_text = false

[policy.world_model]
allow_third_party_embeddings = false
allow_llm_labeler = false
allow_behavior_changes = false

[policy.web]
allow_mutating_actions = false
allow_file_uploads = false
allow_pipeline_controls = false
allow_model_training_actions = false
allow_corpus_open_paths = false

[policy.reasoning_quality]
allow_llm_critic = false
allow_critic_cloud_data_flow = false
allow_third_party_critic = false
allow_raw_text_storage = false
allow_behavior_proposal_generation = true
allow_session_start_injection = true
allow_trust_updates_during_shadow = false
auto_migrate_reasoning_quality = false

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

## Current Gates

`archon gametheory run --enable-tier11` only enables Tier 11 specialists when
`policy.gametheory.enable_tier11 = true`.

Document VLM descriptions are denied unless `[policy.docs.vlm]` enables a
provider and the matching worker/network policy allows it. Local Ollama requires
`policy.workers.vlm = "allow-local"`. Gemini and Anthropic require
`policy.workers.vlm = "allow-cloud"`, `policy.docs.vlm.allow_cloud = true`, and
`policy.network.allow_cloud_vlm = true`.

PDF image extraction is enabled by default through `[policy.docs.pdf]`, but VLM
calls for those extracted images still require the normal VLM gates.
`pdf_native_engine` chooses the engine that reads PDFs with real text: `"tsv"`
(the default), `"hybrid"` or `"pymupdf"`. The last two need Python packages under
the AGPL-3.0 that archon does not ship; see
[the PDF engines](ingestion/engines.md).
`render_text_pdf_pages = false` means full-page rendering is only used for
scanned/image-only fallback unless explicitly enabled.
`image_enrichment_workers` is clamped to `1..16` and controls OCR/VLM image
workers inside one PDF. Leave it at `1` for conservative runs; use `2-4` only
when the VLM provider quota can absorb concurrent calls.

Document search defaults to hybrid retrieval. `[policy.docs.retrieval]` controls
the exact/semantic weighting used by `archon docs search --mode hybrid`.

The Cognitive Executive Loop is gated by `[policy.cognitive]`. Tool suppression
is intentionally narrow and safe. JEPA/world-model candidate scoring,
SelfModel updates, autonomous ticks, the background daemon, and autonomous
low-risk apply all require explicit policy. Prompt, policy, network, and
blocking-gate changes remain human-review-required by default.
`store_raw_turn_text = false` keeps cognitive records to hashes, labels,
decision ids, verification contracts, and safe lessons.

Video ingest is default-deny through `[policy.video]`. Enable only the source
and processing paths you intend to use. Transcript-only ingest can run without
downloaders; external downloader/browser paths require explicit gates and user
confirmation unless policy says otherwise.

```toml
[policy.video]
enabled = false
allow_youtube = false
allow_direct_urls = false
allow_external_downloaders = false
allow_browser_automation = false
allow_caption_capture = false
allow_cloud_asr = false
allow_cloud_vlm = false
require_user_confirmation_for_download = true
max_duration_minutes = 120
max_download_mb = 2048
max_frames = 500
frame_interval_secs = 10
scene_change_threshold = 0.35
dedupe_threshold = 0.94

[policy.video.acquire]
browser_profile = "default"
po_token_provider = ""

[policy.video.asr]
provider = "whisper-rs"
model = "base"
device = "auto"
vad_stable_timestamps = false
model_cache_dir = ""
model_source = ""
diarization = false

[policy.video.frames]
mode = "scene"
ocr = true
vlm = true

[policy.video.summary]
enabled = false
allow_llm_summary = false
allow_cloud_summary = false
provider = "disabled"
```

Video frame VLM calls require both `[policy.video].allow_cloud_vlm` for cloud
providers and the existing `[policy.docs.vlm]`/worker/network gates. Video
summary is disabled by default and writes one `video_summary` chunk only when
`enabled` and `allow_llm_summary` are true.

For local video ASR, set `[policy.video.asr].provider = "whisper-cpp"` and point
`ARCHON_WHISPER_BIN` at `whisper-cli` when it is not on `PATH`. YouTube ingest
requires both `allow_youtube = true` and `allow_external_downloaders = true`.
Archon runs the `yt-dlp` on the `PATH`; `external_downloader_bin` in your own
policy ([not the project's](#settings-that-name-a-program)) or `ARCHON_YTDLP_BIN` selects another one;
`ARCHON_FFMPEG_BIN` is used by both Archon audio/frame extraction and `yt-dlp`
format merging. When `allow_caption_capture = true`, Archon tries governed
English caption capture before ASR and falls back to `[policy.video.asr]` when
captions are unavailable or unusable.

Governed-learning auto-apply is denied by default. Low-risk updates can only
auto-apply when `policy.learning.auto_apply_low_risk = true`. Fully autonomous
apply is a separate opt-in: `policy.learning.autonomous_apply = true`, bounded
by `autonomous_max_risk`, `autonomous_min_evidence`, and
`autonomous_max_recent_incidents`. `PolicyOverride` changes never self-apply;
prompt, blocking-gate, and network changes still respect their
`require_approval_for_*` gates.

The local world model is advisory by default. Third-party embeddings require
both `[learning.world_model.embeddings].allow_third_party = true` and
`policy.world_model.allow_third_party_embeddings = true`; cloud embedding calls
also require `policy.workers.embedding = "allow-cloud"` and
`policy.network.default = "allow"`. LLM-assisted semantic labeling requires
`policy.world_model.allow_llm_labeler = true`. Any world-model path that can
change runtime behaviour requires `policy.world_model.allow_behavior_changes =
true`; current runtime integrations remain advisory and fail open.

The browser workbench is inspect-only by default. Browser-originated actions
require `policy.web.allow_mutating_actions = true` plus the matching
action-family gate (`allow_file_uploads`, `allow_pipeline_controls`,
`allow_model_training_actions`, or `allow_corpus_open_paths`). World-model
training and checkpoint-promotion actions also require
`policy.world_model.allow_behavior_changes = true`.

Reasoning-quality extraction is local and deterministic by default. Optional
LLM critique requires both `learning.reasoning_quality.critic.allow_llm = true`
and `policy.reasoning_quality.allow_llm_critic = true`. If the active
`LlmProvider` is cloud-hosted, `allow_critic_cloud_data_flow = true` must also
be set. Raw visible-turn text persistence requires
`allow_raw_text_storage = true`; otherwise Archon stores redacted excerpts,
hashes, and redacted entity keys.

## Full State Verification

Policy verification is feature-specific:

| Gate | Trigger | Expected source-of-truth read |
|---|---|---|
| Tier 11 | `archon gametheory run ... --enable-tier11` | routing output shows Tier 11 only when policy allows it |
| VLM | `archon docs ingest <image-or-pdf>` | OCR/VLM rows show local/denied/provider state |
| Hybrid retrieval | `archon docs search <query> --mode hybrid --debug` | debug output shows exact and semantic score components |
| Governed learning | `archon behaviour apply <proposal-id>` | proposal decision and manifest history reflect policy outcome |
| World model | `archon world predict-next ...` | unavailable advisors fail open; behavior-changing use remains disabled unless policy allows it |
| Reasoning quality | `archon reasoning status` | critic/cloud/raw-text gates and dead-letter state match policy |

Keep policy files in source control for project-level gates when possible:

```text
<workspace>/.archon/policy.toml
```
