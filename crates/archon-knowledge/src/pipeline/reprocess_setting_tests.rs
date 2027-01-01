//! A wrong setting of the native route (the interpreter, the script) over several `Ingested`
//! documents: what can be known before the run costs no document its evidence, what only a real
//! sidecar run shows costs one, and a fault of one document does not stop the run.
//!
//! The stand-in scripts are run by the interpreter the real sidecar gets. They know the documents
//! of the run by file name, so whatever else they are given to read is not one of them.

use super::*;

#[path = "reprocess_unread_tests.rs"]
mod unread_tests;

/// The run's documents, in order.
const PDFS: [&str; 3] = ["a.pdf", "b.pdf", "c.pdf"];

/// A block tree this binary reads: one page with one paragraph.
pub(super) const GOOD_TREE: &str = r#"{"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/0/Page/0", "bbox": [0, 0, 612, 792], "children": [{"block_type": "Text", "id": "/page/0/Text/0", "html": "<p>A paragraph about plain things.</p>", "bbox": [72, 72, 540, 100], "children": []}]}]}"#;

/// The same from a sidecar of another commit: it records figures, and its block has no `font_size`.
fn other_commit_s_tree() -> String {
    GOOD_TREE.replacen(
        '{',
        r#"{"native_extras": {"version": 1, "figures": []}, "#,
        1,
    )
}

/// `body` as the script `file` in `dir`. In it, `name` is the file name of the PDF to read, and
/// `GOOD` and `OTHER` are the two trees.
fn script(dir: &Path, file: &str, body: &str) -> String {
    let path = dir.join(file);
    let head = format!(
        "import os, sys\nGOOD = {GOOD_TREE:?}\nOTHER = {:?}\nname = os.path.basename(sys.argv[1])\n",
        other_commit_s_tree()
    );
    std::fs::write(&path, head + body).unwrap();
    path.to_string_lossy().into_owned()
}

struct Corpus {
    dir: PathBuf,
    db: std::sync::Arc<DbInstance>,
    db_path: PathBuf,
    docs: Vec<SourceDocument>,
    _tmp: tempfile::TempDir,
}

/// The three PDFs ingested by the real sidecar; `None` on a host that cannot run it.
async fn corpus() -> Option<Corpus> {
    corpus_of(&PDFS).await
}

/// The same with the PDFs `names`.
async fn corpus_of(names: &[&str]) -> Option<Corpus> {
    install_provider();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let (db, db_path) = store(&dir);
    let mut docs = Vec::new();
    for name in names {
        let pdf = write_pdf(&dir, name, name)?;
        docs.push(ingested(&db, &db_path, &pdf, DEFERRED).await);
    }
    Some(Corpus {
        dir,
        db,
        db_path,
        docs,
        _tmp: tmp,
    })
}

impl Corpus {
    fn evidence(&self) -> Vec<(DocumentStatus, Vec<String>, Vec<String>, usize)> {
        let ids = self.docs.iter().map(|d| &d.document_id);
        ids.map(|id| evidence(&self.db, id)).collect()
    }

    async fn reprocess(&self, policy: &EffectivePolicy) -> PipelineReport {
        let source = IngestSource::Reprocess(&self.docs);
        run(&self.db, &self.db_path, source, policy, DEFERRED).await
    }
}

/// The default policy with the interpreter the real sidecar gets and `script`.
fn running(script: String) -> EffectivePolicy {
    let mut policy = EffectivePolicy::default();
    policy.docs.pdf.pdf_native_python = Some(PdfNativeSource::interpreter_for(&policy.docs.pdf).0);
    policy.docs.pdf.pdf_native_script = Some(script);
    policy
}

/// A policy with the interpreter `python` and the `hybrid` engine, which needs the packages,
/// named here so that the tests hold whatever the default engine is.
fn run_by(python: &Path) -> EffectivePolicy {
    let mut policy = EffectivePolicy::default();
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Hybrid;
    policy.docs.pdf.pdf_native_python = Some(python.to_string_lossy().into_owned());
    policy
}

/// A Python with no package installed: a fresh virtual environment in `dir`.
fn python_without_packages(dir: &Path) -> PathBuf {
    let venv = dir.join("bare-venv");
    let python = PdfNativeSource::interpreter_for(&EffectivePolicy::default().docs.pdf).0;
    let made = std::process::Command::new(&python)
        .args(["-m", "venv", "--without-pip"])
        .arg(&venv)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_under_a_wrong_setting_changes_no_document() {
    let Some(corpus) = corpus().await else {
        return;
    };
    let dir = &corpus.dir;
    let mut before = corpus.evidence();
    for (status, chunks, pages, _) in &before {
        assert_eq!(*status, DocumentStatus::Ingested);
        assert!(!chunks.is_empty() && !pages.is_empty());
    }
    let no_program = dir.join("not-a-program");
    std::fs::write(&no_program, "plain text\n").unwrap();
    let bare = python_without_packages(dir);
    let interpreter = "a required dependency is missing";
    let sidecar = "the script failed on a one-page test PDF";
    let cases = [
        ("interpreter: a folder", run_by(dir), interpreter),
        ("interpreter: no program", run_by(&no_program), interpreter),
        ("interpreter: no packages", run_by(&bare), interpreter),
        (
            "script: exits 1",
            running(script(dir, "exit_1.py", "raise RuntimeError('no')\n")),
            sidecar,
        ),
        (
            "script: exits 3",
            running(script(dir, "exit_3.py", "sys.exit(3)\n")),
            sidecar,
        ),
        (
            "script: prints {}",
            running(script(dir, "empty.py", "print('{}')\n")),
            sidecar,
        ),
        (
            "script: a sidecar of another commit",
            running(script(dir, "other.py", "print(OTHER)\n")),
            sidecar,
        ),
    ];
    let mut changed = Vec::new();
    for (what, policy, fault) in cases {
        let report = corpus.reprocess(&policy).await;
        let after = corpus.evidence();
        if after != before {
            let failed = after.iter().filter(|e| e.0 == DocumentStatus::Failed);
            changed.push(format!("{what}: {} of 3 Failed", failed.count()));
            // the next case starts from three Ingested documents again
            corpus.reprocess(&EffectivePolicy::default()).await;
            before = corpus.evidence();
            continue;
        }
        assert_eq!(outcomes(&report).len(), 1, "{what}: stops at the first");
        assert_eq!(report.not_attempted, 2, "{what}");
        let said = report.ingest_failures.join("\n");
        assert_eq!(said.matches(fault).count(), 1, "{what}: {said}");
        let kept = "Nothing of the document was cleared";
        assert!(said.contains(kept), "{what}: {said}");
        let lost = "the document it stopped on is Failed";
        assert!(!said.contains(lost), "{what}: {said}");
    }
    assert!(changed.is_empty(), "{changed:#?}");
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_stops_at_the_first_real_run_that_shows_a_fault_of_the_run() {
    let Some(corpus) = corpus().await else {
        return;
    };
    // Each stand-in reads every PDF but the run's documents.
    for (what, answer) in [
        ("a missing dependency", "sys.exit(4)"),
        ("a tree this binary cannot read", "print(OTHER)"),
        (
            "a block kind this binary does not know",
            "print(GOOD.replace('\"Text\"', '\"MadeUpKind\"'))",
        ),
    ] {
        let before = corpus.evidence();
        let body = format!("if name in {PDFS:?}:\n    {answer}\nelse:\n    print(GOOD)\n");
        let policy = running(script(&corpus.dir, "later.py", &body));
        let report = corpus.reprocess(&policy).await;
        let after = corpus.evidence();
        let statuses: Vec<_> = after.iter().map(|e| e.0.clone()).collect();
        assert_eq!(
            statuses,
            [
                DocumentStatus::Failed,
                DocumentStatus::Ingested,
                DocumentStatus::Ingested
            ],
            "{what}: {:?}",
            report.ingest_failures
        );
        assert_eq!(after[1..], before[1..], "{what}");
        assert_eq!((outcomes(&report).len(), report.not_attempted), (1, 2));
        assert_eq!(report.ingest_failures.len(), 1, "{what}");
        corpus.reprocess(&EffectivePolicy::default()).await;
    }
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_goes_on_past_a_sidecar_that_fails_for_one_document() {
    let Some(corpus) = corpus().await else {
        return;
    };
    let body = "if name == 'b.pdf':\n    sys.exit(3)\nprint(GOOD)\n";
    let policy = running(script(&corpus.dir, "one.py", body));
    let report = corpus.reprocess(&policy).await;
    let statuses: Vec<_> = corpus.evidence().into_iter().map(|e| e.0).collect();
    assert_eq!(
        statuses,
        [
            DocumentStatus::Ingested,
            DocumentStatus::Failed,
            DocumentStatus::Ingested
        ],
        "{:?}",
        report.ingest_failures
    );
    assert_eq!((outcomes(&report).len(), report.not_attempted), (3, 0));
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_tries_the_sidecar_once_for_the_run_and_not_for_another_route() {
    let Some(corpus) = corpus().await else {
        return;
    };
    let log = corpus.dir.join("runs.log");
    let body = format!(
        "open({:?}, 'a').write(name + '\\n')\nprint(GOOD)\n",
        log.to_string_lossy()
    );
    let mut policy = running(script(&corpus.dir, "logging.py", &body));
    let others = || -> usize {
        let runs = std::fs::read_to_string(&log).unwrap_or_default();
        runs.lines().filter(|name| !PDFS.contains(name)).count()
    };
    let report = corpus.reprocess(&policy).await;
    assert_eq!(report.documents.len(), 3, "{:?}", report.ingest_failures);
    assert_eq!(others(), 1, "one try for three documents");

    // A policy that sends every PDF elsewhere asks nothing.
    policy.docs.pdf.prefer_marker_for_born_digital = true;
    corpus.reprocess(&policy).await;
    assert_eq!(others(), 1);
}

#[tokio::test]
#[serial(pipeline_embed)]
async fn pipeline_reprocess_on_the_tsv_engine_needs_no_package() {
    let Some(corpus) = corpus().await else {
        return;
    };
    let mut policy = run_by(&python_without_packages(&corpus.dir));
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Tsv;
    let report = corpus.reprocess(&policy).await;
    assert_eq!(report.documents.len(), 3, "{:?}", report.ingest_failures);
}
