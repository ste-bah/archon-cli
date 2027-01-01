//! Fixtures for the entry-point parity tests: a scratch store in a temporary directory (the
//! vector store sits beside it, as in production), a born-digital PDF built in code (a body
//! paragraph, a captioned ruled table and a second paragraph), a deterministic embedding
//! provider, and readers of the store's relations.
//!
//! The provider stands in for the embedding model only: the model is a 400 MB download, and
//! these tests check that each entry point reaches every stage of the pipeline, not the
//! vectors' quality. Everything else (the handlers, the ingest, the native sidecar, the store,
//! the paragraph and element builders, the vector snapshot) is the production code. The PDF
//! builder and the provider follow `archon_knowledge::pipeline::test_support`, which is private
//! to that crate's tests.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cozo::{DataValue, DbInstance, ScriptMutability};

use archon_docs::embed::LocalEmbeddingProvider;
use archon_docs::errors::DocsError;

const DIM: usize = 8;

/// Embeds a text as its byte histogram folded into `DIM` buckets, normalised.
struct HistogramProvider;

impl LocalEmbeddingProvider for HistogramProvider {
    fn embed_chunks(&self, chunks: &[String]) -> Result<Vec<Vec<f32>>, DocsError> {
        Ok(chunks
            .iter()
            .map(|c| {
                let mut v = vec![1e-3_f32; DIM];
                for b in c.bytes() {
                    v[usize::from(b) % DIM] += 1.0;
                }
                let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                v.iter_mut().for_each(|x| *x /= norm);
                v
            })
            .collect())
    }

    fn embed_query(&self, query: &str) -> Result<Vec<f32>, DocsError> {
        Ok(self.embed_chunks(&[query.to_string()])?.remove(0))
    }

    fn dimension(&self) -> usize {
        DIM
    }

    fn backend_name(&self) -> &'static str {
        "entry-point-parity-histogram"
    }
}

/// The provider of one test, which is the whole process's: taken away on drop, or every ingest
/// of a later test would write vectors through it.
#[must_use = "the provider is taken away when this is dropped"]
pub(super) struct Installed(());

impl Installed {
    fn new(provider: Box<dyn LocalEmbeddingProvider>) -> Self {
        archon_docs::embed::set_provider(provider);
        Self(())
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        archon_docs::embed::clear_provider();
    }
}

/// Installs the deterministic provider. The handlers' `init_embedding` keeps a provider that is
/// already loaded, so no model is resolved or downloaded.
pub(super) fn install_provider() -> Installed {
    Installed::new(Box::new(HistogramProvider))
}

/// Fails every text, as a provider that went away does.
struct FailingProvider;

impl LocalEmbeddingProvider for FailingProvider {
    fn embed_chunks(&self, _: &[String]) -> Result<Vec<Vec<f32>>, DocsError> {
        Err(DocsError::Embedding {
            message: "no embedding today".into(),
        })
    }

    fn embed_query(&self, query: &str) -> Result<Vec<f32>, DocsError> {
        Ok(self.embed_chunks(&[query.to_string()])?.remove(0))
    }

    fn dimension(&self) -> usize {
        DIM
    }

    fn backend_name(&self) -> &'static str {
        "entry-point-parity-failing"
    }
}

/// Installs a provider that embeds nothing, so the audit fails after the text is stored.
pub(super) fn install_failing_provider() -> Installed {
    Installed::new(Box::new(FailingProvider))
}

#[test]
#[serial_test::serial(pipeline_embed)]
fn an_installed_provider_is_gone_when_its_test_ends() {
    for install in [install_provider, install_failing_provider] {
        let provider = install();
        assert!(archon_docs::embed::get_provider().is_some());
        drop(provider);
        assert!(archon_docs::embed::get_provider().is_none());
    }
}

/// The scratch store's path, `<tmp>/store/archon-data.db`, its directory created.
pub(super) fn store_path(tmp: &Path) -> PathBuf {
    let db_path = tmp.join("store").join("archon-data.db");
    std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
    db_path
}

/// The store at `db_path`, opened as the handlers open it, schema ensured.
pub(super) fn open_store(db_path: &Path) -> Arc<DbInstance> {
    let db = archon_docs::acquire_docs_db(db_path).unwrap();
    archon_docs::schema::ensure_doc_schema(&db).unwrap();
    db
}

/// Writes the fixture PDF to `<dir>/<name>` and returns its path.
pub(super) fn write_pdf(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, table_pdf()).unwrap();
    path
}

/// A valid one-page born-digital PDF (correct xref offsets): a body paragraph, a caption
/// "Table 1. ...", a ruled 4 x 3 table and a closing paragraph. Every test writes the same
/// bytes, so two entry points see the same content hash.
pub(super) fn table_pdf() -> Vec<u8> {
    let mut c = String::new();
    let mut y = 720;
    for line in [
        "Entry point parity document about energeia and its paragraphs.",
        "The body text continues here on a second line of the paragraph.",
        "A third line keeps the paragraph long enough to count as body text.",
    ] {
        c.push_str(&format!("BT /F1 11 Tf 72 {y} Td ({line}) Tj ET\n"));
        y -= 15;
    }
    c.push_str("BT /F1 10 Tf 72 640 Td (Table 1. Measured values by group.) Tj ET\n");
    let ys = [620, 600, 580, 560, 540];
    let xs = [72, 192, 312, 432];
    for yy in ys {
        c.push_str(&format!("72 {yy} m 432 {yy} l S\n"));
    }
    for xx in xs {
        c.push_str(&format!("{xx} 620 m {xx} 540 l S\n"));
    }
    let cells = [
        ["Group", "Count", "Mean"],
        ["Alpha", "12", "3.4"],
        ["Beta", "15", "2.9"],
        ["Gamma", "9", "4.1"],
    ];
    for (r, row) in cells.iter().enumerate() {
        for (k, text) in row.iter().enumerate() {
            c.push_str(&format!(
                "BT /F1 10 Tf {} {} Td ({text}) Tj ET\n",
                xs[k] + 6,
                ys[r] - 14
            ));
        }
    }
    let mut y = 500;
    for line in [
        "After the table the discussion of phantasma resumes in a new paragraph.",
        "It runs over two lines so that the layout engine keeps it as text.",
    ] {
        c.push_str(&format!("BT /F1 11 Tf 72 {y} Td ({line}) Tj ET\n"));
        y -= 15;
    }
    pdf_bytes(&c)
}

fn pdf_bytes(content: &str) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref_at = out.len();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
    for off in offsets {
        xref.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.extend_from_slice(xref.as_bytes());
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// The one document in the store; panics, listing them, when there is not exactly one.
pub(super) fn only_document(db: &DbInstance) -> archon_docs::models::SourceDocument {
    let mut docs = archon_docs::store::list_doc_sources(db).unwrap();
    assert_eq!(
        docs.len(),
        1,
        "one document in the scratch store: {docs:#?}"
    );
    docs.remove(0)
}

/// Keys of a layer relation for a document (`para_id` of `doc_paragraphs`, `element_id` of
/// `doc_elements`); empty when the relation was never created.
pub(super) fn layer_keys(db: &DbInstance, relation: &str, document_id: &str) -> BTreeSet<String> {
    let key = if relation == "doc_paragraphs" {
        "para_id"
    } else {
        "element_id"
    };
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    match db.run_script(
        &format!("?[k] := *{relation}{{{key}: k, document_id}}, document_id = $did"),
        params,
        ScriptMutability::Immutable,
    ) {
        Ok(rows) => rows
            .rows
            .into_iter()
            .map(|r| match &r[0] {
                DataValue::Str(s) => s.to_string(),
                other => panic!("{relation}.{key} is not a string: {other:?}"),
            })
            .collect(),
        Err(e)
            if e.to_string()
                .contains("Cannot find requested stored relation") =>
        {
            BTreeSet::new()
        }
        Err(e) => panic!("read {relation}: {e}"),
    }
}

/// What one entry point left in the store for its document, read from the relations.
#[derive(Debug)]
pub(super) struct StoreState {
    pub chunks: usize,
    pub indexed: usize,
    pub unindexed_in_store: usize,
    pub paragraphs: BTreeSet<String>,
    pub elements: BTreeSet<String>,
}

pub(super) fn store_state(db: &DbInstance, document_id: &str) -> StoreState {
    let chunks = archon_docs::store::list_chunks_for_doc(db, document_id).unwrap();
    StoreState {
        chunks: chunks.len(),
        indexed: chunks
            .iter()
            .filter(|c| c.embedding_status == "indexed")
            .count(),
        unindexed_in_store: archon_docs::store::count_unindexed_ingested_chunks(db).unwrap(),
        paragraphs: layer_keys(db, "doc_paragraphs", document_id),
        elements: layer_keys(db, "doc_elements", document_id),
    }
}

/// The parity assertion every in-process test makes after its single call: chunks stored and
/// none pending (the completion audit's own check, read from the store), `doc_paragraphs` and
/// `doc_elements` rows present. The layer stages run for a document only when its audit row
/// passed (`archon_knowledge::pipeline::stages`), so layer rows are the audit's verdict too. The
/// engine was the default one, `tsv`: the others record figure placements, of a PDF without a
/// figure too, and the document has no such record.
pub(super) fn assert_every_stage_ran(entry: &str, db: &DbInstance, document_id: &str) {
    let s = store_state(db, document_id);
    assert!(s.chunks > 0, "{entry}: the ingest stored no chunk: {s:?}");
    assert_eq!(
        s.indexed, s.chunks,
        "{entry}: the index stage left chunks pending: {s:?}"
    );
    assert_eq!(
        s.unindexed_in_store, 0,
        "{entry}: the completion audit is not green: {s:?}"
    );
    assert!(
        !s.paragraphs.is_empty(),
        "{entry}: no doc_paragraphs rows: {s:?}"
    );
    assert!(
        !s.elements.is_empty(),
        "{entry}: no doc_elements rows: {s:?}"
    );
    let placed = archon_docs::pdf_native_source::figure_placements_for_doc(db, document_id);
    assert_eq!(placed.unwrap(), None, "{entry}: not the default engine");
}
