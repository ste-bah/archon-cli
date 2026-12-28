//! The native extractor on with no sidecar script found fails the document with a message
//! naming the places looked, on ingest; a reprocess is refused and leaves the document as it was.
//! The run stops on the missing script, as on a missing environment: the error is returned, not
//! a Failed result with a warning. Switched off, the same missing script is no error and no word.
//! Its own file because `ingest_pdf_native_tests.rs` is near the 500-line limit.

use super::*;

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_missing_sidecar_script_fails_the_document_naming_the_path() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("no-script.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&["Missing script test paragraph about plain things."]]),
    )
    .unwrap();
    let missing = dir.path().join("no_such_sidecar.py");
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(missing.to_string_lossy().into_owned());
    let db = test_db();
    let err = ingest_file_with_policy(&db, &pdf, &policy)
        .await
        .expect_err("a missing script stops the ingest");

    // the document must not land on bbox-less flat text with no word about the extractor
    assert!(err.is_missing_environment(), "{err}");
    let said = err.to_string();
    let named = format!("pdf_native_script = {} (not found)", missing.display());
    assert!(said.contains("sidecar script was not found"), "{said}");
    assert!(said.contains(&named), "names the path: {said}");
    let docs = store::list_doc_sources(&db).unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].status, DocumentStatus::Failed);
    let chunks = store::list_chunks_for_doc(&db, &docs[0].document_id).unwrap();
    assert!(chunks.is_empty(), "{} chunk(s) stored", chunks.len());
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn test_extractor_off_with_missing_script_says_nothing() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    // use_pdf_native_extractor = false is off, silently: the same missing script is no error and
    // no word, and the PDF takes the flat path as before.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("off-no-script.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&["Extractor off test paragraph about plain things."]]),
    )
    .unwrap();
    let missing = dir.path().join("no_such_sidecar.py");
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.use_pdf_native_extractor = false;
    policy.docs.pdf.pdf_native_script = Some(missing.to_string_lossy().into_owned());
    let db = test_db();
    let result = ingest_file_with_policy(&db, &pdf, &policy).await.unwrap();

    assert!(!result.pipeline_failed, "{:?}", result.warnings);
    assert_eq!(result.pdf_coord, Some("none"));
    let said = result.warnings.join("\n");
    assert!(!said.contains("pdf-native"), "{said}");
}

/// What a refused reprocess must leave as it was: the status, the chunks and the pages, and no
/// `reprocess` job.
fn kept(db: &DbInstance, did: &str) -> (DocumentStatus, Vec<String>, Vec<String>, usize) {
    let status = store::get_doc_source(db, did).unwrap().unwrap().status;
    let chunks = store::list_chunks_for_doc(db, did).unwrap();
    let pages = store::list_pages_for_doc(db, did).unwrap();
    let jobs = db
        .run_script(
            "?[job_id] := *doc_processing_jobs{job_id, job_type: 'reprocess'}",
            Default::default(),
            cozo::ScriptMutability::Immutable,
        )
        .unwrap();
    (
        status,
        chunks.into_iter().map(|c| c.chunk_id).collect(),
        pages.into_iter().map(|p| p.page_id).collect(),
        jobs.rows.len(),
    )
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_reprocess_refused_for_a_run_fault_leaves_the_document_as_it_was() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    // The fault is met first, before the document's rows are cleared, so a refused reprocess
    // leaves the document as it was. Both faults show without a sidecar, under every engine.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("reprocess-refused.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&["Reprocess script test paragraph on plain things."]]),
    )
    .unwrap();
    let mut off = archon_policy::EffectivePolicy::default();
    off.docs.pdf.use_pdf_native_extractor = false;
    let db = test_db();
    let did = ingest_file_with_policy(&db, &pdf, &off)
        .await
        .unwrap()
        .document_id;
    let before = kept(&db, &did);
    assert_eq!(before.0, DocumentStatus::Ingested);
    assert!(!before.1.is_empty() && !before.2.is_empty(), "{before:?}");

    let no_script = dir.path().join("no_such_sidecar.py");
    let no_folder = dir.path().join("no-such-equations");
    for engine in [
        archon_policy::PdfNativeEngine::Hybrid,
        archon_policy::PdfNativeEngine::Tsv,
    ] {
        let mut policy = archon_policy::EffectivePolicy::default();
        policy.docs.pdf.pdf_native_engine = engine;
        policy.docs.pdf.pdf_native_script = Some(no_script.to_string_lossy().into_owned());
        let named = format!("pdf_native_script = {} (not found)", no_script.display());
        let err = crate::reprocess::reprocess_document_with_policy(&db, &did, &policy)
            .await
            .expect_err("a missing script stops the reprocess");
        assert!(err.is_missing_environment(), "{err}");
        assert!(err.to_string().contains(&named), "names the path: {err}");
        assert_eq!(kept(&db, &did), before, "{engine:?}, no script");

        policy.docs.pdf.pdf_native_script = Some(super::sidecar_exit::repository_sidecar());
        let _env = VarSet::set(crate::pdf_native_source::EQUATIONS_DIR_ENV, &no_folder);
        let err = crate::reprocess::reprocess_document_with_policy(&db, &did, &policy)
            .await
            .expect_err("an equations folder that is not there stops the reprocess");
        assert!(err.stops_the_run(), "{err}");
        assert_eq!(kept(&db, &did), before, "{engine:?}, no equations folder");
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_reprocess_on_another_route_is_not_refused_for_a_native_fault() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    // Neither fault is met by a document that gets no sidecar: each policy that sends a
    // born-digital PDF elsewhere, and a source that is not a PDF under the default policy.
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("other-route.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&["Another route test paragraph about plain things."]]),
    )
    .unwrap();
    let note = dir.path().join("note.md");
    fs::write(&note, "A note about plain things.\n").unwrap();
    let mut faulty = archon_policy::EffectivePolicy::default();
    let no_script = dir.path().join("no_such_sidecar.py");
    faulty.docs.pdf.pdf_native_script = Some(no_script.to_string_lossy().into_owned());
    let with = |change: fn(&mut archon_policy::PdfPolicy)| {
        let mut policy = faulty.clone();
        change(&mut policy.docs.pdf);
        policy
    };
    let _env = VarSet::set(
        crate::pdf_native_source::EQUATIONS_DIR_ENV,
        &dir.path().join("no-such-equations"),
    );
    for (what, source, policy) in [
        ("off", &pdf, with(|p| p.use_pdf_native_extractor = false)),
        (
            "Marker first",
            &pdf,
            with(|p| p.prefer_marker_for_born_digital = true),
        ),
        (
            "flat text",
            &pdf,
            with(|p| p.chunker = "page_anchor".into()),
        ),
        ("aspect", &pdf, with(|p| p.scan_detector = "aspect".into())),
        ("not a PDF", &note, faulty.clone()),
    ] {
        let db = test_db();
        let first = ingest_file_with_policy(&db, source, &policy).await.unwrap();
        assert!(!first.pipeline_failed, "{what}: {:?}", first.warnings);
        let did = &first.document_id;
        let run = crate::reprocess::reprocess_document_with_policy(&db, did, &policy)
            .await
            .unwrap_or_else(|e| panic!("{what}: refused: {e}"));
        assert!(!run.ingest.pipeline_failed, "{what}: {:?}", run.ingest);
        let (status, chunks, _, jobs) = kept(&db, did);
        assert_eq!((status, jobs), (DocumentStatus::Ingested, 1), "{what}");
        assert!(!chunks.is_empty(), "{what}");
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_byte_source_reports_a_fault_of_the_run_as_such() {
    if !host_has_pdf_tools(PdfNeeds::Poppler) {
        return;
    }
    // The fault must come back as the error itself, not an Ok result carrying a warning.
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no_such_sidecar.py");
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(missing.to_string_lossy().into_owned());
    let db = test_db();
    let err = crate::ingest_bytes::ingest_bytes_source_with_policy(
        &db,
        "https://example.test/paper.pdf",
        "application/pdf",
        &minimal_born_digital_pdf(&[&["Byte source test paragraph about plain things."]]),
        &policy,
    )
    .await
    .expect_err("a missing script stops the byte source too");
    assert!(err.is_missing_environment(), "{err}");
    assert!(!err.to_string().contains("OCR pipeline failed"), "{err}");
    let docs = store::list_doc_sources(&db).unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].status, DocumentStatus::Failed);
}

// ── ARCHON_EQUATIONS_DIR naming no folder stops a run; a directory run says a fault once ──

/// An environment variable set for one test and put back as it was on drop; the test is serial
/// with every other docs test.
struct VarSet(&'static str, Option<std::ffi::OsString>);
impl VarSet {
    fn set(name: &'static str, value: &Path) -> Self {
        let before = std::env::var_os(name);
        unsafe { std::env::set_var(name, value) };
        VarSet(name, before)
    }
}
impl Drop for VarSet {
    fn drop(&mut self) {
        match self.1.take() {
            Some(before) => unsafe { std::env::set_var(self.0, before) },
            None => unsafe { std::env::remove_var(self.0) },
        }
    }
}

fn two_born_digital_pdfs(dir: &Path) {
    for (name, line) in [
        ("a.pdf", "The first paragraph about plain things."),
        ("b.pdf", "The second paragraph about other things."),
    ] {
        fs::write(dir.join(name), minimal_born_digital_pdf(&[&[line]])).unwrap();
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn an_equations_dir_that_is_no_folder_stops_a_directory_ingest_and_a_reprocess() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    // Every born-digital PDF of the run would fail on it, so it stops the run on the first, as a
    // missing script does: one Failed registration and the error. Had the run gone on, each PDF
    // would be registered Failed in turn with `OCR pipeline failed` in its warning.
    let folder = tempfile::tempdir().unwrap();
    two_born_digital_pdfs(folder.path());
    let elsewhere = tempfile::tempdir().unwrap();
    let named = elsewhere.path().join("no-such-equations");
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(super::sidecar_exit::repository_sidecar());
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Tsv;
    let db = test_db();

    let env = VarSet::set(crate::pdf_native_source::EQUATIONS_DIR_ENV, &named);
    let err = ingest_directory_with_policy(&db, folder.path(), &policy)
        .await
        .expect_err("the directory ingest stops on it");
    let said = format!("{err:#}");
    let fault = format!("ARCHON_EQUATIONS_DIR is set to {}", named.display());
    assert_eq!(said.matches(&fault).count(), 1, "names it once: {said}");
    assert!(!said.contains("OCR pipeline failed"), "{said}");
    let docs = store::list_doc_sources(&db).unwrap();
    assert_eq!(docs.len(), 1, "the second PDF is never tried");
    assert_eq!(docs[0].status, DocumentStatus::Failed);

    // `docs reprocess` of it stops with the error too.
    let did = &docs[0].document_id;
    let err = crate::reprocess::reprocess_document_with_policy(&db, did, &policy)
        .await
        .expect_err("the reprocess stops on it");
    assert!(err.to_string().contains(&fault), "{err}");

    // With the variable put back, the same command ingests both, the Failed one in place.
    drop(env);
    let run = ingest_directory_with_policy(&db, folder.path(), &policy)
        .await
        .unwrap();
    assert_eq!(
        (run.sources_registered, run.sources_failed),
        (2, 0),
        "{run:?}"
    );
    assert_eq!(store::list_doc_sources(&db).unwrap().len(), 2);
}

#[test]
#[serial_test::serial(docs_global_state)] // the child inherits the mock tools other tests name
fn a_directory_run_that_stops_prints_nothing_before_the_error_it_returns() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    // The read-ahead must not print the fault before the walk, nor add that the PDFs `will be
    // Failed`: the run stops on the first PDF with the same message. Each test below stops a
    // directory run on a fault and reads the returned error, printing nothing itself.
    for (test, fault) in [
        (
            "ingest::tests::test_missing_sidecar_script_stops_a_directory_ingest_at_the_first_pdf",
            "sidecar script was not found",
        ),
        (
            "ingest::pdf_native_ingest_tests::missing_script::\
             an_equations_dir_that_is_no_folder_stops_a_directory_ingest_and_a_reprocess",
            "is set to",
        ),
    ] {
        let jobs = [(crate::pdf_native_source::JOBS_ENV, "2")];
        let said = crate::test_child::stderr(&crate::test_child::run(test, &jobs, true));
        assert!(!said.contains(fault), "{test}:\n{said}");
        assert!(!said.contains("will be Failed"), "{test}:\n{said}");
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_directory_rerun_ingests_its_failed_document_in_place() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let pdf = folder.path().join("again.pdf");
    fs::write(
        &pdf,
        minimal_born_digital_pdf(&[&["Directory rerun test paragraph about plain things."]]),
    )
    .unwrap();
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some("no_such_sidecar.py".into());
    let db = test_db();
    ingest_directory_with_policy(&db, folder.path(), &policy)
        .await
        .expect_err("the first run stops on the missing script");
    policy.docs.pdf.pdf_native_script = Some(super::sidecar_exit::repository_sidecar());
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Tsv;
    let run = ingest_directory_with_policy(&db, folder.path(), &policy)
        .await
        .unwrap();
    assert_eq!(
        (run.sources_registered, run.pdf_coord_native),
        (1, 1),
        "{run:?}"
    );
    let docs = store::list_doc_sources(&db).unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].status, DocumentStatus::Ingested);
}

#[test]
#[serial_test::serial(docs_global_state)] // as above
fn a_failed_document_of_a_directory_rerun_gets_a_read_ahead() {
    if !host_has_pdf_tools(PdfNeeds::Python) {
        return;
    }
    // The read-ahead must not take a Failed registration for a duplicate the run skips: the
    // folder's one PDF, retried in place, would then start none.
    let test = "ingest::pdf_native_ingest_tests::missing_script::\
                a_directory_rerun_ingests_its_failed_document_in_place";
    let jobs = [(crate::pdf_native_source::JOBS_ENV, "2")];
    let said = crate::test_child::stderr(&crate::test_child::run(test, &jobs, true));
    let started = said.matches("pdf-native read-ahead: 2 sidecar(s)").count();
    assert_eq!(started, 1, "{said}");
}
