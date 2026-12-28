//! Query normalization helpers for document retrieval.

use std::borrow::Cow;

const MIN_TERM_LEN: usize = 2;

/// Characters matching ignores; the stored text keeps them: the soft hyphen, the zero-width
/// space, non-joiner and joiner, the word joiner and the BOM. Springer prints its DOIs with
/// zero-width spaces ('https://\u{200B}doi.\u{200B}org/…') and pdftotext keeps them. Retrieval
/// and `quote_verify` share this one rule.
pub(crate) const IGNORABLE: [char; 6] = [
    '\u{00AD}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{FEFF}',
];

pub(crate) fn is_ignorable(c: char) -> bool {
    IGNORABLE.contains(&c)
}

/// The characters of `text` that matching reads, with their byte offsets in `text`. The
/// ignorable characters are skipped, and so is whitespace right after a soft hyphen or a
/// zero-width space: that is the line break the PDF took at the break opportunity they mark
/// ('10.\u{200B} 1007' is '10.1007' broken across two lines). Whitespace before one is kept.
pub(crate) fn matched_chars(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut after_break = false;
    text.char_indices().filter(move |&(_, c)| {
        if is_ignorable(c) {
            after_break |= matches!(c, '\u{00AD}' | '\u{200B}');
            return false;
        }
        if after_break && c.is_whitespace() {
            return false;
        }
        after_break = false;
        true
    })
}

/// `text` as matching reads it ([`matched_chars`]); borrowed when it holds no ignorable character.
pub fn fold_ignorable(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_ignorable) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(matched_chars(text).map(|(_, c)| c).collect())
}

const STOPWORDS: &[&str] = &[
    "a", "about", "an", "and", "are", "as", "at", "be", "by", "did", "do", "does", "explain",
    "for", "from", "how", "in", "is", "it", "know", "me", "of", "on", "or", "tell", "the", "to",
    "was", "what", "when", "where", "who", "why", "with", "you", "your",
];

/// Convert a user question into Cozo FTS-safe terms.
///
/// Cozo's FTS parser treats punctuation as syntax. A normal question such as
/// `What is X?` can otherwise fail before retrieval starts. Hyphens are syntax
/// too — `situation-bound` fails the grammar outright ("expected EOI,
/// fts_phrase_simple, …"), which broke every exact/hybrid search over a
/// hyphenated query — so they split into separate terms.
pub fn safe_fts_query(query: &str) -> String {
    let cleaned = strip_outer_quotes(query)
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>();
    cleaned
        .split_whitespace()
        .filter(|term| term.len() >= MIN_TERM_LEN)
        .filter(|term| !STOPWORDS.contains(term))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn normalized_exact_text(query: &str) -> String {
    strip_outer_quotes(query).trim().to_string()
}

fn strip_outer_quotes(query: &str) -> &str {
    let trimmed = query.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
        })
        .unwrap_or(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_query_strips_question_punctuation() {
        let query = "What is the Traders Reality Hybrid System?";
        assert_eq!(safe_fts_query(query), "traders reality hybrid system");
    }

    #[test]
    fn fts_query_preserves_specific_version_terms() {
        let query = "Magix Sequoia 14/15/16 vs Boris-FX Sequoia 2026";
        assert_eq!(
            safe_fts_query(query),
            "magix sequoia 14 15 16 vs boris fx sequoia 2026"
        );
    }

    #[test]
    fn fts_query_splits_hyphenated_terms() {
        // A hyphen inside a term is FTS syntax to Cozo and fails the grammar
        // ("expected EOI, fts_phrase_simple, …"); it must split, not pass through.
        let query = "less situation-bound than the first";
        assert_eq!(safe_fts_query(query), "less situation bound than first");
    }

    #[test]
    fn fts_query_removes_conversational_words() {
        let query = "What do you know about the hybrid systm?";
        assert_eq!(safe_fts_query(query), "hybrid systm");
    }

    #[test]
    fn exact_text_only_strips_wrapping_quotes() {
        assert_eq!(normalized_exact_text("\"blue falcon\""), "blue falcon");
    }

    #[test]
    fn fold_takes_out_each_ignorable_character() {
        for c in IGNORABLE {
            let stored = format!("10.10{c}07/s1{c}0803");
            assert_eq!(
                fold_ignorable(&stored),
                "10.1007/s10803",
                "U+{:04X}",
                c as u32
            );
        }
        let springer = "https://\u{200B}doi.\u{200B}org/\u{200B}10.\u{200B}1007/\u{200B}s11517-\u{200B}017-\u{200B}1685-\u{200B}z";
        assert_eq!(
            fold_ignorable(springer),
            "https://doi.org/10.1007/s11517-017-1685-z"
        );
    }

    #[test]
    fn fold_joins_a_line_break_taken_at_a_break_opportunity() {
        // a DOI split across two lines at its zero-width space; a word at its soft hyphen
        assert_eq!(
            fold_ignorable("10.\u{200B}1007/\u{200B} s10608-\u{200B}011"),
            "10.1007/s10608-011"
        );
        assert_eq!(fold_ignorable("partici\u{00AD}\npants"), "participants");
        // whitespace before one is a word space, and the joiners mark no break opportunity
        assert_eq!(fold_ignorable("59–74. \u{200B}https://"), "59–74. https://");
        assert_eq!(fold_ignorable("a\u{200D} b"), "a b");
    }

    #[test]
    fn fold_borrows_text_without_ignorable_characters() {
        let plain = "Plain text, with no invisible characters.";
        assert!(matches!(fold_ignorable(plain), Cow::Borrowed(s) if s == plain));
    }

    #[test]
    fn matched_chars_keep_the_original_byte_offsets() {
        let stored = "a\u{200B}b \u{00AD} c";
        let kept: Vec<(usize, char)> = matched_chars(stored).collect();
        // 'a' at 0, U+200B is 3 bytes, 'b' at 4, ' ' at 5, U+00AD (2 bytes) and the space after it skipped
        assert_eq!(kept, vec![(0, 'a'), (4, 'b'), (5, ' '), (9, 'c')]);
    }
}
