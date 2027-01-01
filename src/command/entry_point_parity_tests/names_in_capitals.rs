//! A PDF whose extension is written in capitals is the same PDF: it is read by itself and in a
//! folder, and one content under two spellings is one document.

use super::*;

/// `docs ingest --yes <source>` into a fresh store, which then holds one document with every layer.
fn one_document_from(tmp: &Path, source: &Path) -> archon_docs::models::SourceDocument {
    let db_path = store_path(tmp);
    let _env = DocsDbEnv::set(&db_path);
    run_docs(&["docs", "ingest", "--yes", &arg(source)]);
    let db = open_store(&db_path);
    let document = only_document(&db);
    assert_every_stage_ran("docs ingest", &db, &document.document_id);
    document
}

#[test]
#[serial(pipeline_embed)]
fn a_pdf_named_in_capitals_is_read_by_itself_and_in_a_folder() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    for in_a_folder in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let papers = tmp.path().join("papers");
        std::fs::create_dir(&papers).unwrap();
        let pdf = write_pdf(&papers, "REPORT.PDF");
        let source = if in_a_folder { &papers } else { &pdf };
        let document = one_document_from(tmp.path(), source);
        assert_eq!(document.media_type, "application/pdf");
        assert!(document.source_path.ends_with("REPORT.PDF"));
    }
}

#[test]
#[serial(pipeline_embed)]
fn one_pdf_under_two_spellings_of_its_extension_is_one_document() {
    if !host_runs_the_sidecar() {
        return;
    }
    let _provider = install_provider();
    let tmp = tempfile::tempdir().unwrap();
    // Two folders: some file systems do not tell the two names apart.
    let papers = tmp.path().join("papers");
    for (folder, name) in [("one", "a.pdf"), ("two", "A.PDF")] {
        let folder = papers.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        write_pdf(&folder, name);
    }
    one_document_from(tmp.path(), &papers);
    // Alone, each is the document that is already there.
    let db_path = store_path(tmp.path());
    let _env = DocsDbEnv::set(&db_path);
    run_docs(&["docs", "ingest", "--yes", &arg(&papers.join("two/A.PDF"))]);
    only_document(&open_store(&db_path));
}
