//! The native sidecar's lines for the run's log, relayed from the stderr of a run that succeeded: its record of clipped
//! text, and its warnings.

/// The start of the native sidecar's one stderr line per PDF on clipped text: the pages it read
/// without the text they do not show, the glyphs and words left out, and every fallback to the PDF as it
/// is, with its reason. A run's log can be checked for these lines.
pub const CLIPPED_TEXT_RECORD: &str = "pdf-native clipped-text record: ";

/// The start of a line on a part of a PDF that the sidecar could not read as it should, for the user to know.
const WARNING: &str = "pdf-native warning: ";

/// Writes each [`CLIPPED_TEXT_RECORD`] and [`WARNING`] line of a successful sidecar run's stderr to `sink` (one write
/// per line, so the line stays whole among the read-ahead's other output) and returns how many. The sidecar writes a
/// record only for a PDF with clipped text or a fallback and only after its extraction succeeded. A sink that cannot be
/// written loses the line like any other log line; the run's gate then fails on the missing record.
pub(super) fn relay_lines(stderr: &[u8], sink: &mut impl std::io::Write) -> usize {
    let mut n = 0;
    for line in stderr.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if [CLIPPED_TEXT_RECORD, WARNING]
            .iter()
            .any(|start| line.starts_with(start.as_bytes()))
        {
            let mut whole = Vec::with_capacity(line.len() + 1);
            whole.extend_from_slice(line);
            whole.push(b'\n');
            if sink.write_all(&whole).is_ok() {
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_native_a_warning_of_the_sidecar_reaches_the_run_s_log() {
        let warning = "pdf-native warning: ./a b.pdf: read without layout tables";
        let stderr =
            format!("pdf-native: layout tables: 0\n{warning}\npdf-native: engine=hybrid\n");
        let mut sink = Vec::new();
        assert_eq!(relay_lines(stderr.as_bytes(), &mut sink), 1);
        assert_eq!(String::from_utf8(sink).unwrap(), format!("{warning}\n"));

        // The words are one string on both sides of the pipe.
        let module = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/archon_pdf_native/mupdf_layout.py");
        let module = std::fs::read_to_string(module).unwrap();
        assert!(module.contains(&format!("WARNING = \"{WARNING}\"")));
    }
}
