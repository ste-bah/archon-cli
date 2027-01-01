//! `archon docs delete <TARGET>` — permanently remove ingested documents.
//!
//! TARGET resolution is shared with `docs reprocess` (document ID, source path, or source path
//! prefix). Unlike reprocess, delete drops the `doc_sources` row, which is what releases the
//! content-hash dedupe registration and lets identical content be ingested again.

use anyhow::Result;
use archon_docs::models::SourceDocument;
use cozo::DbInstance;

pub(crate) fn handle_delete(target: &str, yes: bool) -> Result<()> {
    let db = crate::command::docs_reprocess::open_docs_db()?;
    delete_documents(&db, target, yes)
}

pub(crate) fn delete_documents(db: &DbInstance, target: &str, yes: bool) -> Result<()> {
    let docs = crate::command::docs_reprocess::resolve_target_documents(db, target)?;
    // A prefix that fans out across several documents is the easy way to delete far more than
    // intended, so that case needs an explicit confirmation. A single unambiguous match does not.
    if docs.len() > 1 && !yes {
        anyhow::bail!(
            "target `{target}` matches {} documents; re-run with --yes to delete them all:\n{}",
            docs.len(),
            preview(&docs)
        );
    }

    let mut deleted_chunks = 0usize;
    let mut failed = 0usize;
    for doc in &docs {
        match archon_docs::delete::delete_document(db, &doc.document_id) {
            Ok(result) => {
                deleted_chunks += result.chunks;
                println!(
                    "Deleted: {}  {}  ({} chunk(s), {} page(s), {} vector(s))",
                    result.document_id,
                    result.source_path,
                    result.chunks,
                    result.pages,
                    result.vectors
                );
            }
            Err(err) => {
                failed += 1;
                println!("Failed: {}  {err}", doc.document_id);
            }
        }
    }

    println!(
        "Deleted {} document(s), {deleted_chunks} chunk(s) total",
        docs.len() - failed
    );
    if failed > 0 {
        anyhow::bail!("delete completed with {failed} failed document(s)");
    }
    Ok(())
}

fn preview(docs: &[SourceDocument]) -> String {
    const MAX: usize = 10;
    let mut lines = docs
        .iter()
        .take(MAX)
        .map(|doc| format!("  {}  {}", doc.document_id, doc.source_path))
        .collect::<Vec<_>>();
    if docs.len() > MAX {
        lines.push(format!("  ... and {} more", docs.len() - MAX));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use archon_docs::ingest::ingest_file_with_policy;
    use archon_docs::store;
    use cozo::DbInstance;

    use super::*;

    fn test_db() -> DbInstance {
        let db = DbInstance::new("mem", "", "").unwrap();
        archon_docs::schema::ensure_doc_schema(&db).unwrap();
        db
    }

    /// The process's working directory for a while, put back on drop.
    struct WorkingDir(std::path::PathBuf);

    impl WorkingDir {
        fn enter(dir: &std::path::Path) -> Self {
            let previous = std::env::current_dir().unwrap();
            std::env::set_current_dir(dir).unwrap();
            Self(previous)
        }
    }

    impl Drop for WorkingDir {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).unwrap();
        }
    }

    /// Exact mode keeps the assertion free of any embedding provider.
    fn search_exact(db: &DbInstance, query: &str) -> Vec<archon_docs::retrieval::SearchResult> {
        archon_docs::retrieval::search_with_mode(
            db,
            query,
            10,
            archon_docs::retrieval::SearchMode::Exact,
            archon_docs::retrieval::RetrievalWeights::default(),
        )
        .unwrap()
        .results
    }

    async fn ingest(db: &DbInstance, path: &std::path::Path, body: &str) -> String {
        fs::write(path, body).unwrap();
        let policy = archon_policy::EffectivePolicy::default();
        ingest_file_with_policy(db, path, &policy)
            .await
            .unwrap()
            .document_id
    }

    #[tokio::test]
    #[serial_test::serial(pipeline_embed)]
    async fn delete_by_document_id_removes_the_document() {
        let db = test_db();
        let dir = tempfile::tempdir().unwrap();
        let doc_id = ingest(&db, &dir.path().join("a.md"), "Wave one is impulsive.\n").await;

        delete_documents(&db, &doc_id, false).unwrap();

        assert!(store::get_doc_source(&db, &doc_id).unwrap().is_none());
    }

    /// The motivating bug: a killed ingest leaves the `doc_sources` row (and therefore the
    /// content-hash registration) behind, so re-ingesting the same bytes is skipped as a
    /// duplicate. Delete has to clear that, or the command does not actually unblock anything.
    #[tokio::test]
    #[serial_test::serial(pipeline_embed)]
    async fn deleted_content_reingests_as_new_and_search_forgets_it() {
        let db = test_db();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("elliott.md");
        let body = "Wave one starts the impulse and wave two retraces.\n";
        fs::write(&path, body).unwrap();
        let policy = archon_policy::EffectivePolicy::default();

        let first = ingest_file_with_policy(&db, &path, &policy).await.unwrap();
        assert!(first.was_new);
        assert!(!search_exact(&db, "impulse").is_empty());

        // Before the delete, identical bytes are refused as a duplicate.
        let duplicate = ingest_file_with_policy(&db, &path, &policy).await.unwrap();
        assert!(!duplicate.was_new);

        delete_documents(&db, &first.document_id, false).unwrap();

        assert!(
            store::get_doc_source(&db, &first.document_id)
                .unwrap()
                .is_none()
        );
        assert!(
            store::list_chunks_for_doc(&db, &first.document_id)
                .unwrap()
                .is_empty()
        );
        assert!(
            search_exact(&db, "impulse").is_empty(),
            "deleted document still surfaces in search"
        );

        let again = ingest_file_with_policy(&db, &path, &policy).await.unwrap();
        assert!(
            again.was_new,
            "identical content must ingest as new after delete"
        );
        assert_ne!(again.document_id, first.document_id);
        assert!(!search_exact(&db, "impulse").is_empty());
    }

    #[tokio::test]
    #[serial_test::serial(pipeline_embed)]
    async fn prefix_delete_of_many_documents_requires_yes() {
        let db = test_db();
        let dir = tempfile::tempdir().unwrap();
        let first = ingest(&db, &dir.path().join("a.md"), "Wave one is impulsive.\n").await;
        let second = ingest(&db, &dir.path().join("b.md"), "Wave two retraces deeply.\n").await;
        let prefix = dir.path().to_string_lossy().to_string();

        let err = delete_documents(&db, &prefix, false).unwrap_err();
        assert!(err.to_string().contains("matches 2 documents"));
        assert!(store::get_doc_source(&db, &first).unwrap().is_some());
        assert!(store::get_doc_source(&db, &second).unwrap().is_some());

        delete_documents(&db, &prefix, true).unwrap();

        assert!(store::get_doc_source(&db, &first).unwrap().is_none());
        assert!(store::get_doc_source(&db, &second).unwrap().is_none());
    }

    /// `docs delete` must not open (and therefore create and lock) a vector store
    /// under the process's working directory.
    ///
    /// The bug only reproduces from here, not from `archon-docs`'s own `--lib` tests: with
    /// `cfg(test)` set, `vector_store::default_store_dir()` returns a temp path, whereas a
    /// non-test dependency (this bin) gets `<cwd>/.archon/doc-vector-store`. That is why CI saw
    /// the two upstream `docs_delete` tests contend for `<checkout>/.archon/doc-vector-store`.
    ///
    /// The database here lives under a temp `.archon`, so the store beside it is
    /// `<temp>/.archon/doc-vector-store`; an absent store is nothing to remove, and the delete
    /// may create neither it nor anything under the cwd.
    #[tokio::test]
    #[serial_test::serial(pipeline_embed)]
    async fn delete_creates_no_vector_store_under_the_working_directory() {
        let cwd = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();

        let db_path = home.path().join(".archon").join("archon-data.db");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        let config = archon_cozo::CozoGuardConfig::for_db_path(&db_path);
        let db = archon_cozo::open_sqlite_guarded_instance(
            &db_path.to_string_lossy(),
            "delete does not create a store under the cwd",
            config,
        )
        .unwrap()
        .db_arc();
        archon_docs::schema::ensure_doc_schema(&db).unwrap();

        let source = tempfile::tempdir().unwrap();
        let path = source.path().join("notes.md");
        fs::write(&path, "A delete must not create a vector store.\n").unwrap();
        let policy = archon_policy::EffectivePolicy::default();
        let doc = ingest_file_with_policy(&db, &path, &policy).await.unwrap();

        let beside = home.path().join(".archon").join("doc-vector-store");
        assert!(!beside.exists(), "the ingest embedded nothing");

        let deleted = {
            let _in_cwd = WorkingDir::enter(cwd.path());
            delete_documents(&db, &doc.document_id, false)
        };
        deleted.expect("a delete succeeds when the database has no vector store");

        let under_cwd = cwd.path().join(".archon");
        assert!(
            !under_cwd.exists(),
            "delete created {}: the store must resolve from the database's own root",
            under_cwd.display()
        );
        assert!(
            !beside.exists(),
            "delete created a store beside a database that had none; there was nothing to remove"
        );
    }

    /// With the database outside the project (the shape `ARCHON_DOCS_DB_PATH` gives it) and
    /// no store named, the store every writer opens for it is the one beside it, and `docs delete`
    /// removes the document's vectors from that store: `docs vector-prune` then finds no orphan,
    /// and nothing appears under the working directory.
    ///
    /// Here, unlike in `archon-docs`'s own tests, the crate is built without `cfg(test)`, so the
    /// working-directory default is the real `<cwd>/.archon/doc-vector-store`, not a temp path.
    /// The vector is planted through `acquire_for_db`, the writers' resolver; the
    /// archon-docs test
    /// `delete_removes_the_vector_ingest_wrote_when_the_database_lives_elsewhere` covers the
    /// same delete with ingest's own indexing writing the vector.
    #[tokio::test]
    #[serial_test::serial(pipeline_embed)]
    async fn delete_removes_the_vectors_of_a_database_outside_the_project() {
        use archon_docs::vector_store::{DocVectorStore, VectorWrite, store_dir_for_db};

        assert!(
            std::env::var_os("ARCHON_DOC_VECTOR_STORE_DIR").is_none(),
            "ARCHON_DOC_VECTOR_STORE_DIR must be unset here"
        );
        let project = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let db_path = elsewhere.path().join("store").join("archon-data.db");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        let db = archon_docs::acquire_docs_db(&db_path).unwrap();
        archon_docs::schema::ensure_doc_schema(&db).unwrap();
        let source = tempfile::tempdir().unwrap();
        let path = source.path().join("note.txt");
        fs::write(&path, "A note whose vector must leave with it.\n").unwrap();
        let policy = archon_policy::EffectivePolicy::default();
        let doc = ingest_file_with_policy(&db, &path, &policy).await.unwrap();
        let chunk_ids = store::list_chunks_for_doc(&db, &doc.document_id)
            .unwrap()
            .into_iter()
            .map(|chunk| chunk.chunk_id)
            .collect::<Vec<_>>();
        assert!(!chunk_ids.is_empty(), "the note must produce a chunk");

        let in_project = WorkingDir::enter(project.path());
        let planted = DocVectorStore::acquire_for_db(&db).and_then(|store| {
            let embedding = [0.6_f32, 0.8];
            let writes = chunk_ids
                .iter()
                .map(|chunk_id| VectorWrite {
                    chunk_id,
                    content_hash: "",
                    provider: "bin-test",
                    embedding: &embedding,
                })
                .collect::<Vec<_>>();
            store.put_vectors(&writes)?;
            Ok(store)
        });
        let deleted = delete_documents(&db, &doc.document_id, false);
        drop(in_project);
        let store = planted.expect("plant the document's vectors in the writers' store");
        deleted.expect("delete the document");

        // The store's path has its links resolved, and macOS has one in the temporary folder's path.
        let beside = archon_cozo::canonical_resource_path(db_path.parent().unwrap()).unwrap();
        assert_eq!(
            store_dir_for_db(&db),
            beside.join("doc-vector-store"),
            "the writers' store must be the one beside the database"
        );
        let left = store.list_vector_chunk_ids().unwrap();
        assert!(
            left.is_empty(),
            "docs vector-prune would report orphan vectors after the delete: {left:?}"
        );
        assert!(
            !project.path().join(".archon").exists(),
            "nothing may create {} when the database lives elsewhere",
            project.path().join(".archon").display()
        );
    }

    #[test]
    fn delete_of_nonexistent_target_errors() {
        let db = test_db();
        let err = delete_documents(&db, "doc-nope", false).unwrap_err();
        assert!(err.to_string().contains("no documents matched target"));
    }
}
