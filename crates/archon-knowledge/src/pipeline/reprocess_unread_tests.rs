//! A sidecar that reads the test PDF and fails on the documents of the run: one document is lost to
//! it, whatever the run holds, and every document that can be reprocessed is.
//!
//! The documents that the sidecar does not read are told from the good ones by their file names.

use super::*;

const SIX: [&str; 6] = ["a.pdf", "b.pdf", "c.pdf", "d.pdf", "e.pdf", "f.pdf"];

const FAILED: DocumentStatus = DocumentStatus::Failed;
const INGESTED: DocumentStatus = DocumentStatus::Ingested;

/// A policy with a sidecar that runs `answer` for the PDFs `names` and reads every other one.
fn failing_on(corpus: &Corpus, names: &[&str], answer: &str) -> EffectivePolicy {
    let body = format!("if name in {names:?}:\n    {answer}\nelse:\n    print(GOOD)\n");
    running(script(&corpus.dir, "failing.py", &body))
}

fn statuses(corpus: &Corpus) -> Vec<DocumentStatus> {
    corpus.evidence().into_iter().map(|e| e.0).collect()
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_loses_one_document_when_the_sidecar_reads_none() {
    for (names, answer) in [
        (&SIX[..1], "sys.exit(3)"),
        (&SIX[..2], "sys.exit(3)"),
        (&SIX[..], "sys.exit(3)"),
        // The fault need not look the same on every document.
        (&SIX[..3], "sys.exit(3 if name == 'a.pdf' else 1)"),
        (&SIX[..3], "print(GOOD.replace('\"Text\"', '\"Page\"'))"),
    ] {
        let Some(mut corpus) = corpus_of(names).await else {
            return;
        };
        let note = corpus.dir.join("note.md");
        std::fs::write(&note, "# A note\n\nBody text about plain things.\n").unwrap();
        let note = ingested(&corpus.db, &corpus.db_path, &note, DEFERRED).await;
        corpus.docs.push(note);
        let before = corpus.evidence();

        let policy = failing_on(&corpus, names, answer);
        let report = corpus.reprocess(&policy).await;
        let what = format!("{} PDFs, {answer}: {report:#?}", names.len());
        let after = corpus.evidence();
        assert_eq!(after[0].0, FAILED, "{what}");
        assert_eq!(after[1..names.len()], before[1..names.len()], "{what}");
        // The text document needs no sidecar, so it is reprocessed all the same.
        let last = corpus.docs[names.len()].document_id.clone();
        assert_eq!(report.documents, [last], "{what}");

        assert_eq!(report.ingest_failures.len(), names.len(), "{what}");
        for (doc, said) in corpus.docs[1..].iter().zip(&report.ingest_failures[1..]) {
            assert!(said.starts_with(&doc.document_id), "{said}");
            assert!(said.contains("nothing of it was cleared"), "{said}");
        }
    }
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_finishes_a_folder_with_damaged_pdfs_among_good_ones() {
    let Some(corpus) = corpus_of(&SIX).await else {
        return;
    };
    let before = corpus.evidence();
    let damaged = ["a.pdf", "b.pdf", "c.pdf", "e.pdf"];
    let policy = failing_on(&corpus, &damaged, "sys.exit(3)");
    let report = corpus.reprocess(&policy).await;

    let good = [3, 5].map(|k| corpus.docs[k].document_id.clone());
    assert_eq!(report.documents, good, "{report:#?}");
    assert_eq!((outcomes(&report).len(), report.not_attempted), (6, 0));
    // The first damaged one of each row is lost, those right after it are kept.
    assert_eq!(
        statuses(&corpus),
        [FAILED, INGESTED, INGESTED, INGESTED, FAILED, INGESTED]
    );
    assert_eq!(corpus.evidence()[1..3], before[1..3]);
    let [failed, done, left] = [
        ReprocessEnd::Failed,
        ReprocessEnd::Reprocessed,
        ReprocessEnd::LeftAsItWas,
    ];
    assert_eq!(ends(&report), [failed, left, left, done, failed, done]);

    // A document that was Failed before and is refused now was not lost by this run.
    let report = corpus
        .reprocess(&failing_on(&corpus, &SIX, "sys.exit(3)"))
        .await;
    assert_eq!(ends(&report), [failed, left, left, left, left, left]);
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_stops_on_a_fault_of_the_run_found_before_a_document_is_cleared() {
    let Some(corpus) = corpus_of(&SIX[..3]).await else {
        return;
    };
    let before = corpus.evidence();
    let answer = "sys.exit(3 if name == 'a.pdf' else 4)";
    let policy = failing_on(&corpus, &SIX, answer);
    let report = corpus.reprocess(&policy).await;

    assert_eq!(statuses(&corpus), [FAILED, INGESTED, INGESTED]);
    assert_eq!(corpus.evidence()[1..], before[1..]);
    assert_eq!((outcomes(&report).len(), report.not_attempted), (2, 1));
    let said = &report.ingest_failures[1];
    assert!(said.contains("a required dependency is missing"), "{said}");
    let kept = "Nothing of the document was cleared";
    assert!(said.contains(kept) && !said.contains("is Failed"), "{said}");
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_leaves_a_pdf_that_the_sidecar_does_not_read_to_marker() {
    let Some(corpus) = corpus_of(&SIX[..3]).await else {
        return;
    };
    let mut policy = failing_on(&corpus, &SIX, "sys.exit(3)");
    let body = "if name == 'a.pdf':\n    sys.exit(1)\nprint(GOOD)\n";
    policy.docs.pdf.marker_sidecar = Some(script(&corpus.dir, "marker.py", body));
    policy.docs.pdf.marker_python = policy.docs.pdf.pdf_native_python.clone();
    let report = corpus.reprocess(&policy).await;
    assert_eq!(
        statuses(&corpus),
        [FAILED, INGESTED, INGESTED],
        "{report:#?}"
    );
    assert_eq!(report.documents.len(), 2, "{report:#?}");
}
