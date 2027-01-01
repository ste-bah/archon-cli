//! A variable that names no program archon can start stops a run before the document is stored or
//! cleared: another reader would give another text, and the run would look like a good one.

use std::path::Path;

use archon_policy::EffectivePolicy;
use cozo::DbInstance;

use crate::errors::DocsError;
use crate::ingest::ingest_file_with_policy;
use crate::ingest_bytes::ingest_bytes_source_with_policy;
use crate::models::DocumentStatus;
use crate::store;

const VARIABLES: [&str; 6] = [
    "ARCHON_PDFTOTEXT_BIN",
    "ARCHON_PDFINFO_BIN",
    "ARCHON_PDFIMAGES_BIN",
    "ARCHON_PDFTOPPM_BIN",
    "ARCHON_TESSERACT_BIN",
    "ARCHON_RAPIDOCR_PYTHON",
];

/// The variables as one test sets them: all unset first, and put back as they were on drop.
struct Variables(Vec<Option<std::ffi::OsString>>);

impl Variables {
    fn unset() -> Self {
        let before = VARIABLES.iter().map(std::env::var_os).collect();
        for name in VARIABLES {
            unsafe { std::env::remove_var(name) };
        }
        Self(before)
    }

    fn set(&self, name: &str, value: &Path) {
        unsafe { std::env::set_var(name, value) };
    }
}

impl Drop for Variables {
    fn drop(&mut self) {
        for (name, before) in VARIABLES.iter().zip(self.0.drain(..)) {
            match before {
                Some(value) => unsafe { std::env::set_var(name, value) },
                None => unsafe { std::env::remove_var(name) },
            }
        }
    }
}

fn store_in_memory() -> DbInstance {
    let db = DbInstance::new("mem", "", Default::default()).unwrap();
    crate::schema::ensure_doc_schema(&db).unwrap();
    db
}

fn stored(db: &DbInstance) -> Vec<DocumentStatus> {
    let docs = store::list_doc_sources(db).unwrap();
    docs.into_iter().map(|doc| doc.status).collect()
}

/// `outcome` stopped the run, and its message names `variable`.
fn stopped<T: std::fmt::Debug>(outcome: Result<T, DocsError>, variable: &str) -> String {
    let error = outcome.expect_err(variable);
    assert!(error.stops_the_run(), "{error}");
    let said = error.to_string();
    assert!(said.contains(variable), "{said}");
    said
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn tool_path_a_variable_without_a_program_stops_the_run_and_nothing_is_stored() {
    let variables = Variables::unset();
    let dir = tempfile::tempdir().unwrap();
    let (pdf, notes) = (dir.path().join("a.pdf"), dir.path().join("notes.md"));
    std::fs::write(&pdf, "%PDF not read").unwrap();
    std::fs::write(&notes, "Notes that no program has to read.\n").unwrap();
    let policy = EffectivePolicy::default();
    let gone = dir.path().join("gone");
    for variable in VARIABLES {
        for (value, word) in [(Path::new("tools/tool"), "full path"), (&gone, "gone")] {
            variables.set(variable, value);
            let db = store_in_memory();
            let said = stopped(ingest_file_with_policy(&db, &pdf, &policy).await, variable);
            assert!(said.contains(word), "{said}");
            let bytes = std::fs::read(&pdf).unwrap();
            let url = "https://example.test/a.pdf";
            let from_url =
                ingest_bytes_source_with_policy(&db, url, "application/pdf", &bytes, &policy);
            stopped(from_url.await, variable);
            assert_eq!(stored(&db), [], "{variable}");

            // A text needs none of the programs.
            let read = ingest_file_with_policy(&db, &notes, &policy).await.unwrap();
            assert!(!read.pipeline_failed, "{variable}: {read:?}");
        }
        variables.set(variable, Path::new(""));
    }
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn tool_path_a_picture_needs_the_text_reader_only() {
    let variables = Variables::unset();
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("a.png");
    std::fs::write(&picture, "no picture").unwrap();
    let policy = EffectivePolicy::default();
    let db = store_in_memory();
    variables.set("ARCHON_PDFTOPPM_BIN", Path::new("tools/tool"));
    let read = ingest_file_with_policy(&db, &picture, &policy).await;
    assert!(read.is_ok(), "{read:?}");
    std::fs::write(&picture, "another").unwrap();
    for variable in ["ARCHON_TESSERACT_BIN", "ARCHON_RAPIDOCR_PYTHON"] {
        variables.set(variable, Path::new("tools/tool"));
        let read = ingest_file_with_policy(&db, &picture, &policy).await;
        stopped(read, variable);
        variables.set(variable, Path::new(""));
    }
    assert_eq!(stored(&db).len(), 1);
}

/// The stand-in for `pdftotext` is there when the run starts and gone later: before the next
/// document, or while one is read.
// unix-only: the stand-ins are `sh` scripts with an executable bit, which Windows does not start
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn tool_path_a_program_that_is_gone_later_stops_the_run_and_costs_no_text() {
    use crate::test_exec::write_executable;
    let variables = Variables::unset();
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    let line = "A line of running text that is long enough for a stored chunk of its own.";
    write_executable(&file("pdftotext"), &format!("#!/bin/sh\necho '{line}'\n"));
    for name in ["pdfimages", "pdftoppm", "pdfinfo"] {
        write_executable(&file(name), "#!/bin/sh\nexit 0\n");
    }
    variables.set("ARCHON_PDFTOTEXT_BIN", &file("pdftotext"));
    variables.set("ARCHON_PDFIMAGES_BIN", &file("pdfimages"));
    variables.set("ARCHON_PDFTOPPM_BIN", &file("pdftoppm"));
    variables.set("ARCHON_PDFINFO_BIN", &file("pdfinfo"));
    let mut policy = EffectivePolicy::default();
    policy.docs.pdf.use_pdf_native_extractor = false;
    let db = store_in_memory();
    std::fs::write(file("a.pdf"), "%PDF one").unwrap();
    let read = ingest_file_with_policy(&db, &file("a.pdf"), &policy)
        .await
        .unwrap();
    let text = |db: &DbInstance| -> Vec<String> {
        let chunks = store::list_chunks_for_doc(db, &read.document_id).unwrap();
        chunks.into_iter().map(|chunk| chunk.content).collect()
    };
    let before = text(&db);
    assert!(before.concat().contains(line), "{read:?}");

    std::fs::remove_file(file("pdftotext")).unwrap();
    let again =
        crate::reprocess::reprocess_document_with_policy(&db, &read.document_id, &policy).await;
    stopped(again, "ARCHON_PDFTOTEXT_BIN");
    assert_eq!(text(&db), before, "the document is as it was");
    assert_eq!(stored(&db), [DocumentStatus::Ingested]);

    // It removes itself when it is first run: what it gave is not stored as a good document.
    write_executable(&file("pdftotext"), "#!/bin/sh\nrm \"$0\"\necho half\n");
    std::fs::write(file("b.pdf"), "%PDF two").unwrap();
    let half = ingest_file_with_policy(&db, &file("b.pdf"), &policy).await;
    stopped(half, "ARCHON_PDFTOTEXT_BIN");
    let mut now = stored(&db);
    now.sort_by_key(|status| format!("{status:?}"));
    assert_eq!(now, [DocumentStatus::Failed, DocumentStatus::Ingested]);
}
