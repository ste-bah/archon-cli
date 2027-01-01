//! Asks the sidecar's interpreter for its version and for the packages the engines need, without
//! starting the sidecar. `archon docs doctor` prints the answer; a reprocess asks before it clears
//! its first document ([`super::NativeRouteCheck`]).

use std::time::Duration;

use super::PdfNativeSource;

/// Prints the interpreter's version, then `<module> found|missing` per line. Modules are looked
/// up, not imported, as the sidecar does: importing pymupdf.layout builds its model sessions.
const PROBE: &str = r#"import sys
from importlib.util import find_spec
print(sys.version.split()[0])
for m in sys.argv[1:]:
    try:
        ok = find_spec(m) is not None
    except (ImportError, ValueError):
        ok = False
    print(m, "found" if ok else "missing")
"#;

/// How long the probe may take before it counts as a broken interpreter.
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

/// What the interpreter said: its version and, per module, whether it is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterpreterProbe {
    pub version: String,
    pub modules: Vec<(String, bool)>,
}

impl PdfNativeSource {
    /// The modules the sidecar's `hybrid` and `pymupdf` engines look up (`ENGINE_MODULES` in
    /// `scripts/archon_pdf_native/mupdf_layout.py`), with the pip name that installs each. The
    /// `tsv` engine needs none.
    pub const PACKAGES: [(&'static str, &'static str); 4] = [
        ("pymupdf", "pymupdf"),
        ("pymupdf.layout", "pymupdf-layout"),
        ("pymupdf4llm", "pymupdf4llm"),
        ("onnxruntime", "onnxruntime"),
    ];

    /// Asks the interpreter `python` for its version and [`Self::PACKAGES`], started isolated as the
    /// sidecar is ([`Self::python_command`]), so it finds the packages the sidecar finds; `Err` says
    /// why it could not answer (not found, could not be run, failed, timed out). A relative path,
    /// which only [`super::PYTHON_ENV`] can hold, is refused and not started.
    pub async fn probe_interpreter(python: &str) -> Result<InterpreterProbe, String> {
        if let Some(refused) = archon_policy::relative_program(super::PYTHON_ENV, python.as_ref()) {
            return Err(refused);
        }
        let not_started = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => format!("not found ({e})"),
            _ => format!("could not be run ({e})"),
        };
        let mut cmd = Self::python_command(python).map_err(not_started)?;
        cmd.arg("-c").arg(PROBE);
        cmd.args(Self::PACKAGES.iter().map(|(m, _)| *m));
        cmd.kill_on_drop(true);
        let out = match tokio::time::timeout(PROBE_TIMEOUT, cmd.output()).await {
            Err(_) => return Err(format!("timed out after {}s", PROBE_TIMEOUT.as_secs())),
            Ok(out) => out.map_err(not_started)?,
        };
        if !out.status.success() {
            return Err(format!(
                "exited {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        parse_probe(&String::from_utf8_lossy(&out.stdout))
    }
}

fn parse_probe(stdout: &str) -> Result<InterpreterProbe, String> {
    let mut lines = stdout.lines();
    let version = lines
        .next()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("printed no version: {stdout:?}"))?
        .trim()
        .to_string();
    let mut modules = Vec::new();
    for l in lines {
        match l.trim().rsplit_once(' ') {
            Some((m, "found")) => modules.push((m.to_string(), true)),
            Some((m, "missing")) => modules.push((m.to_string(), false)),
            _ => return Err(format!("unexpected probe line {l:?}")),
        }
    }
    Ok(InterpreterProbe { version, modules })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_output_is_parsed_and_a_garbled_one_is_an_error() {
        // With the line endings of either platform: Python writes `\r\n` in text mode on Windows.
        for end in ["\n", "\r\n"] {
            let said = ["3.12.3", "pymupdf found", "pymupdf.layout missing", ""].join(end);
            let p = parse_probe(&said).unwrap();
            assert_eq!(p.version, "3.12.3");
            assert_eq!(
                p.modules,
                [
                    ("pymupdf".to_string(), true),
                    ("pymupdf.layout".to_string(), false)
                ]
            );
        }
        assert!(parse_probe("").is_err());
        assert!(parse_probe("3.12\nwhat\n").is_err());
    }

    #[tokio::test]
    async fn the_probe_runs_a_real_interpreter_and_reports_one_that_is_not_there() {
        // The platform default interpreter is on the PATH wherever these tests run (CI and the
        // runners use a system-wide Python); its packages may or may not be there, so only the
        // shape is checked. A path that does not exist is "not found", never a found interpreter.
        let python = super::super::env::default_interpreter();
        let probe = PdfNativeSource::probe_interpreter;
        let p = probe(python).await.expect("the platform interpreter runs");
        assert!(p.version.starts_with('3'), "{p:?}");
        assert_eq!(p.modules.len(), PdfNativeSource::PACKAGES.len(), "{p:?}");
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("python");
        let err = probe(missing.to_str().unwrap())
            .await
            .expect_err("not there");
        assert!(err.starts_with("not found"), "{err}");
    }
}
