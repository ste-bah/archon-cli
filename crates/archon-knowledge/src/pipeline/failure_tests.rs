//! A document that fails is named in the run's error with the reason, on one line, whichever way it
//! came in.

use super::test_support::*;
use super::*;

#[tokio::test]
#[serial_test::serial(pipeline_embed)]
async fn a_failed_document_is_named_with_its_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, db_path) = store(tmp.path());
    let folder = tmp.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    let damaged = folder.join("damaged.txt");
    std::fs::write(&damaged, "The difference is signifcant.\n").unwrap();

    let options = PipelineOptions::default();
    for what in ["a file", "its folder", "a reprocess"] {
        let docs = archon_docs::store::list_doc_sources(&db).unwrap_or_default();
        let source = match what {
            "a file" => IngestSource::Path(&damaged),
            "its folder" => IngestSource::Path(&folder),
            _ => IngestSource::Reprocess(&docs),
        };
        let report = ingest_path(
            &db,
            Some(&db_path),
            source,
            &EffectivePolicy::default(),
            options,
            &mut |_| {},
        )
        .await
        .expect("the ingest stage runs");
        assert_eq!(report.ingest_failures.len(), 1, "{what}: {report:#?}");
        let said = &report.ingest_failures[0];
        assert!(
            said.starts_with(&damaged.display().to_string()),
            "{what}: {said}"
        );
        assert!(said.contains("ligature dropout"), "{what}: {said}");
        assert!(said.contains("\"signifcant\""), "{what}: {said}");
        assert_eq!(said.lines().count(), 1, "{what}: {said}");
    }
}
