//! What a PDF test does on a host that lacks a tool it needs (poppler's programs, the sidecar's
//! Python, the hybrid engine's packages). The tests of `archon-docs`, of `archon-knowledge` and of
//! the `archon` binary decide with this one rule; it is test code, so it lives in this dev-only
//! crate and no product library carries it.
//!
//! A runner declares what it has with two variables, each set to `1` or not at all:
//! `ARCHON_TEST_REQUIRE_PDF_TOOLS=1` says poppler and Python are there, and
//! `ARCHON_TEST_REQUIRE_PDF_PACKAGES=1` says the hybrid engine's packages are there too.
//!
//! - Nothing the test needs is missing: the test runs.
//! - Something it needs is missing and declared: the test fails and names it, because a skip
//!   there would prove nothing.
//! - Something it needs is missing and not declared: the test writes
//!   `SKIP <test>: this host lacks <what>` past libtest's capture, so that a passing run shows it,
//!   and returns.
//!
//! Whether `CI` is set does not matter: a hosted runner without the tools skips, and only a
//! workflow job that installs them, or a runner that has them, sets a variable.
//!
//! A `pdftotext` that is not poppler's (xpdf has one of the same name), or that has no `-tsv`
//! option, counts as missing: the sidecar reads a PDF with `pdftotext -tsv`.
//!
//! The probes below start their child with `std::process::Command`: this crate cannot use
//! `archon_shell::spawn` (`archon-shell` dev-depends on it), and the spawn lint of `archon-shell`
//! counts this crate as test code.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Set to `1` by a runner that has poppler and Python; any other value, or none, declares nothing.
pub const REQUIRE_PDF_TOOLS_ENV: &str = "ARCHON_TEST_REQUIRE_PDF_TOOLS";

/// Set to `1` by a runner that also has the hybrid engine's packages under the sidecar's Python.
pub const REQUIRE_PDF_PACKAGES_ENV: &str = "ARCHON_TEST_REQUIRE_PDF_PACKAGES";

/// What a PDF test can lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfTool {
    /// One of poppler's programs; declared by [`REQUIRE_PDF_TOOLS_ENV`].
    Poppler,
    /// The sidecar's interpreter; declared by [`REQUIRE_PDF_TOOLS_ENV`].
    Python,
    /// The hybrid engine's packages under that interpreter; declared by
    /// [`REQUIRE_PDF_PACKAGES_ENV`].
    Packages,
}

impl PdfTool {
    fn variable(self) -> &'static str {
        match self {
            PdfTool::Poppler | PdfTool::Python => REQUIRE_PDF_TOOLS_ENV,
            PdfTool::Packages => REQUIRE_PDF_PACKAGES_ENV,
        }
    }
}

/// One thing a test lacks: what it is, and the words that name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lack {
    pub tool: PdfTool,
    pub what: String,
}

impl Lack {
    pub fn new(tool: PdfTool, what: impl Into<String>) -> Self {
        Lack {
            tool,
            what: what.into(),
        }
    }
}

/// What the runner declares, from the values of the two variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Declared {
    pub tools: bool,
    pub packages: bool,
}

impl Declared {
    /// `tools` and `packages` are the values of [`REQUIRE_PDF_TOOLS_ENV`] and
    /// [`REQUIRE_PDF_PACKAGES_ENV`]; only `1` declares.
    pub fn from_values(tools: Option<&OsStr>, packages: Option<&OsStr>) -> Self {
        let yes = |value: Option<&OsStr>| value == Some(OsStr::new("1"));
        Declared {
            tools: yes(tools),
            packages: yes(packages),
        }
    }

    fn covers(self, tool: PdfTool) -> bool {
        match tool {
            PdfTool::Poppler | PdfTool::Python => self.tools,
            PdfTool::Packages => self.packages,
        }
    }
}

/// What a PDF test does, as [`decide`] gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfToolsGate {
    /// Nothing it needs is missing.
    Run,
    /// Something declared is missing: the test fails with this message.
    Fail(String),
    /// What is missing is not declared: the test writes this line and returns.
    Skip(String),
}

/// The rule for the test named `test`, which lacks each of `lacks` (none: it lacks nothing),
/// where the runner declares `declared`. No environment is read here.
pub fn decide(test: &str, lacks: &[Lack], declared: Declared) -> PdfToolsGate {
    if lacks.is_empty() {
        return PdfToolsGate::Run;
    }
    let failing: Vec<String> = lacks
        .iter()
        .filter(|lack| declared.covers(lack.tool))
        .map(|lack| {
            format!(
                "{}=1, but this runner lacks {}",
                lack.tool.variable(),
                lack.what
            )
        })
        .collect();
    if !failing.is_empty() {
        return PdfToolsGate::Fail(format!("{test}: {}", failing.join("; ")));
    }
    let all: Vec<&str> = lacks.iter().map(|lack| lack.what.as_str()).collect();
    PdfToolsGate::Skip(format!("SKIP {test}: this host lacks {}\n", all.join("; ")))
}

/// [`decide`] with the variables as this process has them: `true` when the test runs, `false`
/// after the skip line is written; a panic naming what is missing where it is declared.
pub fn pdf_tools_present(test: &str, lacks: &[Lack]) -> bool {
    let tools = std::env::var_os(REQUIRE_PDF_TOOLS_ENV);
    let packages = std::env::var_os(REQUIRE_PDF_PACKAGES_ENV);
    let declared = Declared::from_values(tools.as_deref(), packages.as_deref());
    match decide(test, lacks, declared) {
        PdfToolsGate::Run => true,
        PdfToolsGate::Fail(why) => panic!("{why}"),
        PdfToolsGate::Skip(line) => {
            // Straight to stderr, past libtest's capture of a passing test's output.
            std::io::Write::write_all(&mut std::io::stderr().lock(), line.as_bytes()).unwrap();
            false
        }
    }
}

/// What of poppler's programs is not found, each named with why; a `pdftotext` that is found but
/// is no use to the sidecar ([`missing_pdftotext`]) is missing too. `tools` is archon's own lookup,
/// `archon_docs::poppler_tools()` (`ARCHON_PDFTOTEXT_BIN` and its siblings, the `PATH`, the
/// common folders), so a test looks for poppler as an ingest and `docs doctor` do.
pub fn missing_poppler<'a>(
    tools: impl IntoIterator<Item = (&'a str, Result<PathBuf, String>)>,
) -> Vec<Lack> {
    missing_of(tools, |path| missing_pdftotext(path))
}

/// [`missing_poppler`] with the check of the `pdftotext` that was found passed in.
fn missing_of<'a>(
    tools: impl IntoIterator<Item = (&'a str, Result<PathBuf, String>)>,
    check_pdftotext: impl Fn(&Path) -> Option<Lack>,
) -> Vec<Lack> {
    tools
        .into_iter()
        .filter_map(|(name, found)| match found {
            Err(why) => Some(poppler_lack(name, &why)),
            Ok(path) if name == "pdftotext" => check_pdftotext(&path),
            Ok(_) => None,
        })
        .collect()
}

fn poppler_lack(name: &str, why: &str) -> Lack {
    Lack::new(PdfTool::Poppler, format!("poppler's {name} ({why})"))
}

/// The lack of a `pdftotext` the sidecar can use, when `program` (a path, or a name on the `PATH`)
/// does not start, is not poppler's, or has no `-tsv` option ([`pdftotext_fault`]).
pub fn missing_pdftotext(program: impl AsRef<OsStr>) -> Option<Lack> {
    let program = program.as_ref();
    // What it prints, on either stream. The exit status is not looked at: it is 99 for a usage text
    // in some versions.
    let prints = |flag: &str| {
        let output = std::process::Command::new(program).arg(flag).output()?;
        let both = [output.stdout, output.stderr].concat();
        Ok::<_, std::io::Error>(String::from_utf8_lossy(&both).into_owned())
    };
    let fault = match prints("-v").and_then(|version| Ok((version, prints("-h")?))) {
        Ok((version, usage)) => pdftotext_fault(&version, &usage)?.to_string(),
        Err(why) => why.to_string(),
    };
    Some(poppler_lack("pdftotext", &fault))
}

/// Why a `pdftotext` that prints `version` for `-v` and `usage` for `-h` is no use to the sidecar.
/// Poppler's names the Poppler Developers in its version text; xpdf's does not.
fn pdftotext_fault(version: &str, usage: &str) -> Option<&'static str> {
    if !version.to_lowercase().contains("poppler") {
        return Some("the one found is not poppler's");
    }
    let has_tsv = usage.split_whitespace().any(|word| word == "-tsv");
    (!has_tsv).then_some("the one found has no -tsv option")
}

/// For a test that runs poppler's programs for real: whether `tools` (as [`missing_poppler`]
/// takes them) are all found, by the rule of this module.
pub fn host_has_poppler<'a>(
    tools: impl IntoIterator<Item = (&'a str, Result<PathBuf, String>)>,
) -> bool {
    pdf_tools_present(&this_test(), &missing_poppler(tools))
}

/// What the interpreter `python` lacks: that it does not run (named `named`), or, when `imports` is
/// given, that it runs but cannot `imports` (the hybrid engine's packages).
pub fn missing_python(python: &str, named: &str, imports: Option<&str>) -> Vec<Lack> {
    let runs = |code: &str| {
        let output = std::process::Command::new(python)
            .args(["-c", code])
            .output();
        output.is_ok_and(|o| o.status.success())
    };
    if !runs("pass") {
        return vec![Lack::new(
            PdfTool::Python,
            format!("a Python that runs: {named}"),
        )];
    }
    match imports {
        Some(code) if !runs(code) => {
            let what = format!("the hybrid engine's packages (`{code}`) under {named}");
            vec![Lack::new(PdfTool::Packages, what)]
        }
        _ => Vec::new(),
    }
}

/// The calling test's name: libtest's name for its thread.
pub fn this_test() -> String {
    let thread = std::thread::current();
    thread.name().unwrap_or("this test").to_string()
}

#[cfg(test)]
#[path = "pdf_test_gate_tests.rs"]
mod tests;
