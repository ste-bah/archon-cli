use thiserror::Error;

#[derive(Error, Debug)]
pub enum DocsError {
    #[error("OCR API error: {message}")]
    OcrApi {
        message: String,
        status_code: Option<u16>,
    },

    #[error("OCR rate limited: retry after {retry_after_secs}s — {message}")]
    OcrRateLimit {
        retry_after_secs: u64,
        message: String,
    },

    #[error("OCR timeout: {message}")]
    OcrTimeout { message: String },

    #[error("OCR file error ({path}): {message}")]
    OcrFile { path: String, message: String },

    #[error("OCR authentication failed: {message}")]
    OcrAuthentication { message: String },

    #[error("{0}")]
    StoreBusy(#[from] archon_cozo::StoreBusy),

    #[error("Storage error: {message}")]
    Storage { message: String },

    #[error("Validation error: {message}")]
    Validation { message: String },

    #[error("Unsupported media type: {media_type}")]
    UnsupportedMediaType { media_type: String },

    #[error("Embedding error: {message}")]
    Embedding { message: String },

    #[error("Retrieval error: {message}")]
    Retrieval { message: String },

    #[error("Model not configured: {message}")]
    ModelNotConfigured { message: String },

    #[error("VLM policy denied: {message}")]
    VlmPolicyDenied { message: String },

    #[error("VLM provider error ({provider}): {message}")]
    VlmProvider {
        provider: String,
        message: String,
        status_code: Option<u16>,
    },

    #[error("VLM rate limited ({provider}): retry after {retry_after_secs}s — {message}")]
    VlmRateLimit {
        provider: String,
        retry_after_secs: u64,
        message: String,
    },

    #[error("VLM authentication failed ({provider}): {message}")]
    VlmAuthentication { provider: String, message: String },

    #[error("VLM timeout ({provider}): {message}")]
    VlmTimeout { provider: String, message: String },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error(
        "the vectors of this store were made by {providers}, and the current embedding provider is {provider}. Run 'archon docs index --all' to make them again."
    )]
    VectorsFromAnotherProvider { providers: String, provider: String },

    /// The provider keeps its name when its model changes; the length of the vectors tells.
    #[error(
        "the vectors of this store were made by another model of {provider}: they are longer or shorter than those of the current one. Run 'archon docs index --all' to make them again."
    )]
    VectorsFromAnotherModel { provider: String },

    #[error("this store has no vectors. Run 'archon docs index --all' to make them.")]
    NoVectors,

    #[error(
        "this store has no vectors, but an older vector folder still has some: {folder}. 'archon docs vector-status' says how to bring them back."
    )]
    VectorsLeftBehind { folder: String },
}

// ---------------------------------------------------------------------------
// CozoDB version-coupled string matchers
// ---------------------------------------------------------------------------

/// Substring that Cozo 0.7.x returns when a queried relation does not exist.
/// If Cozo changes phrasing in a future version, update here only.
pub const COZO_RELATION_NOT_FOUND: &str = "Cannot find requested stored relation";

/// Substring that Cozo 0.7.x returns when a query vector has another length than those of the index.
pub const COZO_VECTOR_LENGTH_MISMATCH: &str = "query vector dimension mismatch";

/// Phrases Cozo 0.7.x uses for "relation already exists" errors.
/// Used by `run_create` to suppress idempotent-create errors.
pub const COZO_RELATION_ALREADY_EXISTS: &[&str] = &["conflicts with an existing", "already exists"];

/// In the error `pdf_native_script.rs` gives when the extractor is on and no sidecar script is found
/// (`not_found`), at its start or after the reason why the embedded copy is none. The test below builds that error through
/// `PdfNativeSource::from_policy`, so a rewording there fails it.
const SIDECAR_SCRIPT_NOT_FOUND: &str = "pdf-native extractor is on (use_pdf_native_extractor = true) but its sidecar script was not found";

impl DocsError {
    /// True when the error says why the store has no vector for the current provider. Search by
    /// meaning has no answer then; word search has.
    pub(crate) fn is_about_the_vectors(&self) -> bool {
        matches!(
            self,
            DocsError::VectorsFromAnotherProvider { .. }
                | DocsError::VectorsFromAnotherModel { .. }
                | DocsError::VectorsLeftBehind { .. }
                | DocsError::NoVectors
        )
    }

    /// True when the native extractor's environment is missing: a required dependency (the
    /// sidecar's exit 4), or the sidecar script itself (not found where it was named or looked
    /// for, or its embedded copy cannot be written). Either fails every born-digital
    /// document after this one too, so an ingest or reprocess run stops on it rather than going
    /// on to the next document.
    pub fn is_missing_environment(&self) -> bool {
        matches!(self, DocsError::Validation { message }
            if message.starts_with(crate::pdf_native_source::MISSING_ENVIRONMENT)
                || message.contains(SIDECAR_SCRIPT_NOT_FOUND))
    }

    /// True when the failure is the run's, not the document's, so an ingest or reprocess stops on
    /// it: a missing environment, or a setting to correct rather than something to install (an
    /// `ARCHON_EQUATIONS_DIR` that names no folder, a script that cannot read a test PDF, a
    /// temporary folder that cannot be written to, a variable that names no program).
    pub fn stops_the_run(&self) -> bool {
        self.is_missing_environment()
            || matches!(self, DocsError::Validation { message }
                if message.starts_with(crate::pdf_native_source::EQUATIONS_DIR_FAULT)
                    || message.starts_with(crate::pdf_native_source::SCRIPT_FAULT)
                    || message.starts_with(crate::pdf_native_source::TEST_PDF_FAULT)
                    || message.starts_with(crate::tool_path::VARIABLE_FAULT))
    }

    /// True when a reprocess stops on it: [`Self::stops_the_run`], and a sidecar tree this binary
    /// cannot read, which says that the two are not of one commit. An ingest goes on past such a
    /// document, for it loses nothing; a reprocess would clear the next one to find out.
    pub fn stops_a_reprocess(&self) -> bool {
        self.stops_the_run()
            || matches!(self, DocsError::Validation { message }
                if message.starts_with(crate::pdf_native_source::UNREADABLE_TREE))
    }

    /// Preserve the retry/pause category across the anyhow/docs boundary.
    pub(crate) fn storage(error: impl Into<anyhow::Error>) -> Self {
        let error = error.into();
        if let Some(busy) = archon_cozo::StoreBusy::find(error.as_ref()) {
            return Self::StoreBusy(busy.clone());
        }
        Self::Storage {
            message: format!("{error:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sidecar_script_not_found_is_a_missing_environment() {
        // The real error, as `PdfNativeSource::from_policy` gives it for a named
        // script that is not there (the embedded copy's failure ends in the same error).
        let dir = tempfile::tempdir().unwrap();
        let pdf = archon_policy::PdfPolicy {
            use_pdf_native_extractor: true,
            pdf_native_script: Some(dir.path().join("absent.py").to_string_lossy().into_owned()),
            ..Default::default()
        };
        let err = match crate::pdf_native_source::PdfNativeSource::from_policy(&pdf) {
            Err(e) => e,
            Ok(_) => panic!("a named script that is not there is an error"),
        };
        assert!(err.is_missing_environment() && err.stops_the_run(), "{err}");
    }

    #[test]
    fn another_validation_error_is_not_a_missing_environment() {
        let err = DocsError::Validation {
            message: "document not found: doc-1".into(),
        };
        assert!(!err.is_missing_environment() && !err.stops_the_run());
    }

    #[test]
    fn a_busy_store_is_a_pause_of_one_document_and_does_not_stop_the_run() {
        // A reprocess over several documents goes on past it.
        let busy = DocsError::StoreBusy(archon_cozo::StoreBusy {
            context: "reserve document content hash".into(),
            attempts: 3,
            detail: "database is locked".into(),
        });
        assert!(!busy.stops_the_run(), "{busy}");
    }
}
