# Web workbench

The Archon web workbench is a browser interface for inspecting and operating
the same local project state that the CLI and TUI use. It is not a separate
service, SaaS dashboard, or cloud UI. It is served by `archon web` from the
embedded `web/dist` assets inside the `archon` binary.

Use it when you want a visual control room for memory, learning, corpus data,
world-model state, reasoning-quality events, pipelines, metrics, and evidence
relationships without remembering every slash command.

## Launch

Run from the project root you want to inspect:

```bash
archon web --port 8421 --bind-address 127.0.0.1
```

By default Archon opens `http://localhost:8421`. Use `--no-open` when running
under WSL, SSH, or another environment where you want to open the URL manually:

```bash
archon web --no-open
```

For a blank project, initialise the directory first:

```bash
mkdir -p ~/projects/my-archon-project
sh /path/to/archon-cli/scripts/archon-init.sh \
  --target ~/projects/my-archon-project \
  --archon-cli-repo /path/to/archon-cli
cd ~/projects/my-archon-project
archon web
```

There is no per-project web install step. Normal users do not need Node.js,
Vite, or `npm install`; those are only needed when developing the web UI itself.

### Attached mode: `/web` from inside a session

`archon web` is a **separate process**, and that is not a detail — it decides
what the dashboard can ever show you. The registry of running agents holds live
`JoinHandle`s and `CancellationToken`s, which do not cross a process boundary at
any price, so a standalone workbench cannot report what the agents in your TUI
session are doing regardless of what is recorded for it.

Typing `/web` inside the TUI starts the same server **in that process**:

```
/web            # port 8421
/web 9000       # a different port
/web status     # is one running, and where
/web stop       # stop it (it also stops when the session ends)
```

Two differences from standalone, both deliberate:

- **The agent panel is populated**, because the registries are in reach. It
  reports every agent this session spawned.
- **The chat tab is not constructed.** The TUI is already serving the
  conversation, and a second independent chat beside the one you are watching
  means two histories in one session with nothing saying which you are reading.

Everything sourced from the project's own state — memory, corpus, world model,
pipelines, the agent task board — works identically in both modes, because it
lives in the database rather than in process memory.

Attached mode binds loopback only and issues no bearer token, matching what
`archon web` does on a localhost bind.

## Configuration

The web workbench uses the normal Archon config layers:

```toml
[web]
port = 8421
bind_address = "127.0.0.1"
open_browser = true
max_body_bytes = 67108864
```

`127.0.0.1` is the safe default. Binding to `0.0.0.0` makes the workbench
network-accessible and causes Archon to create/use a bearer token. Use that only
behind a trusted network boundary or reverse proxy.

`max_body_bytes` caps mutating web API request bodies, including `/api/chat/submit`.
Bearer-token logout cannot invalidate server-side state because the server does
not keep token sessions; clients must discard the token locally.

## Mental model

The workbench is a visual inspector over local Archon state:

```mermaid
flowchart LR
    Browser["Browser workbench"]
    Server["archon web server"]
    Project["Project .archon/"]
    UserState["User Archon state"]
    Binary["Embedded web/dist assets"]

    Browser --> Server
    Server --> Binary
    Server --> Project
    Server --> UserState
    Project --> Corpus["docs corpus / KB / evidence"]
    Project --> Agents["project agents / skills / policy"]
    UserState --> Sessions["sessions / activity logs"]
    UserState --> Memory["memory / learning / self-trust"]
    UserState --> World["world model / reasoning quality"]
```

Most pages are inspection-first. Mutating operations are exposed through typed
action previews and policy gates rather than direct unchecked buttons.

## Tabs

### Overview

![The Overview tab](../images/web/overview.png)

The overview tab shows runtime posture:

| Area | Shows |
|---|---|
| Runtime | version, bind address, auth posture, asset mode |
| Features | which web surfaces are enabled |
| Stores | high-level status for memory, world model, corpus, pipelines |
| Live snapshot | bounded event snapshot from the web live event manager |

Use this as the first place to confirm that the browser is connected to the
right Archon process and project directory.

### Task Board

![The Task Board tab](../images/web/task-board.png)

The task board tab shows what agents have raised for each other: the
`board_items` rows, as a board.

**A running workflow does populate it, as notes.** Every stage branch raises a
board item on the run's own partition when it dispatches and closes it when it
unwinds, so the board fills as the run proceeds. Those items are `note` kind
deliberately: the drain gate refuses a run that still owns an unresolved
**issue**, and a branch closes `in_review` by design, so mirroring branches as
issues would make every run block on itself.

**It is still not a stage progress view.** A note says a branch was dispatched
and how it ended, not where the stage is; the per-stage detail and the agents
themselves are on the **Workflows** tab. The board's other connection to a
workflow is the drain gate, which reads the partition at the run's terminal
point and refuses to accept a final report over anything outstanding.

| Area | Shows |
|---|---|
| Run selector | every run with items, most recently touched first |
| Stat tiles | total and per-status counts for the selected run |
| Columns | one per status, in lifecycle order, each card carrying title, evidence, acceptance, who raised it, who holds it |
| Recent activity | the run's status transitions — actor, from, to, round, note |

**Unlike the Overview tab's agent panel, this works in standalone mode.** The
agent panel reads in-process registries holding `JoinHandle`s, which cannot
cross a process boundary. The board is in the memory database, so any process
that can open that database sees the same rows.

Three things the cards deliberately do not show, because there is no field
behind them: priority, progress percentage, and due dates. The chip is `kind`
(an **issue** is work that must happen, a **note** is context) and the badge is
`round`, the attempt counter.

All eight statuses get a column rather than being grouped into a tidier five.
The distinctions are load-bearing: the drain gate does not count `escalated` as
done, and `resolved`, `promoted` and `declined` are three different endings.

The tab is read-only — every route behind it is a `GET`. The board is written
from two directions: by agents, through `BoardRaise`, `BoardClaim` and
`BoardResolve`; and by the host, when a workflow stage branch is dispatched
through either of the two V2 lifecycle paths. See
[agent task board](../architecture/agent-task-board.md) for the design and
[multi-agent handoffs](../cookbook/multi-agent-handoffs.md) for how agents use
it.

### Chat

![The Chat tab](../images/web/chat.png)

The chat tab is the browser entry point for web-session interaction. It records
submitted messages locally under the Archon web ledger, restores recent saved
turns when the page is opened again, and validates attachment metadata through
the upload policy API. The full TUI agent turn loop remains the richer
provider/tool execution surface.

Current foundation behaviour:

| Area | Shows |
|---|---|
| Conversation shell | prompt area, recent saved turns, pending assistant state, and local web-session responses |
| Attachments | file picker, upload-intent validation, accepted attachment chips, stored-upload status, the docs id the file was ingested as, and what failed |
| Auth state | whether the web session is loopback or token-protected |
| History | last saved turns loaded from the web chat ledger, with a refresh control |

When uploads are enabled by policy, attachment metadata is checked before the
file is accepted. Uploads do not bypass normal tool, file, or policy gates.

An attachment that reached the docs store reports the id it was ingested as, and
the submitted message renders it as "ingested as `<id>`". The id is absent when
the file was never ingested — rejected by policy, or the ingest failed — and
absent is spelled as absent rather than as an empty string, so the UI can tell
"no answer" from a real one. Until this was returned, the id existed only inside
the model's prompt.

An attachment whose ingest failed, or whose index or layers failed after the
ingest, shows the failure beside its name. When the PDF environment is missing
the turn stops: the message is not sent, and the chat names the install step
once ([what a failure does](../ingestion/native-extraction-resolution.md#a-file-attached-in-the-web-chat)).

Submitted web-chat messages are appended to
`~/.archon/web/chat.messages.jsonl` for auditability. The browser calls
`GET /api/chat/history` on page load to restore the latest ledger rows and uses
`POST /api/chat/submit` for new turns. A web turn has a bounded timeout; if the
live session does not complete in time, Archon cancels the in-flight dispatcher
turn and reports the failure in the transcript instead of leaving the composer
stuck forever.

### Terminal

![The Terminal tab](../images/web/terminal.png)

The real TUI, in the browser. The server spawns `archon` under a pseudo-terminal
and streams its bytes to xterm.js over a WebSocket; keystrokes go back the same
way. Because it is terminal emulation rather than a reimplementation, everything
the TUI can do works here — slash commands, permission prompts, `/model`,
`/agents` — and it needs no upkeep as the TUI changes.

| Area | Shows |
|---|---|
| Pane | a live `archon` session, sized to the pane and resized through the PTY |
| Status | connecting / connected / ended, with the close reason when one ends |
| Drop target | drag a file anywhere on the pane to attach it |

**It is a new session, not the one you launched the workbench from.** Archon does
not own the terminal it was started in — your shell does — so there is no
existing stream to join. Closing the tab kills the process.

Dropping a file uploads it to a staging directory and types `@<path>` at the
prompt, which is the TUI's own attachment convention (the same string the
`/files` picker inserts). The upload obeys the normal upload policy.

Two hard requirements, neither of them a default:

- **Loopback only, unconditionally.** A non-loopback bind removes the route
  outright, including under
  `unsafe_allow_unauthenticated_nonlocal_bind_for_cli`. That flag exists to put
  a read-only workbench on a trusted network, and must not silently become
  remote code execution.
- **Its own policy flag**, `policy.web.allow_web_terminal`, never
  `allow_mutating_actions`. Ingesting a document and running arbitrary commands
  are not the same risk.

When either says no the route is not registered at all and the path 404s, rather
than a handler returning 403 — a shell should not look like something one flag
away from being unlocked. The nav entry is hidden in that case.

### Corpus

![The Corpus tab](../images/web/corpus.png)

The corpus tab lets you interact with the material created by `/docs`, `archon
docs ...`, `/kb`, and related document-ingest workflows.

| Area | Shows |
|---|---|
| Roots | repository docs, `.archon/docs`, `.archon/docs/inbox`, `.archon/docs/images`, and other configured roots |
| Source list | path, type, size, excerpts, match scores |
| Preview | safe text preview, or a rendered PDF, for files inside allowed corpus roots |
| Search | bounded ranked keyword search over source names, paths, and preview chunks |
| Chunk hits | line start, excerpt, score, and embedding/index hint |

The browser preview is read-only and rooted. It refuses paths outside the known
corpus roots.

**PDFs render in the browser.** The preview response carries a `preview_mode` of
`text`, `pdf` or `unsupported`. That enum is what decides the client's render
path; `preview_available` remains beside it, but on its own a boolean could only
ever say text or nothing, which is what made a PDF report as unpreviewable while
its own chunks were being returned as search hits. A `pdf` preview carries no
`content`: the
bytes come from `GET /api/corpus/source/bytes`, served with `nosniff`,
`no-store`, an attachment disposition and its own `default-src 'none'; sandbox`,
and the client fetches them into the renderer rather than navigating to the URL.
Reads are capped and still pass the corpus-root containment check.

The renderer is contained on purpose, because we render documents users ingest
from arbitrary URLs. PDF.js runs with `enableScripting: false` and
`enableXfa: false`, every page renders with annotations disabled, and the shell
is served under a CSP whose `script-src` is exactly `'self'` and
`'wasm-unsafe-eval'` — the latter for the JPX and JBIG2 decoders, and it does
not permit `eval` — with `object-src 'none'` closing the browser's own plugin
PDF path. The whole PDF.js runtime is a local asset, so nothing reaches for a
CDN the CSP would then block. A binary that is neither text nor PDF renders the
server's stated reason rather than a placeholder.

Full ingestion still happens through the CLI/TUI:

```bash
archon docs ingest .archon/docs/inbox
archon docs index --all
archon docs search "known phrase" --mode hybrid
```

### Ingest

![The Ingest tab](../images/web/ingest.png)

Everything that puts material into the stores, and the controls for the queue
that indexes it.

| Area | Does |
|---|---|
| Upload | file picker and drop zone; stores the file and fills in its path |
| Documents and KB sources | ingest a path or URL into the document store, a KB, or run the KB graph pass |
| Video evidence | ingest video with frame, ASR and VLM options |
| Create KB | name and scope a new knowledge base |
| Store items | documents, videos and KBs, with a delete control on documents |
| Recent ingest runs | status, command and output tail for each web-triggered run |
| Semantic index | pending / leased / indexed / failed counts, plus pause, resume, cancel and retry-failed |

Upload exists because ingest takes a path, which is fine when the file is on the
machine running Archon and tedious when it is on the machine running the
browser. It **produces** a path rather than being a second ingest route: the
file is stored, the path is filled into the form, and the existing pipeline runs
unchanged.

**Deleting a document is permanent and has its own policy flag.**
`policy.web.allow_document_deletion` is deliberately not implied by
`allow_file_uploads` — an operator who wanted drag-and-drop has not asked for a
delete button on every row. The confirmation names what goes (chunks, pages,
artifacts) because a prompt that only asks "are you sure?" gives you nothing to
be sure about. Deletion drops the source registration along with the derived
evidence, which is what allows the same bytes to be ingested again afterwards; a
delete that left that row behind would make the document vanish from every view
while re-ingesting it reported `Skipped: 1 duplicates` forever.

Pause and cancel also release the job's leases. A leased chunk whose owner has
stopped is otherwise stranded: not pending, so no worker takes it, and not
indexed, so nothing reports it missing.

### Memory

![The Memory tab](../images/web/memory.png)

The memory tab surfaces learning and memory state that would otherwise require
multiple slash commands.

| Area | Shows |
|---|---|
| Signals | sessions, reasoning-quality store, self-calibration, proposal stores |
| Memories | recent memory rows and rule-like records |
| LearningEvents | governed learning events and correction-linked rows |
| Behaviour proposals | pending proposal previews |
| Trust deltas | self-trust and calibration rows |
| Filters | graph-style filtering across memory, events, proposals, and trust rows |

Buttons that inspect behaviour proposals use dry-run action previews. They do
not apply behaviour changes unless policy and confirmation gates allow that
action.

### Cognitive

![The Cognitive tab](../images/web/cognitive.png)

The executive loop: situation classification, candidate plans, policy-gated
scoring, and the decision and reflection ledgers it writes.

| Area | Shows |
|---|---|
| Executive state | whether the loop is enabled, and its last tick |
| Decisions | recent decision ledger rows |
| Reflections | recent reflection rows |
| Proposals | behaviour proposals awaiting approval |

Read-only. Approving a proposal is a mutating action and goes through the
behaviour-proposal gate.

### World

![The World tab](../images/web/world-model.png)

The world tab inspects the local world model and its reasoning-quality bridge.

| Area | Shows |
|---|---|
| Root and ledgers | world-model store, advisor events, trace ledgers |
| Signals | cold-start state, candidate store, active pointer, reasoning bridge |
| Advisor events | fail-open prediction status and unavailable reasons |
| Candidates | candidate checkpoint rows and promotion-gate details |
| Predictions | persisted prediction/outcome previews |
| Reasoning rows | reasoning-quality events that feed world-model traces |
| Shadow reports | shadow-mode precision/report artifacts |

Promotion and rollback controls are surfaced as dry-run action previews. The
world model remains advisory unless subsystem policy allows behaviour-changing
use.

### JEPA

![The JEPA tab](../images/web/jepa.png)

The world model's training and promotion lifecycle, separate from the World tab
because this is about *the model*, not its predictions.

| Area | Shows |
|---|---|
| Candidates | trained candidates and their state (evaluate / shadow / promoted / rolled back) |
| Eval gates | which gates a candidate passed or failed |
| Accelerator parity | Metal and CUDA backend availability and agreement |

### Pipelines

![The Pipelines tab](../images/web/pipelines.png)

The pipeline tab is a control-room view for `/archon-code`, `/archon-research`,
`/gametheory`, and declarative pipeline runs.

| Area | Shows |
|---|---|
| Stages | swimlane-style stage families such as intake, implementation, verification, research |
| Agents | specialist names, responsibilities, paths, status |
| Runs | recent pipeline session ids, family, status, updated time |
| Artifacts | report/audit/output files with tails |
| Live activity | recent activity JSONL summaries from session logs |

Pipeline buttons must go through the web action envelope and subsystem policy
gates. The page is designed to make stage state and output visible before an
operator acts.

### Workflows

![The Workflows tab](../images/web/workflows.png)

Dynamic workflow runs — the `/workflow` planning, running and resume surface.

| Area | Shows |
|---|---|
| Runs | recent workflow runs, most recent first |
| Stages | per-run stage state and agent assignment |
| Generated calls | the calls the run's script produced |
| Agent details | agents that have **finished** and written output — see below |
| Artifacts | what each stage produced |
| Events | the run's event stream, tailed live |

**"Agent details" is not a live view, and the empty state is misleading.** It
reads `<run>/agent-outputs/` from disk (`archon-workflow`'s `agent_views`), so an
agent that is still running has written nothing and does not appear. Mid-run the
panel says *"No agent records for this run"* while agents are visibly working in
the TUI. Entries arrive as stages complete.

For what is running **now**, use the Overview tab's agent panel. That reads the
in-process registries and shows live agents, including workflow stage agents,
whose ids carry the run — `wf-<run-id>-stage-<stage>-…`. The two panels answer
different questions and neither is a substitute for the other:

| Question | Panel | Source |
|---|---|---|
| What is running right now? | Overview → agents | `BACKGROUND_AGENTS` / `TASK_MANAGER`, in-process |
| What did this run's agents produce? | Workflows → Agent details | `<run>/agent-outputs/` on disk |

The Overview panel needs **attached mode** (`/web` from inside the session).
A standalone `archon web` cannot read those registries at any price, so it shows
nothing there — confirm which you have with
`curl -s localhost:8421/api/agents/live`, whose `attached` field says so
directly. `/api/status` does **not** carry that field.

Pipeline-style controls (pause, resume, cancel) require
`policy.web.allow_pipeline_controls` in addition to the global mutation gate.

### Metrics

![The Metrics tab](../images/web/metrics.png)

The metrics tab shows operational health.

| Area | Shows |
|---|---|
| Web bundle | embedded asset count and size |
| Performance targets | tab/event/search target values |
| Queue depth | action audit, reasoning event, and world advisor ledgers |
| Store health | sessions, memory, world model, reasoning-quality, web dist |
| Provider runtime | request/error/retry/token/cost/latency aggregates from provider runtime events |
| Event tails | recent web, reasoning, world, and provider events |

Provider cost and latency are shown only when those fields exist in the runtime
event payload. If the provider runtime did not record cost or latency, the UI
shows that honestly as unavailable rather than guessing.

### Settings

![The Settings tab](../images/web/settings.png)

The settings tab is intentionally bounded.

| Area | Shows |
|---|---|
| Theme | dark/light toggle |
| Accent | fixed accent swatches |
| Density | compact/comfortable mode |
| Theme profile | export/import JSON persisted at `~/.archon/web/theme-profile.json` |
| Policy posture | read-only display of web-facing policy state |

The web UI does not provide a general policy editor. Policy remains TOML-based
and reviewable in the normal config files.

### Evidence Graph

![The Evidence Graph tab](../images/web/evidence.png)

The evidence graph shows how major local data families relate. Source nodes
and aggregate counts are derived from the local filesystem and scanned corpus
text; the graph does not invent chunk/claim counts from fixed multipliers.
Claim and evidence counts are deterministic text-marker counts until a richer
indexed evidence graph is available.

| Node family | Meaning |
|---|---|
| Docs / KB | ingested files and knowledge-base material |
| Chunks | searchable document spans |
| Claims / Evidence | extracted or cited assertions and provenance |
| Memory / LearningEvents | durable learning rows |
| Reasoning quality | visible claim/evidence and correction events |
| World model | trace rows, candidates, predictions |
| Sessions / Pipelines / Artifacts | runtime work and outputs |

The graph uses a node/edge budget. If the corpus grows beyond the render budget,
the server should degrade through clustering or refuse the render with an
explicit message rather than freezing the browser.

## Action safety

The web workbench uses a typed action envelope for mutating operations:

| Field | Purpose |
|---|---|
| `actionId` | stable action identity |
| `actionKind` | operation family, such as `world.candidate.promote` |
| `dryRun` | preview without applying |
| `payloadSummary` | human-readable target |
| `confirmationToken` | confirmation when required |

Policy is composed as an AND gate:

1. the web action policy must allow the action;
2. the subsystem policy must allow the action;
3. confirmation must be present when required.

Dry-run previews are safe to use for inspection. They still write audit rows so
operators can review what was attempted.

The default `[policy.web]` posture is inspect-only:

```toml
[policy.web]
allow_mutating_actions = false
allow_file_uploads = false
allow_pipeline_controls = false
allow_model_training_actions = false
allow_corpus_open_paths = false
```

Set the global gate and the specific action-family gate to enable a browser
operation family. Model-training and checkpoint-promotion actions also require
`policy.world_model.allow_behavior_changes = true`.

## Security posture

| Deployment | Recommended posture |
|---|---|
| Local laptop | `bind_address = "127.0.0.1"` |
| WSL | use `--no-open` if browser auto-launch does not cross the WSL boundary |
| LAN/shared server | bind non-loopback only with bearer-token handling and a trusted network boundary |
| Internet-exposed | do not expose directly; put behind a hardened reverse proxy and review permissions |

The web workbench can expose sensitive local project state: paths, session
summaries, corpus excerpts, reasoning-quality events, provider runtime status,
and pipeline artifacts. Treat it like access to the local Archon workspace.

## Development mode

Only contributors working on the web UI need Node.js.

```bash
cd web
npm install
npm run dev
```

Production builds are embedded:

```bash
cd web
npm run typecheck
npm run build
cd ..
cargo build --release --bin archon
```

The frontend uses React, Vite, generated TypeScript DTOs from Rust, Playwright
screenshots, and tab-level lazy loading for heavier graph assets.

## Troubleshooting

| Symptom | Likely cause | Fix |
|---|---|---|
| Browser opens but data looks empty | You launched from the wrong directory | Stop and rerun `archon web` from the project root |
| Blank project has no `.archon/` state | Project was not initialised | Run `scripts/archon-init.sh --target <dir>` |
| `archon web` opens the wrong browser on WSL | auto-open cannot cross host boundary cleanly | Use `archon web --no-open` and open the URL manually |
| Corpus preview refused | path is outside configured corpus roots | ingest/copy the file under `.archon/docs/inbox` or another allowed root |
| Provider metrics are missing | no provider runtime events have been recorded yet | run provider-backed sessions, then refresh metrics |
| Theme import does nothing | invalid bounded theme profile JSON | export a fresh profile, edit only known fields, import again |

## See also

- [Installation](../getting-started/installation.md) — build and project bootstrap
- [Project setup](../getting-started/project-setup.md) — `archon-init.sh` details
- [Remote control](remote-control.md) — WebSocket, SSH, web, and headless modes
- [Configuration](../reference/config.md) — `[web]` and config precedence
- [Data locations](data-locations.md) — persisted state paths
