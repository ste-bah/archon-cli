//! Words that lost an fi, ff or fl ligature, and whether the document lost its ligatures or only
//! misspells one word.
//!
//! An extraction that loses its ligatures loses them in many words: "frst", "signifcant" and "defned"
//! in one document, with hardly a correct "fi" or "ff" left. A misprint of the author, or a misreading
//! of the OCR in one picture, is one word among many correct ones.

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Fragments that only occur when pypdfium2 drops fi/ff/fl ligatures. Kept in
/// sync with the E0 probe list in `corpus-index probes`.
const LIGATURE_MARKERS: &[&str] = &[
    "benefcial",
    "signifcant",
    "difcult",
    "specifcally",
    "confdence",
    "benefts",
    "signifcance",
    "efcient",
    "infuence",
    "refect ",
    "frst ",
    "fnd ",
];

/// The one of them that is a word with a capital: "Fnd" is short for "Foundation".
const NOT_WITH_A_CAPITAL: &str = "fnd ";

/// A document with one damaged word is admitted when it has at least this many correct words with an
/// fi or ff for each time the word stands in it.
const CORRECT_PER_MISPRINT: usize = 10;
/// A shorter damaged form can be a word of its own ("of" beside "off").
const MIN_PAIR_LETTERS: usize = 5;

/// The damaged words of one document.
#[derive(Debug, Default)]
pub(crate) struct LostLigatures {
    /// How often the known words stand in the text without their ligature.
    pub hits: usize,
    /// The place among the texts of the first one in which a known word stands.
    pub first: usize,
    /// The known words, then the words that stand elsewhere in the document with their ligature.
    pub words: Vec<String>,
    /// Correct words with an fi or ff.
    pub correct: usize,
}

impl LostLigatures {
    pub(crate) fn of<'a>(texts: impl Iterator<Item = &'a str>) -> Self {
        let mut hits: BTreeMap<&str, usize> = BTreeMap::new();
        let mut words: HashMap<String, usize> = HashMap::new();
        let mut first = None;
        for (at, text) in texts.enumerate() {
            for marker in LIGATURE_MARKERS {
                let mut n = text.matches(marker).count();
                if *marker != NOT_WITH_A_CAPITAL {
                    n += text.matches(with_a_capital(marker).as_str()).count();
                }
                if n > 0 {
                    first.get_or_insert(at);
                    *hits.entry(marker.trim()).or_default() += n;
                }
            }
            let text = spelt_out(text);
            for word in text.split(|c: char| !c.is_alphabetic()) {
                if word.contains('f') {
                    *words.entry(word.to_string()).or_default() += 1;
                }
            }
        }
        if hits.is_empty() {
            return Self::default();
        }
        // "fl" says nothing of a correct ligature: "file" without its fi reads "fle"
        let is_correct = |w: &str| w.contains("fi") || w.contains("ff");
        let mut intact: HashMap<String, usize> = HashMap::new();
        for (word, n) in words.iter().filter(|(w, _)| is_correct(w)) {
            *intact.entry(without_ligatures(word)).or_default() += n;
        }
        // a word beside its own correct form; a form that outnumbers the correct one by far is the word,
        // and the other the misprint ("function", once "ffunction")
        let pairs: BTreeSet<&str> = words
            .iter()
            .filter(|(w, n)| {
                w.chars().count() >= MIN_PAIR_LETTERS
                    && !is_correct(w)
                    && intact.get(*w).is_some_and(|c| c * 4 >= **n)
            })
            .map(|(w, _)| w.as_str())
            .filter(|w| !hits.keys().any(|known| w.to_lowercase().contains(known)))
            .collect();
        Self {
            hits: hits.values().sum(),
            first: first.unwrap_or_default(),
            correct: words
                .iter()
                .filter(|(w, _)| is_correct(w))
                .map(|(_, n)| n)
                .sum(),
            words: LIGATURE_MARKERS
                .iter()
                .map(|m| m.trim())
                .filter(|m| hits.contains_key(m))
                .chain(pairs)
                .map(str::to_string)
                .collect(),
        }
    }

    /// One damaged word among many correct ones.
    pub(crate) fn is_misprint(&self) -> bool {
        self.words.len() == 1 && self.correct >= CORRECT_PER_MISPRINT * self.hits
    }

    /// The damaged words, quoted, at most eight of them.
    pub(crate) fn named(&self) -> String {
        let mut named: Vec<String> = self.words.iter().map(|w| format!("\"{w}\"")).collect();
        if named.len() > 8 {
            named.truncate(8);
            named.push("…".into());
        }
        named.join(", ")
    }
}

/// The word as it opens a sentence. The markers are ASCII.
fn with_a_capital(marker: &str) -> String {
    let (first, rest) = marker.split_at(1);
    first.to_ascii_uppercase() + rest
}

/// The text with each typographic ligature as its letters.
fn spelt_out(text: &str) -> String {
    text.replace('\u{FB03}', "ffi")
        .replace('\u{FB04}', "ffl")
        .replace('\u{FB00}', "ff")
        .replace('\u{FB01}', "fi")
        .replace('\u{FB02}', "fl")
}

/// The word as it reads when only the f of each ligature is left.
fn without_ligatures(word: &str) -> String {
    let word = word.replace("ffi", "f").replace("ffl", "f");
    word.replace("ff", "f")
        .replace("fi", "f")
        .replace("fl", "f")
}
