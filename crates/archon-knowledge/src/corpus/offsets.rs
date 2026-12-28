/// Convert a UTF-8 BYTE offset into a codepoint (char) offset for `text`.
/// Errors if the byte offset is out of range or not on a char boundary.
pub fn byte_to_char(text: &str, byte: usize) -> Result<usize, String> {
    if byte > text.len() {
        return Err(format!("byte offset {byte} > text length {}", text.len()));
    }
    if !text.is_char_boundary(byte) {
        return Err(format!("byte offset {byte} is not a char boundary"));
    }
    Ok(text[..byte].chars().count())
}

/// Convert a codepoint (char) offset into a UTF-8 BYTE offset for `text`.
pub fn char_to_byte(text: &str, ch: usize) -> Result<usize, String> {
    if ch == 0 {
        return Ok(0);
    }
    match text.char_indices().nth(ch) {
        Some((b, _)) => Ok(b),
        None => {
            if text.chars().count() == ch {
                Ok(text.len())
            } else {
                Err(format!(
                    "char offset {ch} > text length {} chars",
                    text.chars().count()
                ))
            }
        }
    }
}

/// Slice `text` by a span under the named semantics.
pub fn slice<'a>(
    text: &'a str,
    start: usize,
    end: usize,
    semantics: &str,
) -> Result<&'a str, String> {
    let (b0, b1) = match semantics {
        "utf8-byte" => (start, end),
        "codepoint" => (char_to_byte(text, start)?, char_to_byte(text, end)?),
        other => return Err(format!("unknown offset_semantics '{other}'")),
    };
    if b1 < b0 || b1 > text.len() || !text.is_char_boundary(b0) || !text.is_char_boundary(b1) {
        return Err(format!(
            "invalid span {b0}..{b1} for text of {} bytes",
            text.len()
        ));
    }
    Ok(&text[b0..b1])
}

#[cfg(test)]
mod tests {
    use super::*;

    // Greek and German — the corpus this programme exists for (C2 conformance).
    const GREEK: &str = "ἡ ψυχὴ τὰ ὄντα πώς ἐστι πάντα";
    const GERMAN: &str = "die Möglichkeit des Übergangs";

    #[test]
    fn greek_roundtrip() {
        let chars = GREEK.chars().count();
        let bytes = GREEK.len();
        assert!(bytes > chars, "multibyte fixture must differ");
        for ch in [0usize, 1, 5, chars] {
            let b = char_to_byte(GREEK, ch).unwrap();
            assert_eq!(byte_to_char(GREEK, b).unwrap(), ch);
        }
    }

    #[test]
    fn german_slice_both_semantics() {
        // "Möglichkeit" starts at char 4 (byte 4) and is 11 chars / 12 bytes (ö = 2B).
        let by_char = slice(GERMAN, 4, 15, "codepoint").unwrap();
        assert_eq!(by_char, "Möglichkeit");
        let b0 = char_to_byte(GERMAN, 4).unwrap();
        let b1 = char_to_byte(GERMAN, 15).unwrap();
        let by_byte = slice(GERMAN, b0, b1, "utf8-byte").unwrap();
        assert_eq!(by_byte, "Möglichkeit");
        assert_eq!(b1 - b0, 12);
    }

    #[test]
    fn non_boundary_byte_rejected() {
        // byte 1 lands inside the two-byte ἡ.
        assert!(byte_to_char(GREEK, 1).is_err());
        assert!(slice(GREEK, 1, 4, "utf8-byte").is_err());
    }

    #[test]
    fn unknown_semantics_rejected() {
        assert!(slice(GREEK, 0, 2, "chars??").is_err());
    }
}
