//! The sentence layer's segmenter: deterministic, dependency-free byte spans of sentences,
//! with the guards (decimals, initials, dotted tokens, abbreviations, an ellipsis running on
//! in lowercase) that keep a '.' from splitting. A rule change here bumps
//! `sentence_index::DERIVATION_VERSION`.

// ── segmentation ───────────────────────────────────────────────────────────────────────

const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "st", "vs", "cf", "etc", "al", "fig", "figs", "eq", "no",
    "pp", "p", "vol", "vols", "ch", "chap", "sec", "ed", "eds", "trans", "approx", "dept", "univ",
    "inc", "jr", "sr", "resp", "ca", "esp", "repr", "rev",
];

fn is_greek(c: char) -> bool {
    matches!(c, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}')
}

/// Deterministic, dependency-free sentence segmentation. Returns byte spans into
/// `text` (trimmed of surrounding whitespace per sentence). Rules:
/// - terminals: `.` `!` `?` `…`, plus `;`/`\u{037E}` in Greek context (the Greek
///   question mark), each followed by optional closing quotes/brackets + whitespace;
/// - a blank line (paragraph break) always terminates (headings, list items);
/// - guards: decimals (3.14), single-letter initials (C. King), dotted tokens
///   (e.g., i.e., U.S.), a curated abbreviation list, and ellipsis followed by a
///   lowercase continuation.
pub fn segment_sentences(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    let mut prev_chars: Vec<char> = Vec::new(); // small trailing window for guards

    let mut iter = text.char_indices().peekable();
    while let Some((bi, c)) = iter.next() {
        if start.is_none() {
            if c.is_whitespace() {
                continue;
            }
            start = Some(bi);
            prev_chars.clear();
        }
        prev_chars.push(c);
        if prev_chars.len() > 24 {
            prev_chars.remove(0);
        }

        // paragraph break: newline followed by (whitespace-only run containing) another newline
        if c == '\n' {
            let mut saw_second_newline = false;
            while let Some(&(_, n)) = iter.peek() {
                if n == '\n' {
                    saw_second_newline = true;
                    iter.next();
                } else if n.is_whitespace() {
                    iter.next();
                } else {
                    break;
                }
            }
            if saw_second_newline && let Some(s) = start.take() {
                push_span(text, bytes, s, bi, &mut spans);
            }
            continue;
        }

        let greek_ctx = prev_chars.iter().any(|&p| is_greek(p));
        let terminal =
            matches!(c, '.' | '!' | '?' | '…') || (greek_ctx && (c == ';' || c == '\u{037E}'));
        if !terminal {
            continue;
        }
        if c == '.' && dot_is_guarded(&prev_chars, &mut iter.clone()) {
            continue;
        }
        // consume closing quotes/brackets after the terminal
        let mut end_bi = bi + c.len_utf8();
        while let Some(&(nbi, n)) = iter.peek() {
            if matches!(
                n,
                '"' | '\'' | '\u{201C}' | '\u{2019}' | '»' | ')' | ']' | '}'
            ) {
                end_bi = nbi + n.len_utf8();
                iter.next();
            } else {
                break;
            }
        }
        // require whitespace (or end) after the terminal run to split
        match iter.peek() {
            None => {
                if let Some(s) = start.take() {
                    push_span(text, bytes, s, end_bi, &mut spans);
                }
            }
            Some(&(_, n)) if n.is_whitespace() => {
                if let Some(s) = start.take() {
                    push_span(text, bytes, s, end_bi, &mut spans);
                }
            }
            _ => {} // mid-token dot (file.name) — keep going
        }
    }
    if let Some(s) = start {
        push_span(text, bytes, s, text.len(), &mut spans);
    }
    spans
}

/// A '.' that must NOT split: decimals, single-letter initials, dotted tokens, a
/// curated abbreviation list, and ellipsis continuing in lowercase.
fn dot_is_guarded(
    prev: &[char],
    lookahead: &mut std::iter::Peekable<std::str::CharIndices>,
) -> bool {
    let before: Vec<char> = prev.iter().rev().skip(1).cloned().collect(); // chars before the '.'
    // decimal: digit '.' digit
    if let Some(&(_, next)) = lookahead.peek()
        && next.is_ascii_digit()
        && before.first().is_some_and(|c| c.is_ascii_digit())
    {
        return true;
    }
    // trailing token before the dot (letters/dots only)
    let mut token = String::new();
    for &c in &before {
        if c.is_alphanumeric() || c == '.' {
            token.push(c);
        } else {
            break;
        }
    }
    let token: String = token.chars().rev().collect();
    if token.chars().count() == 1 && token.chars().all(|c| c.is_uppercase()) {
        return true; // single-letter initial: "C."
    }
    if token.contains('.') {
        return true; // dotted acronym: "e.g", "U.S", "i.e"
    }
    if ABBREVIATIONS.contains(&token.to_lowercase().as_str()) {
        // an abbreviation dot splits only when what FOLLOWS starts a new sentence
        // with an uppercase letter after whitespace AND the abbreviation is
        // sentence-final-looking; be conservative: never split on the list
        return true;
    }
    // ellipsis "..." continuing lowercase
    if before.first() == Some(&'.') {
        let mut la = lookahead.clone();
        while let Some(&(_, n)) = la.peek() {
            if n.is_whitespace() || n == '.' {
                la.next();
            } else {
                return n.is_lowercase();
            }
        }
    }
    false
}

fn push_span(text: &str, _bytes: &[u8], start: usize, end: usize, spans: &mut Vec<(usize, usize)>) {
    let slice = &text[start..end];
    let trimmed = slice.trim_end();
    if trimmed.is_empty() {
        return;
    }
    let end = start + trimmed.len();
    spans.push((start, end));
}
