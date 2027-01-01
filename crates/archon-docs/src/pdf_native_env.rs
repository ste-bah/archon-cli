//! The native sidecar's Python environment: which interpreter runs it, and the error for an
//! environment that lacks what the engine needs. The default engine, `tsv`, needs a Python 3 and
//! poppler; `hybrid` and `pymupdf` need packages that archon does not ship. A missing dependency
//! would fail every document of a run, so it is fatal and names the engine's install step; it is
//! never the flat-text fallback that a failure confined to one document gets, and never a switch to
//! another engine.

use std::path::{Path, PathBuf};

use archon_policy::{PdfNativeEngine, PdfPolicy};

use crate::errors::DocsError;

/// Names the sidecar's interpreter when the policy's `pdf_native_python` does not.
pub const PYTHON_ENV: &str = "ARCHON_PDF_NATIVE_PYTHON";

/// Caps every ONNX Runtime session the sidecar builds to this many intra-op threads. Read by
/// `scripts/archon_pdf_native/mupdf_layout.py`, not by Rust; the constant exists so the CLI can
/// register the name it must not warn about.
pub const ORT_THREADS_ENV: &str = "ARCHON_PDF_NATIVE_ORT_THREADS";

/// A directory of per-PDF equation-pass records the sidecar merges into its extraction. Read by
/// `scripts/archon_pdf_native/equations.py`, not by Rust; registered here for the same reason as
/// [`ORT_THREADS_ENV`].
pub const EQUATIONS_DIR_ENV: &str = "ARCHON_EQUATIONS_DIR";

/// Where the install scripts create the sidecar's venv instead of the user's [`VENV`].
/// Read by `scripts/install-system-deps.sh` and `.ps1` only; archon finds a venv elsewhere by
/// [`PYTHON_ENV`] or the user's policy. Registered here for the same reason as [`ORT_THREADS_ENV`].
pub const VENV_ENV: &str = "ARCHON_PDF_NATIVE_VENV";

/// The start of the error for an [`EQUATIONS_DIR_ENV`] that names no folder; see
/// `DocsError::stops_the_run`.
pub(crate) const EQUATIONS_DIR_FAULT: &str = "ARCHON_EQUATIONS_DIR is set to";

/// The check on [`EQUATIONS_DIR_ENV`] (experimental) before any sidecar runs. Unset or empty,
/// which the sidecar reads as unset, nothing is checked and no equations are merged. Set, it must
/// name a folder: one that is not there would leave every document's equations out with only one
/// stderr line each, so the source is refused, and the error names the variable and the path. It
/// would refuse every later document too, so it stops the run.
pub(super) fn check_equations_dir() -> Result<(), DocsError> {
    let Some(dir) = std::env::var_os(EQUATIONS_DIR_ENV).filter(|v| !v.is_empty()) else {
        return Ok(());
    };
    let dir = PathBuf::from(dir);
    if dir.is_dir() {
        return Ok(());
    }
    Err(DocsError::Validation {
        message: format!(
            "{EQUATIONS_DIR_FAULT} {}, which is not a folder. It names the folder of the \
             equation pass's records (one <sha256 of the PDF>.json per PDF; experimental): create \
             it, point the variable at the records, or unset it to merge no equations",
            dir.display()
        ),
    })
}

/// Wall-clock bound on one sidecar run, in seconds (default 300).
pub const TIMEOUT_SECS_ENV: &str = "ARCHON_PDF_NATIVE_TIMEOUT_SECS";

/// Wall-clock bound on one sidecar run. Native extraction is pdftotext-fast (a 300-page
/// book measures ~2s), so minutes of headroom means an elapse is a genuine hang.
pub(super) fn native_timeout() -> std::time::Duration {
    let secs = std::env::var(TIMEOUT_SECS_ENV)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(300);
    std::time::Duration::from_secs(secs)
}

/// The sidecar's exit code for a required dependency it cannot find (poppler's pdftotext, or
/// PyMuPDF, pymupdf-layout, pymupdf4llm, onnxruntime for the engines that need them).
pub(super) const MISSING_DEPENDENCY_EXIT: i32 = 4;

/// The start of the error for a missing environment; see `DocsError::is_missing_environment`.
pub(crate) const MISSING_ENVIRONMENT: &str = "pdf-native sidecar: a required dependency is missing";

/// The start of the error for a tree this binary cannot read (a block of a kind it does not know,
/// sizes or placements of another version); see `DocsError::stops_a_reprocess`.
pub(crate) const UNREADABLE_TREE: &str =
    "pdf-native sidecar: the output is not what this archon reads";

/// The sidecar's interpreter for this process ([`super::PdfNativeSource::interpreter_for`]). When
/// it is the platform default although the workspace has a venv of its own, a warning says, once,
/// that the venv is not used. A relative path in [`PYTHON_ENV`] is refused as one in the user's
/// own policy is; it would fail every document, so it stops the run like a missing environment.
pub(super) fn interpreter(pdf: &PdfPolicy) -> Result<String, DocsError> {
    let (python, from) = super::PdfNativeSource::interpreter_for(pdf);
    if from == InterpreterSource::Environment
        && let Some(refused) = archon_policy::relative_program(PYTHON_ENV, python.as_ref())
    {
        return Err(DocsError::Validation {
            message: format!("{MISSING_ENVIRONMENT}: {refused}"),
        });
    }
    if from == InterpreterSource::PlatformDefault
        && let Some(venv) = super::PdfNativeSource::workspace_venv()
    {
        archon_policy::warn_once_about(&venv, &workspace_venv_text(&venv));
    }
    Ok(python)
}

/// Where the sidecar's interpreter came from, for `archon docs doctor` and the error messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterpreterSource {
    /// The policy's `pdf_native_python`.
    Policy,
    /// `ARCHON_PDF_NATIVE_PYTHON` (not empty).
    Environment,
    /// The venv the install script creates in the user's archon folder, [`VENV`].
    Venv,
    /// [`default_interpreter`] on the PATH.
    PlatformDefault,
}

impl InterpreterSource {
    /// How the doctor and the errors name it.
    pub fn describe(self) -> &'static str {
        match self {
            InterpreterSource::Policy => "pdf_native_python in your own policy",
            InterpreterSource::Environment => PYTHON_ENV,
            InterpreterSource::Venv => VENV,
            InterpreterSource::PlatformDefault => "the platform default on the PATH",
        }
    }
}

/// How the reports name the venv that `scripts/install-system-deps.sh --with-pdf-native` creates,
/// in the home folder of the user and for every workspace.
pub const VENV: &str = "~/.archon/venv-native";

/// The search, over explicit inputs so tests need no process-wide state: the policy's
/// `pdf_native_python` (which the loader takes from the user's and the system's file, and from a
/// project folder's only while the user has approved it as it is), else
/// `ARCHON_PDF_NATIVE_PYTHON` (not empty), else the [`venv_python`] of the user's home folder when
/// that file is there, else [`default_interpreter`]. A venv in the workspace is not in the search:
/// a project folder is often somebody else's and does not choose which program runs. An interpreter
/// without the engine's packages makes the sidecar exit 4, and one that is not there fails the
/// spawn; both are the fatal missing-environment error, which names the install step: never a
/// silent fallback to another engine.
pub(super) fn resolve_interpreter(
    policy: Option<&str>,
    env: Option<&str>,
    home: Option<&Path>,
) -> (String, InterpreterSource) {
    if let Some(p) = policy {
        return (p.to_string(), InterpreterSource::Policy);
    }
    if let Some(e) = env.filter(|v| !v.is_empty()) {
        return (e.to_string(), InterpreterSource::Environment);
    }
    if let Some(py) = home.map(venv_python).filter(|py| py.is_file()) {
        return (py.to_string_lossy().into_owned(), InterpreterSource::Venv);
    }
    (
        default_interpreter().to_string(),
        InterpreterSource::PlatformDefault,
    )
}

/// The user's home folder. One that is not a full path would be a folder of the workspace.
fn home() -> Option<PathBuf> {
    dirs::home_dir().filter(|home| home.is_absolute())
}

fn venv_in(folder: &Path) -> PathBuf {
    folder.join(".archon").join("venv-native")
}

/// The venv in `workspace` that has an interpreter and is not the one of `home`: where the install
/// script created it in earlier versions. It is never run, only named in messages.
pub(super) fn workspace_venv(workspace: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let there = |folder: &Path| venv_python(folder).is_file();
    let real = |folder: &Path| std::fs::canonicalize(venv_in(folder)).ok();
    let is_the_user_s = home.is_some_and(|home| there(home) && real(home) == real(workspace));
    (there(workspace) && !is_the_user_s).then(|| venv_in(workspace))
}

/// What is said of a [`workspace_venv`].
pub(super) fn workspace_venv_text(venv: &Path) -> String {
    let python = venv.parent().and_then(Path::parent).map(venv_python);
    format!(
        "{} is not used: a project folder does not choose which program archon runs. The Python \
         with the packages of the hybrid engine belongs in your own archon folder, {}: run \
         {HYBRID_INSTALL_STEP} once, for every workspace. To keep the one in the project folder, \
         if it is yours, name {} with pdf_native_python in your own policy or with {PYTHON_ENV}.",
        venv.display(),
        super::PdfNativeSource::venv().display(),
        python.unwrap_or_default().display()
    )
}

/// The interpreter of the venv in `folder`: `.archon/venv-native/bin/python`, or
/// `.archon\venv-native\Scripts\python.exe` on Windows, where a venv puts it there.
pub(super) fn venv_python(folder: &Path) -> PathBuf {
    let venv = venv_in(folder);
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

/// The install step for what every engine needs, both platforms' forms: poppler and a Python 3.
/// It installs none of the packages that [`HYBRID_INSTALL_STEP`] adds.
const INSTALL_STEP: &str = "`scripts/install-system-deps.sh` (on Windows \
     `scripts\\install-system-deps.ps1`)";

/// The install step for the packages of `hybrid` and `pymupdf`, both platforms' forms.
const HYBRID_INSTALL_STEP: &str = "`scripts/install-system-deps.sh --with-pdf-native` (on Windows \
     `scripts\\install-system-deps.ps1 -WithPdfNative`)";

/// What the doctor reads of a resolved source; the fields stay private to the source.
impl super::PdfNativeSource {
    /// For a command that finds no row of `document_id` where `hybrid` would have left some (font
    /// sizes, figure placements): which engine records them, and how the document gets them.
    pub fn recorded_by_hybrid(document_id: &str) -> String {
        format!(
            "For a PDF with real text the hybrid engine records them, the default engine (tsv) does not: set \
             pdf_native_engine = \"hybrid\" under [policy.docs.pdf] in the policy, then run \
             `archon docs reprocess {document_id}`; `archon docs doctor` says whether this \
             machine has hybrid's packages"
        )
    }

    /// The install step that the errors and `archon docs doctor` name for `engine`.
    pub fn install_step(engine: PdfNativeEngine) -> &'static str {
        match engine {
            PdfNativeEngine::Tsv => INSTALL_STEP,
            PdfNativeEngine::Hybrid | PdfNativeEngine::Pymupdf => HYBRID_INSTALL_STEP,
        }
    }

    /// [`VENV`], likewise.
    pub const VENV: &'static str = VENV;

    /// Where the user's venv is or would be, whether or not it is there.
    pub fn venv() -> PathBuf {
        home().map_or_else(|| VENV.into(), |home| venv_in(&home))
    }

    /// What is said of a venv that archon passes over.
    pub fn workspace_venv_text(venv: &Path) -> String {
        workspace_venv_text(venv)
    }

    /// The venv of the current folder that archon passes over ([`workspace_venv`]).
    pub fn workspace_venv() -> Option<PathBuf> {
        workspace_venv(&std::env::current_dir().ok()?, home().as_deref())
    }

    /// The interpreter the sidecar runs with.
    pub fn python(&self) -> &str {
        &self.python
    }

    /// The sidecar script.
    pub fn script(&self) -> &Path {
        &self.script
    }

    /// The interpreter for `pdf` in this process and where it came from (the order of
    /// [`resolve_interpreter`], with the user's home folder); resolved without looking for the script, so the doctor can report
    /// the interpreter when the script is missing.
    pub fn interpreter_for(pdf: &PdfPolicy) -> (String, InterpreterSource) {
        let env = std::env::var(PYTHON_ENV).ok();
        resolve_interpreter(
            pdf.pdf_native_python.as_deref(),
            env.as_deref(),
            home().as_deref(),
        )
    }
}

/// The interpreter named when neither the policy nor the environment names one: `python` on
/// Windows, where a python.org install provides `python.exe` and never `python3.exe`, and
/// `python3` elsewhere. The tests spawn their stand-in sidecars with it too.
pub(super) fn default_interpreter() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

/// The end of an error that a reprocess meets before it clears the document.
pub(super) const NOTHING_CLEARED: &str = "Nothing of the document was cleared: it is as it was, and \
     so are the documents after it.";

/// What [`missing_environment`] says of the run and of the document it stopped on.
pub(super) const LEFT_FAILED: &str = "Ingestion stops until it is installed; the document it stopped on is Failed, and once it is \
     installed ingesting the file or URL again processes it in place (for a file, so does `archon \
     docs reprocess <document-id>`).";

/// The same when a reprocess finds it out before it clears the document.
pub(super) fn left_before_clearing() -> String {
    format!("The reprocess stops until it is installed. {NOTHING_CLEARED}")
}

/// The error for a missing environment: what the sidecar (or the spawn) said was missing, the
/// install step, and that ingestion stops until it is installed. `DocsError::is_missing_environment`
/// recognises it, so the run stops instead of failing the next document the same way.
pub(super) fn missing_environment(engine: PdfNativeEngine, python: &str, what: &str) -> DocsError {
    DocsError::Validation {
        message: missing_environment_text(engine, python, what, LEFT_FAILED),
    }
}

/// [`missing_environment`]'s message when a reprocess finds it out before it clears the document.
pub(super) fn missing_before_clearing(engine: PdfNativeEngine, python: &str, what: &str) -> String {
    missing_environment_text(engine, python, what, &left_before_clearing())
}

fn missing_environment_text(
    engine: PdfNativeEngine,
    python: &str,
    what: &str,
    left: &str,
) -> String {
    let step = super::PdfNativeSource::install_step(engine);
    let install = match engine {
        PdfNativeEngine::Tsv => format!(
            "run {step}, which installs both things this engine needs: poppler-utils, which \
             provides pdftotext, and Python 3, of which it uses the standard library only (or \
             install them with the system's package manager, or name an interpreter with \
             pdf_native_python in your own policy or {PYTHON_ENV})."
        ),
        PdfNativeEngine::Hybrid | PdfNativeEngine::Pymupdf => format!(
            "run {step}, which creates {} with pymupdf, pymupdf-layout, pymupdf4llm and \
             onnxruntime; every workspace then uses it \
             without further configuration (or `{python} -m pip install pymupdf pymupdf-layout \
             pymupdf4llm onnxruntime`, or name an interpreter that has them with \
             pdf_native_python in your own policy or {PYTHON_ENV}; packages pip put in the per-user folder \
             (`--user`, or \"Defaulting to user installation\") are not seen, the interpreter \
             runs with -I); poppler-utils provides pdftotext. The policy asks for this engine; \
             the default, pdf_native_engine = \"tsv\", needs none of the Python packages and \
             finds fewer tables and no figures.{}",
            super::PdfNativeSource::venv().display(),
            super::PdfNativeSource::workspace_venv()
                .filter(|_| python == default_interpreter())
                .map(|venv| format!(" {}", workspace_venv_text(&venv)))
                .unwrap_or_default()
        ),
    };
    format!(
        "{MISSING_ENVIRONMENT} for the {} engine ({what}); interpreter: {python}. \
             Install step: {install} \
             `archon docs doctor` lists what is found and missing. {left}",
        engine.as_str()
    )
}
