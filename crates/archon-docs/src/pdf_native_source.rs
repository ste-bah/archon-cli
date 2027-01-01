//! Native-coordinate block source for born-digital PDFs.
//!
//! Runs `scripts/archon_pdf_native_sidecar.py` (the PDF's own glyph positions: no OCR, no GPU)
//! and parses its stdout with the walk the Marker path uses (`archon_ingest_ext::marker::
//! parse_native_json`: Marker-compatible block-tree JSON); its block font sizes and figure
//! placements are read from the same JSON (`pdf_native_parse.rs`). Blocks land in the chunker under
//! `COORD_PDF_NATIVE`: Marker's spatial persistence, its own coord-space string.
//!
//! A sidecar run that fails for one document (exit 3, a crash, a timeout) is not fatal: the
//! caller (ingest_pdf routing) falls back to Marker (if configured) or flat pdftotext text, flagged
//! as a bbox-less fallback for the admissibility gate. Fatal: a missing dependency (exit 4, or an
//! interpreter that does not start), which names the install step and stops the run; a sidecar script
//! not found, or its embedded copy not written, while the extractor is on, named with every
//! place looked, which stops the run too (off stays `Ok(None)`, silent); and a tree with a block of
//! a kind this binary does not know. A reprocess asks for them first ([`NativeRouteCheck`]).

use std::path::{Path, PathBuf};

use archon_ingest_ext::marker::{NativeTreeError, parse_native_json};
use archon_policy::PdfPolicy;

use crate::errors::DocsError;

#[path = "pdf_native_env.rs"]
mod env;
pub(crate) use env::{EQUATIONS_DIR_FAULT, MISSING_ENVIRONMENT, UNREADABLE_TREE};
// Re-exported here so the CLI registers every sidecar variable through one public path.
pub use env::{EQUATIONS_DIR_ENV, ORT_THREADS_ENV, PYTHON_ENV, TIMEOUT_SECS_ENV, VENV_ENV};
use env::{MISSING_DEPENDENCY_EXIT, interpreter, native_timeout};

#[path = "pdf_native_command.rs"]
mod command;

#[path = "pdf_native_probe.rs"]
mod probe;
pub use probe::InterpreterProbe;

#[path = "pdf_native_check.rs"]
mod check;
pub use check::{NativeRouteCheck, native_route_off};
pub(crate) use check::{SCRIPT_FAULT, TEST_PDF_FAULT};

#[path = "pdf_native_parse.rs"]
mod parse;
pub use parse::*;

#[path = "pdf_native_clip_record.rs"]
mod clip_record;
pub use clip_record::CLIPPED_TEXT_RECORD;
use clip_record::relay_lines;

/// Obtains native-coordinate blocks from a born-digital PDF via the Python sidecar.
#[derive(Clone, Debug)]
pub struct PdfNativeSource {
    python: String,
    script: PathBuf,
    engine: archon_policy::PdfNativeEngine,
}

impl PdfNativeSource {
    /// Build from policy. `Ok(None)` when `use_pdf_native_extractor = false` (off, silently); an
    /// error when it is on and no sidecar script is found, naming every place looked, or
    /// `ARCHON_EQUATIONS_DIR` is set to something that is not a folder (naming it).
    ///
    /// The places the script is looked for and their order are stated in one place, the module doc
    /// of `pdf_native_script.rs` (for users: `docs/ingestion/native-extraction-resolution.md`).
    pub fn from_policy(pdf: &PdfPolicy) -> Result<Option<Self>, DocsError> {
        if !pdf.use_pdf_native_extractor {
            return Ok(None);
        }
        env::check_equations_dir()?;
        let script = locate::resolve_script(pdf.pdf_native_script.as_deref())?;
        Ok(Some(Self {
            python: interpreter(pdf)?,
            script,
            engine: pdf.pdf_native_engine,
        }))
    }

    /// The sidecar engine this source runs: the policy's `pdf_native_engine`, `tsv` when the
    /// policy leaves it unset.
    pub fn engine_label(&self) -> &'static str {
        self.engine.as_str()
    }

    /// Run the sidecar for `path` and parse its stdout: blocks, and their font sizes and the figure
    /// placements when the engine wrote them. `Ok(None)` = no text blocks (an image-only PDF); `Err` =
    /// the sidecar failed for this document or crashed (the caller falls back) or, as
    /// `DocsError::Validation` only, its tree is refused or it exited 4 for a missing
    /// dependency — the caller fails the document, and for exit 4 stops the run.
    pub async fn blocks_for(&self, path: &Path) -> SidecarOutcome {
        // One retry when the sidecar dies by a signal: a native crash in MuPDF or
        // onnxruntime hit 1 run in about 2,000 and did not recur, while the fallback it caused
        // (flat text, no boxes) lasts until the next reprocess. A non-zero exit is a real
        // extraction failure and a timeout already bounds the cost: neither is retried.
        match self.run_once(path).await {
            Err(SidecarFailure::Signal(first)) => {
                eprintln!(
                    "Warning: pdf-native sidecar killed by a signal ({first}); retrying once"
                );
                self.run_once(path).await.map_err(|second| match second {
                    SidecarFailure::Signal(s) | SidecarFailure::Other(s) => DocsError::Storage {
                        message: format!("{first}; retry: {s}"),
                    },
                    SidecarFailure::Refused(message) => DocsError::Validation { message },
                    SidecarFailure::Missing(stderr) => self.missing_environment(&stderr),
                })
            }
            Err(SidecarFailure::Other(message)) => Err(DocsError::Storage { message }),
            Err(SidecarFailure::Refused(message)) => Err(DocsError::Validation { message }),
            Err(SidecarFailure::Missing(stderr)) => Err(self.missing_environment(&stderr)),
            Ok(v) => Ok(v),
        }
    }

    async fn run_once(&self, path: &Path) -> Result<Option<NativeRun>, SidecarFailure> {
        self.run_placed(path, |_| {}).await
    }

    /// Runs `cmd`, the sidecar on `path`, and reads what it prints.
    async fn run_command(
        &self,
        mut cmd: tokio::process::Command,
        path: &Path,
    ) -> Result<Option<NativeRun>, SidecarFailure> {
        cmd.kill_on_drop(true);
        // the sidecar dies with archon, however archon ends (Ctrl-C, kill, a crash), where
        // kill_on_drop needs an orderly shutdown; with J sidecars read ahead there would be J orphans.
        #[cfg(target_os = "linux")]
        // SAFETY: the closure runs in the child between fork() and exec() and only calls prctl, which
        // is async-signal-safe and touches no memory of the parent.
        unsafe {
            cmd.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let out = match tokio::time::timeout(native_timeout(), cmd.output()).await {
            Err(_elapsed) => {
                return Err(SidecarFailure::Other(format!(
                    "pdf-native sidecar timed out after {}s",
                    native_timeout().as_secs()
                )));
            }
            // No interpreter, or one that does not start (a folder, a file that cannot be executed),
            // is a missing environment, like one without the packages: it starts for no document.
            Ok(res) => res.map_err(|e| self.not_started(&e))?,
        };
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if out.status.code() == Some(MISSING_DEPENDENCY_EXIT) {
                return Err(SidecarFailure::Missing(stderr.trim().to_string()));
            }
            let msg = format!(
                "pdf-native sidecar exited {}: {}",
                out.status,
                stderr.trim()
            );
            return Err(if killed_by_signal(&out.status) {
                SidecarFailure::Signal(msg)
            } else {
                SidecarFailure::Other(msg)
            });
        }
        let json = String::from_utf8(out.stdout).map_err(|e| {
            SidecarFailure::Other(format!("pdf-native sidecar stdout not utf-8: {e}"))
        })?;
        let tree: serde_json::Value = serde_json::from_str(&json)
            .map_err(|e| SidecarFailure::Other(NativeTreeError::Json(e).to_string()))?;
        let refused = |e: String| {
            SidecarFailure::Refused(format!("{UNREADABLE_TREE}: {}: {e}", path.display()))
        };
        let blocks = parse_native_json(&tree)
            .map_err(|k| refused(NativeTreeError::UnknownKind(k).to_string()))?;
        // sizes and placements the binary cannot read are refused like an unknown block kind
        let extras = parse_extras(&tree).map_err(refused)?;
        if blocks.is_empty() {
            return Ok(None);
        }
        // the sidecar's stderr is read above only when it fails, so its record of clipped text left out or
        // read as it is and its warnings go to this run's stderr here, once its blocks are the document's.
        relay_lines(&out.stderr, &mut std::io::stderr().lock());
        Ok(Some(NativeRun { blocks, extras }))
    }

    /// The fatal missing-environment error for this source's engine and interpreter.
    fn missing_environment(&self, what: &str) -> DocsError {
        env::missing_environment(self.engine, &self.python, what)
    }
}

/// How one sidecar run failed: killed by a signal (retried once), its tree refused (a
/// block of a kind this binary does not know; the document fails), a required dependency
/// missing (exit 4, its stderr: the run stops) or anything else.
#[derive(Debug)]
enum SidecarFailure {
    Signal(String),
    Refused(String),
    Missing(String),
    Other(String),
}

#[cfg(unix)]
fn killed_by_signal(status: &std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal().is_some()
}

#[cfg(not(unix))]
fn killed_by_signal(_status: &std::process::ExitStatus) -> bool {
    false
}

// Locating the sidecar script (the order is in that file's module doc).
#[path = "pdf_native_script.rs"]
mod locate;
pub use locate::SCRIPT_ENV;

// ---------------------------------------------------------------------------
// Read-ahead: the next documents' sidecars run while the current document is written
// ---------------------------------------------------------------------------

/// How many sidecars a `docs reprocess` or `docs ingest` run keeps going at once.
pub const JOBS_ENV: &str = "ARCHON_PDF_NATIVE_JOBS";

/// Memory budgeted per sidecar when J is chosen: the largest measured on the corpus is 0.76 GB
/// (hybrid engine, Gunawardena 2024; 0.39–0.57 GB for the other large PDFs, 2026-10-01).
const SIDECAR_MEMORY_BYTES: u64 = 1 << 30;

/// A sidecar run's outcome: its blocks and extras, none (no text blocks), or the error.
pub type SidecarOutcome = Result<Option<NativeRun>, DocsError>;

/// The run's J: `ARCHON_PDF_NATIVE_JOBS` (a whole number ≥ 1) when set, else the core count capped
/// so that J sidecars fit in 70 % of the memory available now. J = 1 runs no read-ahead.
pub fn read_ahead_jobs() -> usize {
    if let Ok(v) = std::env::var(JOBS_ENV) {
        match v.trim().parse::<usize>() {
            Ok(n) if n >= 1 => return n,
            _ => {
                eprintln!("Warning: {JOBS_ENV}={v:?} is not a whole number ≥ 1; using the default")
            }
        }
    }
    let cores = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    default_jobs(cores, available_memory_bytes())
}

fn default_jobs(cores: usize, available: Option<u64>) -> usize {
    let by_memory = available
        .map(|bytes| usize::try_from(bytes / 10 * 7 / SIDECAR_MEMORY_BYTES).unwrap_or(usize::MAX))
        .unwrap_or(usize::MAX);
    cores.min(by_memory).max(1)
}

fn available_memory_bytes() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

/// The pipeline's own test for the native route (`run_pdf_ingest_pipeline`): token-aware chunking,
/// Marker not preferred, a text layer, and a scan detector that clears the PDF as born-digital (the
/// aspect detector clears none). A document it rejects gets no sidecar from the read-ahead.
pub async fn takes_native_route(path: PathBuf, pdf: PdfPolicy) -> bool {
    if !check::policy_has_native_route(&pdf) {
        return false;
    }
    let detector = crate::pdf_scan::ScanDetector::parse(&pdf.scan_detector);
    if !matches!(crate::pdf::extract_text_layer(&path).await, Ok(t) if !t.trim().is_empty()) {
        return false;
    }
    tokio::task::spawn_blocking(move || {
        !crate::pdf_scan::classify_scan(&path, detector, &pdf).active_scanned
    })
    .await
    .unwrap_or(false)
}

struct ReadAheadShared {
    source: PdfNativeSource,
    /// canonical path → the document's position in the run
    positions: std::collections::HashMap<PathBuf, usize>,
    /// sidecar runs started for a position, finished or not, until the pipeline takes them
    runs:
        std::sync::Mutex<std::collections::HashMap<usize, tokio::task::JoinHandle<SidecarOutcome>>>,
    /// every position below this value is decided: its run started, or it gets none
    decided: tokio::sync::watch::Sender<usize>,
    /// the position the run is writing now
    current: tokio::sync::watch::Sender<usize>,
}

/// The read-ahead of the run in progress, if any (one per process: one `reprocess` or `ingest`).
static ACTIVE: std::sync::Mutex<Option<std::sync::Arc<ReadAheadShared>>> =
    std::sync::Mutex::new(None);

/// Runs the sidecars of the next documents of a `docs reprocess` or `docs ingest` run, in the run's
/// order, at most J at once and at most 4 J documents ahead of the one being written, while the
/// store writes stay one document at a time. The pipeline takes a document's finished run at the
/// point where it would start the sidecar (`take_read_ahead`); the run's outcome — blocks, none, or
/// the error after the one retry on a signal — is what the sidecar would have given there. Dropping
/// it stops the runs not taken and kills their sidecars.
pub struct ReadAhead {
    shared: std::sync::Arc<ReadAheadShared>,
    feeder: tokio::task::JoinHandle<()>,
    jobs: usize,
}

impl ReadAhead {
    /// Start over the run's documents in order: `(path, may_read_ahead)`, `false` for a document
    /// that is not a PDF or that the run will skip. `None` when J ≤ 1, no document may be read
    /// ahead, the extractor is off or has no source, or another read-ahead is active: the pipeline
    /// then runs every sidecar itself. Why there is no source is not said here: the first
    /// born-digital PDF fails with it, and the run reports it there, once.
    pub fn start(docs: Vec<(PathBuf, bool)>, pdf: &PdfPolicy, jobs: usize) -> Option<Self> {
        let source = PdfNativeSource::from_policy(pdf).ok().flatten()?;
        Self::start_with(docs, source, pdf.clone(), jobs, takes_native_route)
    }

    /// `start` with the source and the route test given (tests use a stand-in sidecar).
    pub fn start_with<F, Fut>(
        docs: Vec<(PathBuf, bool)>,
        source: PdfNativeSource,
        pdf: PdfPolicy,
        jobs: usize,
        route: F,
    ) -> Option<Self>
    where
        F: Fn(PathBuf, PdfPolicy) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = bool> + Send + 'static,
    {
        // Nothing to read ahead (no PDF, or only duplicates): no read-ahead, and the process's one
        // slot stays free for a run that has something to read ahead.
        if jobs <= 1 || !docs.iter().any(|(_, may)| *may) {
            return None;
        }
        let positions = docs
            .iter()
            .enumerate()
            .filter_map(|(k, (p, _))| std::fs::canonicalize(p).ok().map(|c| (c, k)))
            .collect();
        let shared = std::sync::Arc::new(ReadAheadShared {
            source,
            positions,
            runs: std::sync::Mutex::new(std::collections::HashMap::new()),
            decided: tokio::sync::watch::Sender::new(0),
            current: tokio::sync::watch::Sender::new(0),
        });
        {
            let mut active = ACTIVE.lock().ok()?;
            if active.is_some() {
                return None;
            }
            *active = Some(shared.clone());
        }
        let feeder = tokio::spawn(feed(shared.clone(), docs, pdf, jobs, route));
        eprintln!("pdf-native read-ahead: {jobs} sidecar(s) at once ({JOBS_ENV}; 1 = none)");
        Some(Self {
            shared,
            feeder,
            jobs,
        })
    }

    pub fn jobs(&self) -> usize {
        self.jobs
    }

    /// The run is at document `position`. Runs left for earlier documents (their pipeline never
    /// asked for them: it failed before the sidecar step) are stopped and their sidecars killed.
    pub fn advance(&self, position: usize) {
        self.shared.current.send_replace(position);
        if let Ok(mut runs) = self.shared.runs.lock() {
            runs.retain(|&k, run| {
                if k < position {
                    run.abort();
                }
                k >= position
            });
        }
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        self.feeder.abort();
        if let Ok(mut runs) = self.shared.runs.lock() {
            for (_, run) in runs.drain() {
                run.abort();
            }
        }
        if let Ok(mut active) = ACTIVE.lock()
            && active
                .as_ref()
                .is_some_and(|a| std::sync::Arc::ptr_eq(a, &self.shared))
        {
            *active = None;
        }
        self.shared.decided.send_replace(usize::MAX);
    }
}

/// Wakes every taker when the feeder stops for any reason: a position it never decided is then
/// run by the pipeline itself.
struct DecideAllOnExit(std::sync::Arc<ReadAheadShared>);

impl Drop for DecideAllOnExit {
    fn drop(&mut self) {
        self.0.decided.send_replace(usize::MAX);
    }
}

async fn feed<F, Fut>(
    shared: std::sync::Arc<ReadAheadShared>,
    docs: Vec<(PathBuf, bool)>,
    pdf: PdfPolicy,
    jobs: usize,
    route: F,
) where
    F: Fn(PathBuf, PdfPolicy) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let _wake = DecideAllOnExit(shared.clone());
    let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(jobs));
    let window = jobs.saturating_mul(4);
    let mut current = shared.current.subscribe();
    for (k, (path, may)) in docs.into_iter().enumerate() {
        if current
            .wait_for(|c| k < c.saturating_add(window))
            .await
            .is_err()
        {
            return;
        }
        // in the run's order: a document's permit is taken before any later document's
        if may && route(path.clone(), pdf.clone()).await {
            let Ok(permit) = permits.clone().acquire_owned().await else {
                return;
            };
            let source = shared.source.clone();
            let run = tokio::spawn(async move {
                let outcome = source.blocks_for(&path).await;
                drop(permit);
                outcome
            });
            match shared.runs.lock() {
                Ok(mut runs) => {
                    runs.insert(k, run);
                }
                Err(_) => run.abort(),
            }
        }
        shared.decided.send_replace(k + 1);
    }
}

/// The read-ahead's run for `path`, when a read-ahead is active and started one with the same
/// command; `None` otherwise, and the pipeline runs the sidecar itself, as without read-ahead.
pub async fn take_read_ahead(source: &PdfNativeSource, path: &Path) -> Option<SidecarOutcome> {
    let shared = ACTIVE.lock().ok()?.clone()?;
    if shared.source.python != source.python
        || shared.source.command_args(path) != source.command_args(path)
    {
        return None;
    }
    let pos = *shared.positions.get(&std::fs::canonicalize(path).ok()?)?;
    shared
        .decided
        .subscribe()
        .wait_for(|d| *d > pos)
        .await
        .ok()?;
    let run = shared.runs.lock().ok()?.remove(&pos)?;
    match run.await {
        Ok(outcome) => Some(outcome),
        Err(e) if e.is_cancelled() => None,
        Err(e) => Some(Err(DocsError::Storage {
            message: format!("pdf-native read-ahead run failed: {e}"),
        })),
    }
}

#[cfg(test)]
#[path = "pdf_native_source_read_ahead_tests.rs"]
mod read_ahead_tests;
#[cfg(test)]
#[path = "pdf_native_source_tests.rs"]
mod tests;
