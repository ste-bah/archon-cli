//! A fault of the run (here: no sidecar script) as `docs reprocess` and `kb ingest` end on
//! it: one error that names the fault once. What it leaves in the store is tested in
//! `archon_knowledge::pipeline::reprocess_stop_tests`.

use super::*;

use archon_docs::models::DocumentStatus;
use archon_docs::vlm::factory::{VlmProviderInitReport, VlmProviderInitStatus};
use archon_knowledge::pipeline::PipelineOptions;

const DEFERRED: PipelineOptions = PipelineOptions {
    defer_index: true,
    defer_layers: false,
};

const FAULT: &str = "its sidecar script was not found";

fn without_a_script(tmp: &Path) -> archon_policy::EffectivePolicy {
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_script = Some(arg(&tmp.join("no_such_sidecar.py")));
    policy
}

fn no_vlm() -> VlmProviderInitReport {
    VlmProviderInitReport {
        status: VlmProviderInitStatus::Disabled,
        provider: String::new(),
        model: String::new(),
        message: String::new(),
    }
}

#[test]
#[serial(pipeline_embed)]
fn docs_reprocess_names_a_fault_of_the_run_once_and_counts_the_documents_left() {
    if !host_runs_the_sidecar() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let db_path = store_path(tmp.path());
    let db = open_store(&db_path);
    let policy = archon_policy::EffectivePolicy::default();
    for tag in ["a", "b", "c"] {
        let pdf = write_pdf(tmp.path(), &format!("{tag}.pdf"));
        let mut bytes = std::fs::read(&pdf).unwrap();
        bytes.extend_from_slice(format!("% {tag}\n").as_bytes());
        std::fs::write(&pdf, bytes).unwrap();
        runtime()
            .block_on(archon_docs::ingest::ingest_file_with_policy(
                &db, &pdf, &policy,
            ))
            .unwrap();
    }
    let docs = archon_docs::store::list_doc_sources(&db).unwrap();
    assert_eq!(docs.len(), 3);

    let policy = without_a_script(tmp.path());
    let err = runtime()
        .block_on(crate::command::docs_reprocess::reprocess_documents(
            &db,
            &db_path,
            &policy,
            &no_vlm(),
            &docs,
            "document evidence",
            DEFERRED,
        ))
        .expect_err("a run that stopped exits non-zero");
    let said = format!("{err:#}");
    assert_eq!(said.matches(FAULT).count(), 1, "{said}");
    assert!(said.contains(&docs[0].document_id), "{said}");
    assert!(said.contains("2 document(s) not attempted"), "{said}");
    for doc in archon_docs::store::list_doc_sources(&db).unwrap() {
        assert_eq!(doc.status, DocumentStatus::Ingested, "{doc:?}");
    }
}

#[test]
#[serial(pipeline_embed)]
fn kb_ingest_names_a_fault_of_the_run_as_such_for_a_url_and_for_a_path() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    if !host_runs_the_sidecar() {
        return;
    }
    let rt = runtime();
    let server = rt.block_on(async {
        let server = MockServer::start().await;
        let page = ResponseTemplate::new(200)
            .insert_header("content-type", "application/pdf")
            .set_body_bytes(table_pdf());
        let get = Mock::given(method("GET")).and(path("/paper.pdf"));
        get.respond_with(page).expect(1).mount(&server).await;
        server
    });
    let tmp = tempfile::tempdir().unwrap();
    let policy = without_a_script(tmp.path());
    let pdf = write_pdf(tmp.path(), "paper.pdf");
    let url = format!("{}/paper.pdf", server.uri());
    for (store, source) in [("url", url), ("path", arg(&pdf))] {
        let db_path = store_path(&tmp.path().join(store));
        let db = open_store(&db_path);
        let err = rt
            .block_on(crate::command::docs::kb_ingest::ingest_source(
                &db,
                &db_path,
                &source,
                None,
                &policy,
                &no_vlm(),
                DEFERRED,
            ))
            .expect_err("a fault of the run exits non-zero");
        let said = format!("{err:#}");
        assert!(said.starts_with("Ingest failed: "), "{store}: {said}");
        assert_eq!(said.matches(FAULT).count(), 1, "{store}: {said}");
        assert!(!said.contains("OCR pipeline failed"), "{store}: {said}");
        assert_eq!(only_document(&db).status, DocumentStatus::Failed);
    }
    rt.block_on(server.verify());
}
