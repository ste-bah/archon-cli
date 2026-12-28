//! What tells a lost ligature from a misprint, through the whole gate.

use cozo::DbInstance;

use crate::admissibility::{AdmissibilityReport, check_document};
use crate::admissibility_ligatures::LostLigatures;
use crate::ingest_text::ingest_text_source;

/// A text with "first" and more than ten other words that have fi or ff.
const SOUND: &str = "The first office was defined by five officers. They filed a different file and \
    found the final figure. Each field is finite and sufficient. The difference is a finding of \
    the first office. It is filled with fine fibres.";

fn checked(text: &str) -> AdmissibilityReport {
    let db = DbInstance::new("mem", "", "").unwrap();
    crate::schema::ensure_doc_schema(&db).unwrap();
    let r = ingest_text_source(&db, "corpus/test/a.txt", "text/plain", text).unwrap();
    check_document(&db, &r.document_id, true, false).unwrap()
}

/// `text` as a reader that loses its ligatures gives it.
fn without_ligatures(text: &str) -> String {
    let text = text.replace("ffi", "f").replace("ff", "f");
    text.replace("fi", "f").replace("fl", "f")
}

#[test]
#[serial_test::serial(docs_global_state)]
fn one_misprint_is_a_warning_that_names_the_word() {
    let report = checked(&SOUND.replacen("The first", "The frst", 1));
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    let said = report.warnings.join("\n");
    assert!(said.contains("\"frst\""), "{said}");
    // what was seen and how to look at it, and neither of the two causes as the one
    for part in [
        "1 time(s)",
        "first on page 1",
        "a misprint",
        "one font",
        "docs search \"frst\" --mode exact --doc doc-",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert!(!said.contains("read as"), "{said}");
    // a ligature that the extraction kept as one character is a ligature too
    let typeset = SOUND
        .replace("ffi", "\u{FB03}")
        .replace("ff", "\u{FB00}")
        .replace("fi", "\u{FB01}");
    let report = checked(&format!("{typeset} The frst one is here."));
    assert!(report.failures.is_empty(), "{:?}", report.failures);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_text_that_lost_its_ligatures_is_refused() {
    let report = checked(&without_ligatures(SOUND));
    let said = report.failures.join("\n");
    assert!(said.contains("ligature dropout"), "{said}");
    assert!(said.contains("\"frst\""), "{said}");
}

#[test]
#[serial_test::serial(docs_global_state)]
fn a_text_that_lost_a_part_of_its_ligatures_is_refused() {
    // the damaged "defned" stands intact elsewhere in the document
    let damaged = without_ligatures("The first office was defined by five officers.");
    let report = checked(&format!("{SOUND} {SOUND} {SOUND} {damaged}"));
    let said = report.failures.join("\n");
    assert!(said.contains("ligature dropout"), "{:?}", report.warnings);
    assert!(said.contains("\"defned\""), "{said}");
    // two of the known words are enough
    let report = checked(&format!("{SOUND} The frst result is signifcant."));
    assert_eq!(report.failures.len(), 1, "{:?}", report.warnings);
}

#[test]
#[serial_test::serial(docs_global_state)]
fn one_such_word_in_a_short_text_is_refused() {
    // nothing here says that the reader keeps its ligatures
    let report = checked("The frst result is here. It has no other word of that kind.");
    assert_eq!(report.failures.len(), 1, "{:?}", report.warnings);
}

#[test]
fn the_first_damaged_word_is_the_first_in_the_order_of_the_texts() {
    let texts = [
        "The first page.",
        "The frst one.",
        "No word.",
        "The frst again.",
    ];
    let lost = LostLigatures::of(texts.into_iter());
    assert_eq!((lost.hits, lost.first), (2, 1));
}

#[test]
fn a_damaged_word_at_the_start_of_a_sentence_counts_as_the_same_word() {
    let of = |text: &str| LostLigatures::of([SOUND, text].into_iter());
    let lost = of("Frst of all, the frst one.");
    assert_eq!((lost.hits, lost.named().as_str()), (2, "\"frst\""));
    assert!(lost.is_misprint());
    // it is one word also when its correct form stands in the document, and two of them are two
    let lost = of("Significant. Signifcant.");
    assert_eq!((lost.hits, lost.words.len()), (1, 1), "{:?}", lost.words);
    assert!(!of("Frst of all, a signifcant one.").is_misprint());
    // the short form of "Foundation" in a line about funding
    assert_eq!(of("Natl Sci Fnd grant, and the Fnd paid.").hits, 0);
}
