//! What a heading's text looks like (moved out of `paragraphs_sections`): spaced small
//! caps and their normal form, section numbers, capitals, the title gate every heading candidate passes,
//! the canonical section titles, and the abstract and reference headings. Pure functions over one text.

fn letters(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().filter(|c| c.is_alphabetic())
}

/// "I NTRODUCTION" / "R EFERENCES": a capital, a space, then capitals — the spaced
/// small-caps pattern journal styles produce in a text layer.
pub fn is_spaced_small_caps(t: &str) -> bool {
    let words: Vec<&str> = t.split_whitespace().collect();
    let caps_only = |w: &str| {
        w.chars()
            .all(|c| c.is_ascii_uppercase() || !c.is_alphabetic())
    };
    words.len() >= 2
        && letters(t).count() >= 4
        && words.iter().all(|w| caps_only(w))
        && words.windows(2).any(|p| {
            p[0].len() == 1 && p[0].chars().all(|c| c.is_ascii_uppercase()) && p[1].len() >= 2
        })
}

/// Collapse the spaced small-caps artefact: "I NTRODUCTION" → "INTRODUCTION",
/// "R ELATED W ORK" → "RELATED WORK".
pub fn normalize_heading(t: &str) -> String {
    let t = t.trim();
    // letter-spaced capitals ('A B S T R A C T', Elsevier) read as one word
    let tokens: Vec<&str> = t.split_whitespace().collect();
    if tokens.len() >= 4
        && tokens
            .iter()
            .all(|w| w.chars().count() == 1 && w.chars().all(char::is_alphabetic))
    {
        return tokens.concat();
    }
    if is_spaced_small_caps(t) {
        let words: Vec<&str> = t.split_whitespace().collect();
        let mut s = String::new();
        let mut i = 0;
        while i < words.len() {
            if !s.is_empty() {
                s.push(' ');
            }
            if words[i].len() == 1 && i + 1 < words.len() && words[i + 1].len() >= 2 {
                s.push_str(words[i]);
                s.push_str(words[i + 1]);
                i += 2;
            } else {
                s.push_str(words[i]);
                i += 1;
            }
        }
        return s;
    }
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Dotted-number depth of a numbered heading ("2.4 Datasets" → 2, "3 Method" → 1); None
/// when the text does not start with a section number followed by a title.
pub fn numbered_depth(t: &str) -> Option<u8> {
    let mut parts = t.trim().splitn(2, char::is_whitespace);
    let num = parts.next()?;
    let title = parts.next()?.trim();
    if title.is_empty() || !title.chars().next().is_some_and(|c| c.is_alphabetic()) {
        return None;
    }
    // "0 T", "2 A" — a number followed by a letter is an axis tick or a panel label; a
    // section title carries at least one word of three letters.
    if !title
        .split_whitespace()
        .any(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3)
    {
        return None;
    }
    // "5 Yes 3 No", "13 No symptoms 10 Healthy controls" are table rows: a bare integer
    // inside a title is a count. "3.2 Study 2" keeps its trailing integer.
    let words: Vec<&str> = title.split_whitespace().collect();
    if words[..words.len() - 1]
        .iter()
        .any(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    // Section numbers are short (1–2 digits per segment) and the title is capitalised —
    // "2024 was a year" and "3 mm of travel" are prose, not headings.
    if !title.chars().next().is_some_and(|c| c.is_uppercase()) {
        return None;
    }
    let num = num.trim_end_matches('.');
    let segs: Vec<&str> = num.split('.').collect();
    if segs.is_empty()
        || segs.len() > 4
        || !segs
            .iter()
            .all(|s| (1..=2).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some(segs.len().min(3) as u8)
}

pub fn is_all_caps(t: &str) -> bool {
    let (mut upper, mut total) = (0usize, 0usize);
    for c in letters(t) {
        total += 1;
        if c.is_uppercase() {
            upper += 1;
        }
    }
    total >= 4 && upper * 10 >= total * 8
}

fn ends_like_sentence(t: &str) -> bool {
    t.trim_end().ends_with(['.', '!', '?', ';', ':', ','])
}

/// Heading detection for blocks the extractor left as `Text`: short, not a sentence, and
/// either numbered, all caps, or spaced small caps. Returns the level.
pub fn text_heading_level(t: &str, word_count: u32) -> Option<u8> {
    if word_count == 0 || word_count > 12 || ends_like_sentence(t) {
        return None;
    }
    if let Some(d) = numbered_depth(t) {
        // "9 Electrical and Computer Engineering, Princeton University," is an affiliation
        // footnote, not "9 Results": the title gate applies to numbered text too.
        return looks_like_title(t, word_count).then_some(d);
    }
    // Plain capitals are a heading only when they pass the same title gate as an
    // extractor heading (not an equation, a URL, a cell, a repeated label).
    if (is_spaced_small_caps(t) || is_all_caps(t)) && looks_like_title(t, word_count) {
        return Some(1);
    }
    // A manuscript set in one font size has no SectionHeader blocks at all; its section
    // titles are still the canonical ones ("Introduction", "Method", "Results" ...).
    if is_canonical_section_title(t) {
        return Some(1);
    }
    None
}

/// The section titles empirical papers use, whatever the case or numbering. Matched on
/// the letters only ("Materials and Methods", "MATERIALS AND METHODS", "2. Materials and
/// methods" all match).
pub fn is_canonical_section_title(t: &str) -> bool {
    let t = t.trim();
    let mut parts = t.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    let body = if first
        .trim_end_matches('.')
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.')
        && !first.is_empty()
    {
        parts.next().unwrap_or("")
    } else {
        t
    };
    let key: String = normalize_heading(body)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect();
    matches!(
        key.as_str(),
        "abstract"
            | "summary"
            | "introduction"
            | "background"
            | "relatedwork"
            | "literaturereview"
            | "method"
            | "methods"
            | "methodology"
            | "materialsandmethods"
            | "materialandmethods"
            | "participants"
            | "apparatus"
            | "procedure"
            | "stimuli"
            | "design"
            | "measures"
            | "dataanalysis"
            | "statisticalanalysis"
            | "results"
            | "resultsanddiscussion"
            | "discussion"
            | "generaldiscussion"
            | "limitations"
            | "conclusion"
            | "conclusions"
            | "conclusionsandfuturework"
            | "futurework"
            | "acknowledgments"
            | "acknowledgements"
            | "acknowledgment"
            | "acknowledgement"
            | "funding"
            | "references"
            | "bibliography"
            | "appendix"
            | "supplementarymaterial"
            | "supplementarymaterials"
            | "supportinginformation"
            | "dataavailability"
            | "dataavailabilitystatement"
            | "authorcontributions"
            | "conflictofinterest"
            | "conflictsofinterest"
            | "declarations"
            | "ethicsstatement"
    )
}

/// Publisher badges, licence lines, affiliations and bracketed citations are set in
/// heading-sized type on the first page but title nothing.
fn is_publisher_or_affiliation_line(t: &str) -> bool {
    let lower = t.to_lowercase();
    const BADGES: &[&str] = &[
        "research article",
        "original article",
        "original research",
        "review article",
        "research paper",
        "original paper",
        "open access",
        "author manuscript",
        "accepted manuscript",
        "member, ieee",
        "fellow, ieee",
        "senior member",
        "public access",
        "short communication",
        "brief report",
        "case report",
        "technical note",
        "contents lists available",
        "journal homepage",
        "running head",
        "corresponding author",
        "license",
        "licence",
        "copyright",
        "all rights reserved",
        "university",
        "department of",
        "faculty of",
        "college of",
        "institute of",
        "school of",
    ];
    if lower.contains('©') || BADGES.iter().any(|b| lower.contains(b)) {
        return true;
    }
    // "EYEDIAP [12]" — a bracketed citation is a table row label or a reference entry.
    let bytes = t.as_bytes();
    (0..bytes.len().saturating_sub(1)).any(|i| bytes[i] == b'[' && bytes[i + 1].is_ascii_digit())
}

/// Marks set after an author's name: an affiliation's number or symbol ('1', '¹', '*', '†').
const AUTHOR_MARKS: &str = "*∗⁎†‡§¶#";

fn is_mark_char(c: char) -> bool {
    c.is_numeric() || AUTHOR_MARKS.contains(c)
}

/// A mark set apart from the name ('Chang 1 ,'), or a lone letter in lower case (Elsevier's corresponding-author
/// mark, read as 'n': 'Etnier n'). A page number before a running head's names reads as one too.
fn is_author_mark(w: &str) -> bool {
    let mut cs = w.chars();
    let lone_lower = cs.next().is_some_and(char::is_lowercase) && cs.next().is_none();
    lone_lower || w.chars().all(is_mark_char)
}

static INITIALS_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^\p{Lu}\.(-?\p{Lu}\.)*$").expect("initials pattern")
});

const NAME_PARTICLES: &[&str] = &[
    "van", "von", "de", "der", "den", "da", "del", "della", "di", "du", "la", "le", "ter", "ten",
    "dos", "das", "bin",
];

/// One author's name: two to five words, each capitalised (or a particle: 'van', 'de'), one of them a surname, and
/// initials ('Y.K.', 'C.-S.') or an affiliation mark joined to a word ('Chang1', 'Smith*'; a letter mark joined to
/// the name, 'Etniern', cannot be told from it, so such a name needs its initials).
fn reads_as_author(words: &[&str]) -> bool {
    let (mut initials, mut marked, mut surname) = (false, false, false);
    for w in words {
        let bare = w.trim_end_matches(is_mark_char);
        if NAME_PARTICLES.contains(&bare) {
            continue;
        }
        if !bare
            .chars()
            .find(|c| c.is_alphabetic())
            .is_some_and(char::is_uppercase)
        {
            return false;
        }
        marked |= bare.len() < w.len() && bare.ends_with(char::is_alphabetic);
        if INITIALS_RE.is_match(bare) {
            initials = true;
        } else {
            surname |= bare.chars().filter(|c| c.is_alphabetic()).count() >= 2;
        }
    }
    (2..=5).contains(&words.len()) && surname && (initials || marked)
}

/// a line of authors' names, never a title: two names or more set apart by commas, 'and', '&', '·' or
/// ';' ('Y.K. Chang1, J.D. Labban, J.I. Gapin2, J.L. Etniern', Chang 2012's corrigendum; 'C.-S. Chen and G. A.
/// Brat'). Marks set apart are passed over, so the line reads alike with its affiliation marks joined to the names
/// or not ('Y.K. Chang 1 , J.D. Labban, …', 13 words: the 12-word cap refused it, by its length alone).
pub fn is_byline(t: &str) -> bool {
    let names: Vec<Vec<&str>> = t
        .split([',', ';', '&', '·'])
        .flat_map(|piece| {
            let words: Vec<&str> = piece
                .split_whitespace()
                .filter(|w| !is_author_mark(w))
                .collect();
            words
                .split(|w| w.eq_ignore_ascii_case("and"))
                .map(<[&str]>::to_vec)
                .collect::<Vec<_>>()
        })
        .filter(|name| !name.is_empty())
        .collect();
    names.len() >= 2 && names.iter().all(|name| reads_as_author(name))
}

/// A line that repeats its own words ("virtual virtual virtual", "none participant
/// participant") is a table row set in a heading font, never a title.
fn repeats_words(t: &str) -> bool {
    let words: Vec<String> = t
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3)
        .collect();
    if words.len() < 2 {
        return false;
    }
    let adjacent_dup = words.windows(2).any(|w| w[0] == w[1]);
    let unique: std::collections::HashSet<&str> = words.iter().map(|s| s.as_str()).collect();
    adjacent_dup || unique.len() * 2 <= words.len()
}

/// What any heading candidate must satisfy, whatever the extractor called it: short, not a
/// sentence, made of words rather than numbers, and — for a single word — long enough to
/// be a title rather than an axis label ("Density", "China" are labels set in a larger
/// font; "INTRODUCTION", "Discussion" are titles).
pub fn looks_like_title(t: &str, word_count: u32) -> bool {
    if word_count == 0 || word_count > 12 || ends_like_sentence(t) {
        return false;
    }
    // "*CORRESPONDENCE", "†Equal contribution" — a footnote mark leads a note, not a title.
    if !t.chars().next().is_some_and(|c| c.is_alphanumeric()) {
        return false;
    }
    let letter_count = letters(t).count();
    let digit_count = t.chars().filter(|c| c.is_ascii_digit()).count();
    let has_word = t
        .split_whitespace()
        .any(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3);
    if !has_word || letter_count < digit_count {
        return false;
    }
    // Equations, URLs, running heads and citation-style lines are never titles, and an
    // unnumbered line that starts with a digit ("0.539 virtual") is a table cell.
    let lower = t.to_ascii_lowercase();
    if t.contains('=') || lower.contains("www.") || lower.contains("http") || t.contains('@') {
        return false;
    }
    let numbered = numbered_depth(t).is_some();
    if !numbered && t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    if t.contains("(19") || t.contains("(20") {
        return false; // "Lymeus, Lundgren, and Hartig (2017)" — a citation, not a heading
    }
    if repeats_words(t) || is_publisher_or_affiliation_line(t) || is_byline(t) {
        return false;
    }
    if is_canonical_section_title(t) {
        return true;
    }
    // "Method", "Results", "Funding" carry six or seven letters; "China", "Head", "RMSE"
    // are labels.
    if word_count == 1 && !numbered {
        return letter_count >= 6;
    }
    true
}

pub fn is_reference_heading(t: &str) -> bool {
    let n: String = normalize_heading(t)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect();
    matches!(
        n.as_str(),
        "references"
            | "bibliography"
            | "workscited"
            | "literaturecited"
            | "referencesandnotes"
            | "literatur"
            // '8. REFERENCE' (Alharbi 2026), 'Reference' (Zhu 2025), 'Reference List' (Smith 2010)
            | "reference"
            | "referencelist"
    )
}

/// The first label of a structured abstract with no 'Abstract' heading above it ('Objective: To
/// explore …', Frontiers; 'Purpose: …'),: once the size rule no longer makes page-1 labels
/// headings, such an abstract would otherwise read as front matter.
pub fn is_structured_abstract_lead(t: &str) -> bool {
    let head: String = t.chars().take(24).collect::<String>().to_ascii_lowercase();
    // 'study objectives' (Journal of Clinical Sleep Medicine,: Wilkinson 2013)
    [
        "background",
        "objective",
        "objectives",
        "study objectives",
        "purpose",
        "aim",
        "aims",
        "context",
        "importance",
        "introduction",
    ]
    .iter()
    .any(|w| {
        head.strip_prefix(w)
            .is_some_and(|rest| rest.starts_with(':') || rest.starts_with(". "))
    })
}

pub(crate) fn is_summary_heading(t: &str) -> bool {
    normalize_heading(t)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .eq("summary".chars())
}

pub fn is_abstract_heading(t: &str) -> bool {
    let n: String = normalize_heading(t)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect();
    // the abstract in a second language under its own heading (Chaves 2020: 'R É S U M É')
    matches!(
        n.as_str(),
        "abstract"
            | "summary"
            | "résumé"
            | "resume"
            | "zusammenfassung"
            | "resumen"
            | "resumo"
            | "riassunto"
            | "samenvatting"
    )
}

#[cfg(test)]
#[path = "paragraphs_sections_titles_tests.rs"]
mod tests;
