//! `archon docs doctor`: what the native PDF route needs, each as found or missing: poppler's
//! tools, the sidecar's Python interpreter and where it came from, the packages of the `hybrid`
//! engine, and the sidecar script with the reason it is that one (the policy,
//! `ARCHON_PDF_NATIVE_SCRIPT`, the development checkout, or the embedded copy). A required
//! dependency that is missing makes the command fail with the install step named, the same step
//! ingestion names when it stops for the same cause. The packages are required only when the policy
//! names an engine that uses them; on the default engine, `tsv`, the line `hybrid route
//! unavailable` says how to turn the other engine on, and the command succeeds.
//!
//! Programs are taken from the user, not from the project folder: an environment in the folder's
//! `.archon` is listed as not used, and a program named by its policy file as refused. The second
//! makes the command fail, because it stops an ingest.

use std::path::PathBuf;

use anyhow::Result;
use archon_docs::pdf_native_source::{InterpreterProbe, PdfNativeSource};
use archon_policy::{PdfNativeEngine, PdfPolicy, ProgramUse};

/// Everything the report is made from, gathered first so the report itself is a pure function.
struct Facts {
    extractor_on: bool,
    engine: PdfNativeEngine,
    /// poppler's tools as an ingest finds them, or why one is not found. The sidecar is handed the
    /// `pdftotext` of this list; the rest of the PDF pipeline runs the others.
    tools: Vec<(&'static str, Result<PathBuf, String>)>,
    python: String,
    python_from: &'static str,
    probe: Result<InterpreterProbe, String>,
    /// The script that will run and why (`ScriptSource::describe`), `None` when the extractor
    /// is off, or the error naming every place looked.
    script: Result<Option<(PathBuf, &'static str)>, String>,
    venv: PathBuf,
    /// An environment in the project folder, where nothing is run from.
    workspace_venv: Option<PathBuf>,
}

/// One line of the report: `found`, `missing` or `n/a` (not required), what, and the detail.
#[derive(Debug, PartialEq, Eq)]
struct Line {
    status: &'static str,
    what: String,
    detail: String,
}

impl Line {
    fn new(status: &'static str, what: impl Into<String>, detail: impl Into<String>) -> Self {
        Line {
            status,
            what: what.into(),
            detail: detail.into(),
        }
    }
}

pub(crate) async fn handle_doctor() -> Result<()> {
    let cwd = std::env::current_dir()?;
    // A policy that does not load is reported, not replaced by the defaults: the doctor would
    // otherwise answer for a configuration the run does not have.
    let load = archon_policy::load_policy_for_workspace(&cwd)
        .map_err(|e| anyhow::anyhow!("archon docs doctor: {}", e.refusal(&cwd)))?;
    let facts = gather(&load.policy.docs.pdf).await;
    let (lines, missing) = report(&facts);
    println!(
        "archon docs doctor: native PDF route (use_pdf_native_extractor = {}, pdf_native_engine = {})",
        facts.extractor_on,
        facts.engine.as_str()
    );
    for l in &lines {
        println!("  {:<8} {:<28} {}", l.status, l.what, l.detail);
    }
    for unread in &load.unread_settings {
        println!("  {:<8} {:<28} {unread}", "ignored", "policy settings");
    }
    for refused in &load.refused_programs {
        println!("  {:<8} {:<28} {refused}", "refused", "policy settings");
    }
    let stop = |refused: &&archon_policy::RefusedProgram| refused.used_for == ProgramUse::Documents;
    let stops: Vec<_> = load.refused_programs.iter().filter(stop).collect();
    let mut faults = Vec::new();
    if !stops.is_empty() {
        let keys: Vec<_> = stops.iter().map(|refused| refused.key).collect();
        faults.push(format!(
            "archon docs doctor: no document is ingested until the refused settings are moved or \
             deleted: {}",
            keys.join(", ")
        ));
    }
    if missing.is_empty() {
        println!("archon docs doctor: every required dependency is found");
    } else {
        faults.push(missing_message(facts.engine, &missing));
    }
    if faults.is_empty() {
        return Ok(());
    }
    Err(anyhow::anyhow!(faults.join("\n")))
}

/// The error that names what is missing and the install step of `engine`.
fn missing_message(engine: PdfNativeEngine, missing: &[String]) -> String {
    let step = PdfNativeSource::install_step(engine);
    let way_out = match engine {
        PdfNativeEngine::Tsv => format!("run {step}, which installs poppler and Python 3"),
        _ => format!(
            "run {step} (it also installs poppler), or remove \
             pdf_native_engine = \"{}\" from the policy: the default, \"tsv\", ingests without \
             the Python packages",
            engine.as_str()
        ),
    };
    format!(
        "archon docs doctor: {} required dependenc{} missing: {}. Install step: {way_out}",
        missing.len(),
        if missing.len() == 1 {
            "y is"
        } else {
            "ies are"
        },
        missing.join(", "),
    )
}

/// On the `tsv` engine, whether `hybrid` could be turned on: its own line, never a fault.
fn hybrid_route(f: &Facts) -> Option<Line> {
    if !f.extractor_on || f.engine != PdfNativeEngine::Tsv {
        return None;
    }
    let turn_on = "pdf_native_engine = \"hybrid\" under [policy.docs.pdf] turns it on";
    let lacks: Vec<_> = match &f.probe {
        Ok(p) => PdfNativeSource::PACKAGES
            .iter()
            .filter(|(module, _)| !p.modules.iter().any(|(m, ok)| m == module && *ok))
            .map(|(_, pip)| *pip)
            .collect(),
        Err(_) => PdfNativeSource::PACKAGES.iter().map(|p| p.1).collect(),
    };
    if lacks.is_empty() {
        return Some(Line::new("found", "hybrid route available", turn_on));
    }
    Some(Line::new(
        "n/a",
        "hybrid route unavailable",
        format!(
            "optional, for more tables, figures and font sizes: {} is without {}. Install step: \
             run {}; then {turn_on}",
            f.python,
            lacks.join(", "),
            PdfNativeSource::install_step(PdfNativeEngine::Hybrid)
        ),
    ))
}

async fn gather(pdf: &PdfPolicy) -> Facts {
    let (python, from) = PdfNativeSource::interpreter_for(pdf);
    let probe = PdfNativeSource::probe_interpreter(&python).await;
    let script = PdfNativeSource::script_for(pdf).map_err(|e| e.to_string());
    Facts {
        extractor_on: pdf.use_pdf_native_extractor,
        engine: pdf.pdf_native_engine,
        tools: archon_docs::poppler_tools(),
        python,
        python_from: from.describe(),
        probe,
        script,
        venv: PdfNativeSource::venv(),
        workspace_venv: PdfNativeSource::workspace_venv(),
    }
}

/// The report lines, and the names of the required dependencies that are missing.
fn report(f: &Facts) -> (Vec<Line>, Vec<String>) {
    let mut lines = Vec::new();
    let mut missing = Vec::new();
    let needs_packages = f.extractor_on && f.engine != PdfNativeEngine::Tsv;
    for (tool, found) in &f.tools {
        let what = format!("poppler {tool}");
        match found {
            Ok(p) => lines.push(Line::new("found", what, p.display().to_string())),
            Err(why) => {
                lines.push(Line::new("missing", what, format!("{why} (poppler-utils)")));
                missing.push((*tool).to_string());
            }
        }
    }
    let from = format!("{} (from {})", f.python, f.python_from);
    match (&f.probe, f.extractor_on) {
        (Ok(p), _) => lines.push(Line::new(
            "found",
            "python",
            format!("{from}, Python {}", p.version),
        )),
        (Err(why), true) => {
            lines.push(Line::new("missing", "python", format!("{from}: {why}")));
            missing.push(format!("the interpreter {}", f.python));
        }
        (Err(why), false) => lines.push(Line::new("n/a", "python", format!("{from}: {why}"))),
    }
    for (module, pip) in PdfNativeSource::PACKAGES {
        let what = format!("package {pip}");
        let found = f.probe.as_ref().ok().and_then(|p| {
            p.modules
                .iter()
                .find(|(m, _)| m == module)
                .map(|(_, ok)| *ok)
        });
        match (found, needs_packages) {
            (Some(true), _) => lines.push(Line::new("found", what, format!("module {module}"))),
            (_, false) => lines.push(Line::new(
                "n/a",
                what,
                not_required(f.extractor_on, f.engine),
            )),
            (Some(false), true) => {
                lines.push(Line::new(
                    "missing",
                    what,
                    format!("module {module} not importable by {}", f.python),
                ));
                missing.push(pip.to_string());
            }
            (None, true) => {
                lines.push(Line::new(
                    "missing",
                    what,
                    format!("no interpreter to look in ({})", f.python),
                ));
                missing.push(pip.to_string());
            }
        }
    }
    lines.extend(hybrid_route(f));
    let venv_detail = if f.python_from == PdfNativeSource::VENV {
        format!("{} (the interpreter above)", f.venv.display())
    } else if f.venv.is_dir() {
        format!(
            "{} (present, not used: {} wins)",
            f.venv.display(),
            f.python_from
        )
    } else if needs_packages {
        format!(
            "{} not present (optional when the interpreter above has the packages)",
            f.venv.display()
        )
    } else {
        format!(
            "{} not present: the venv is {}",
            f.venv.display(),
            not_required(f.extractor_on, f.engine)
        )
    };
    lines.push(Line::new("venv", PdfNativeSource::VENV, venv_detail));
    if let Some(venv) = &f.workspace_venv {
        let said = PdfNativeSource::workspace_venv_text(venv);
        lines.push(Line::new("ignored", "venv of the project folder", said));
    }
    match &f.script {
        Ok(Some((p, why))) => lines.push(Line::new(
            "found",
            "sidecar script",
            format!("{} (from {why})", p.display()),
        )),
        Ok(None) => lines.push(Line::new(
            "n/a",
            "sidecar script",
            "not required (use_pdf_native_extractor = false)",
        )),
        Err(why) => {
            lines.push(Line::new("missing", "sidecar script", why.clone()));
            missing.push("the sidecar script".to_string());
        }
    }
    (lines, missing)
}

fn not_required(extractor_on: bool, engine: PdfNativeEngine) -> String {
    if extractor_on {
        format!("not required (pdf_native_engine = {})", engine.as_str())
    } else {
        "not required (use_pdf_native_extractor = false)".to_string()
    }
}

#[cfg(test)]
#[path = "doctor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "doctor_probe_tests.rs"]
mod probe_tests;
