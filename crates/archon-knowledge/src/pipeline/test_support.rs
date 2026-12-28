//! Fixtures for the pipeline tests: an on-disk store in a temporary directory (the vector store
//! sits beside it, as in production), a born-digital PDF with a body paragraph, a captioned ruled
//! table and a second paragraph, and a deterministic embedding provider.
//!
//! The provider stands in for the embedding model only: the model is a 400 MB download, and
//! what these tests check is the pipeline's sequencing and the rows each stage writes, not
//! the vectors' quality. Everything else (the ingest, the native sidecar, the store, the
//! paragraph and element builders, the vector snapshot) is the production code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cozo::{DataValue, DbInstance, ScriptMutability};

use archon_docs::embed::LocalEmbeddingProvider;
use archon_docs::errors::DocsError;

const DIM: usize = 8;

/// Embeds a text as its byte histogram folded into `DIM` buckets, normalised.
pub(super) struct HistogramProvider;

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
        "pipeline-test-histogram"
    }
}

pub(super) fn install_provider() {
    archon_docs::embed::set_provider(Box::new(HistogramProvider));
}

/// A store at `<tmp>/store/archon-data.db`, schema ensured.
pub(super) fn store(tmp: &Path) -> (Arc<DbInstance>, PathBuf) {
    let db_path = tmp.join("store").join("archon-data.db");
    std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
    let db = archon_docs::acquire_docs_db(&db_path).unwrap();
    archon_docs::schema::ensure_doc_schema(&db).unwrap();
    (db, db_path)
}

/// A valid one-page born-digital PDF (correct xref offsets): a body paragraph, a caption
/// "Table 1. ...", a ruled 4 x 3 table and a closing paragraph. `tag` goes into the first line
/// so two fixtures differ in content hash.
pub(super) fn table_pdf(tag: &str) -> Vec<u8> {
    let mut c = String::new();
    let mut y = 720;
    for line in [
        format!("Pipeline test document {tag} about energeia and its paragraphs."),
        "The body text continues here on a second line of the paragraph.".to_string(),
        "A third line keeps the paragraph long enough to count as body text.".to_string(),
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

/// `(chunks, chunks indexed)` of a document, read from `doc_chunks`.
pub(super) fn chunk_counts(db: &DbInstance, document_id: &str) -> (usize, usize) {
    let chunks = archon_docs::store::list_chunks_for_doc(db, document_id).unwrap();
    let indexed = chunks
        .iter()
        .filter(|c| c.embedding_status == "indexed")
        .count();
    (chunks.len(), indexed)
}

/// Rows of a layer relation for a document; 0 when the relation was never created.
pub(super) fn layer_rows(db: &DbInstance, relation: &str, document_id: &str) -> usize {
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    let key = if relation == "doc_paragraphs" {
        "para_id"
    } else {
        "element_id"
    };
    match db.run_script(
        &format!("?[k] := *{relation}{{{key}: k, document_id}}, document_id = $did"),
        params,
        cozo::ScriptMutability::Immutable,
    ) {
        Ok(rows) => rows.rows.len(),
        Err(e)
            if e.to_string()
                .contains("Cannot find requested stored relation") =>
        {
            0
        }
        Err(e) => panic!("read {relation}: {e}"),
    }
}

/// Sets every chunk of `document_id` back to `pending`: a document stored while no embedding
/// provider was loaded (the ingest embeds inline whenever one is, and the tests share one
/// process-wide provider).
pub(super) fn mark_chunks_pending(db: &DbInstance, document_id: &str) {
    let mut params = BTreeMap::new();
    params.insert("did".to_string(), DataValue::from(document_id));
    db.run_script(
        "?[chunk_id, embedding_status] := *doc_chunks{chunk_id, document_id}, \
         document_id = $did, embedding_status = 'pending' \
         :update doc_chunks {chunk_id => embedding_status}",
        params,
        ScriptMutability::Mutable,
    )
    .unwrap();
}

/// The default policy with the `hybrid` engine asked for.
pub(super) fn hybrid_policy() -> archon_policy::EffectivePolicy {
    let mut policy = archon_policy::EffectivePolicy::default();
    policy.docs.pdf.pdf_native_engine = archon_policy::PdfNativeEngine::Hybrid;
    policy
}

/// `table_pdf(tag)` at `dir/name`, or `None` on a host that cannot run the sidecar's default
/// engine: no pdftotext, or no Python. Then a line names the test and what is missing, or where
/// the runner declares it (`ARCHON_TEST_REQUIRE_PDF_TOOLS=1`) the test fails
/// (`archon_test_support::pdf_test_gate`).
pub(super) fn write_pdf(dir: &Path, name: &str, tag: &str) -> Option<PathBuf> {
    write_pdf_if(dir, name, tag, None)
}

/// The same for a test that runs the `hybrid` engine: the host needs its packages too, under the
/// sidecar's interpreter (declared by `ARCHON_TEST_REQUIRE_PDF_PACKAGES=1`).
pub(super) fn write_pdf_for_hybrid(dir: &Path, name: &str, tag: &str) -> Option<PathBuf> {
    let imports = "import pymupdf, pymupdf.layout, pymupdf4llm";
    write_pdf_if(dir, name, tag, Some(imports))
}

fn write_pdf_if(dir: &Path, name: &str, tag: &str, imports: Option<&str>) -> Option<PathBuf> {
    use archon_test_support::pdf_test_gate::{Lack, PdfTool};
    let pdf = archon_policy::EffectivePolicy::default().docs.pdf;
    let python = archon_docs::pdf_native_source::PdfNativeSource::interpreter_for(&pdf).0;
    let mut lacks = Vec::new();
    if std::process::Command::new("pdftotext")
        .arg("-v")
        .output()
        .is_err()
    {
        lacks.push(Lack::new(PdfTool::Poppler, "poppler's pdftotext"));
    }
    lacks.extend(archon_test_support::pdf_test_gate::missing_python(
        &python, &python, imports,
    ));
    let test = archon_test_support::pdf_test_gate::this_test();
    if !archon_test_support::pdf_test_gate::pdf_tools_present(&test, &lacks) {
        return None;
    }
    let path = dir.join(name);
    std::fs::write(&path, table_pdf(tag)).unwrap();
    Some(path)
}

/// Overwrites one block's `text_hash` of `document_id`: a store whose block row no longer
/// matches its chunk bytes, which the paragraph builder refuses.
pub(super) fn corrupt_one_block(db: &DbInstance, document_id: &str) {
    let blocks = archon_docs::store::list_chunk_blocks_for_doc(db, document_id).unwrap();
    let (chunk_id, rows) = blocks.iter().find(|(_, r)| !r.is_empty()).unwrap();
    let mut params = BTreeMap::new();
    params.insert("cid".to_string(), DataValue::from(chunk_id.as_str()));
    params.insert(
        "bix".to_string(),
        DataValue::from(i64::from(rows[0].block_idx)),
    );
    db.run_script(
        "?[chunk_id, block_idx, text_hash] <- [[$cid, $bix, 'not-the-sha256-of-the-slice']] \
         :update doc_chunk_blocks {chunk_id, block_idx => text_hash}",
        params,
        ScriptMutability::Mutable,
    )
    .unwrap();
}
