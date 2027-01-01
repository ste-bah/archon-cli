use std::path::PathBuf;

pub(super) const DEFAULT_STORE_DIR: &str = "doc-vector-store";

/// The store beside the database `db` at `config_root` — the same `.archon` directory the
/// database lives in, so a delete or prune never creates a store under the process's working
/// directory instead: two tests running from one repository checkout would then contend for
/// `<checkout>/.archon/doc-vector-store` and one delete would fail.
///
/// An explicit `ARCHON_DOC_VECTOR_STORE_DIR` still wins: a caller that named a store means it.
pub fn store_dir_for_config_root(config_root: &std::path::Path) -> PathBuf {
    if let Some(path) = std::env::var_os("ARCHON_DOC_VECTOR_STORE_DIR") {
        return PathBuf::from(path);
    }
    config_root.join(DEFAULT_STORE_DIR)
}

/// The configuration root a database at `db_path` belongs to: its parent directory (`.archon`),
/// so `<root>/.archon/archon-data.db` resolves to `<root>/.archon`.
pub fn config_root_for_db_path(db_path: &std::path::Path) -> PathBuf {
    db_path
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The one place the raw vector store of database `db` is resolved. Every writer
/// (eager and batch indexing, the embedding cache, the HNSW snapshot), every reader (semantic
/// search, `docs vector-status`/`-prune`/`-migrate`/`-compact`) and every remover (`docs
/// delete`, reprocess) goes through here, so they cannot disagree about where a document's
/// vectors are.
///
/// In order:
/// - `ARCHON_DOC_VECTOR_STORE_DIR`, when set: a caller that named a store means it.
/// - a database with a file path: the store beside it, `<database's directory>/doc-vector-store`
///   ([`store_dir_for_config_root`] of [`config_root_for_db_path`]). For the default
///   `<project>/.archon/archon-data.db` that is `<project>/.archon/doc-vector-store`, as it always
///   was; for a database named by `ARCHON_DOCS_DB_PATH` or `ARCHON_EVIDENCE_DB_PATH` it is the
///   store next to that database, never one under the working directory.
/// - a database with no file path (in-memory): [`default_store_dir`], since it has no
///   configuration root of its own.
///
/// A writer that resolved the directory on its own would use `<cwd>/.archon/doc-vector-store`,
/// so with the database elsewhere a delete would find no store, remove nothing and report
/// success.
pub fn store_dir_for_db(db: &cozo::DbInstance) -> PathBuf {
    match archon_cozo::guarded_config_for(db).and_then(|config| config.database_path()) {
        Some(db_path) => store_dir_for_config_root(&config_root_for_db_path(&db_path)),
        None => default_store_dir(),
    }
}

/// Whether the store for `db` must be opened even though its directory does not exist yet: only
/// when `ARCHON_DOC_VECTOR_STORE_DIR` names it. A remover uses this to tell "no store, nothing
/// to remove" from "the store the caller named".
pub(super) fn store_is_named() -> bool {
    std::env::var_os("ARCHON_DOC_VECTOR_STORE_DIR").is_some()
}

/// The store of a database that has no file path (in-memory), as [`store_dir_for_db`] resolves
/// it: `ARCHON_DOC_VECTOR_STORE_DIR`, else a per-thread temporary directory under `cfg(test)`,
/// else `<cwd>/.archon/doc-vector-store`. Open a database's store through `store_dir_for_db`,
/// not this.
pub fn default_store_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("ARCHON_DOC_VECTOR_STORE_DIR") {
        return PathBuf::from(path);
    }
    #[cfg(test)]
    {
        std::env::temp_dir()
            .join(format!("archon-{DEFAULT_STORE_DIR}-tests"))
            .join(format!(
                "test-{}-{}",
                std::process::id(),
                test_thread_suffix()
            ))
    }
    #[cfg(not(test))]
    {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".archon")
            .join(DEFAULT_STORE_DIR)
    }
}

pub(super) fn num_parallelism() -> i32 {
    std::thread::available_parallelism()
        .map(|count| count.get().min(8) as i32)
        .unwrap_or(2)
}

#[cfg(test)]
pub(super) fn test_thread_suffix() -> String {
    format!("{:?}", std::thread::current().id())
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect()
}
