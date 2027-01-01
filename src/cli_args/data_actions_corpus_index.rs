//! `archon corpus-index` subcommands: the claim/clause-level corpus index, the
//! document layers built beside it (blocks, paragraphs, elements, annotations, study cards,
//! the snapshot export) and the traversal reads.
//!
//! Split out of `data_actions.rs` to keep both files under the 500-line gate.

/// Actions for `archon corpus-index` — the claim/clause-level corpus index.
#[derive(clap::Subcommand, Debug, Clone, PartialEq)]
pub enum CorpusIndexAction {
    /// Create the corpus_* relations (idempotent)
    EnsureSchema,
    /// Row counts per relation + import audit trail
    Status,
    /// Check the fields of every record in a JSONL/JSON-array file against the relation contract.
    /// Nothing is written, and quotes are not checked: `import clauses <file> --dry-run` does that
    Validate {
        /// Record kind: sources|clauses|claims|edges|tensions|terms|groups
        kind: String,
        /// Path to the intermediate file
        file: std::path::PathBuf,
    },
    /// Per document: how many chunks and sentences have a box, and signs of damaged text.
    /// Prints the totals; the full report goes to corpus-import/corpus-probes.json beside the store
    Probes,
    /// Dump all records of a kind as JSONL (optionally filtered by entry_id or source_id)
    Dump {
        /// Record kind: sources|clauses|claims|edges|tensions|terms|groups
        kind: String,
        /// Restrict to one entry_id (kinds that carry it)
        #[arg(long)]
        entry: Option<String>,
        /// Restrict to one source_id (kinds that carry it — clauses, sources). Use
        /// it for clauses, which have no entry_id column.
        #[arg(long, conflicts_with = "entry")]
        source: Option<String>,
    },
    /// Show one record by id (JSON)
    Show {
        /// Record kind: sources|clauses|claims|edges|tensions|terms|groups
        kind: String,
        /// The record's key value
        id: String,
    },
    /// Validate + batch-import an intermediate; rejected records are quarantined, never dropped,
    /// and make the command exit non-zero after the valid ones are written
    Import {
        /// Record kind: sources|clauses|claims|edges|tensions|terms|groups
        kind: String,
        /// Path to the intermediate file
        file: std::path::PathBuf,
        /// Quarantine sidecar path (default: <file> with its extension replaced, so
        /// clauses.jsonl gives clauses.quarantine.jsonl)
        #[arg(long)]
        quarantine: Option<std::path::PathBuf>,
        /// Validate and report only; write nothing
        #[arg(long)]
        dry_run: bool,
        /// Clauses only (DEFAULT — flag retained for explicitness): verify each anchored
        /// row's quote against its pinned document (verify-quote; exact or similarity
        /// >= 0.90). Rows that fail are quarantined, never written — entries are born
        /// verified. Unanchored rows (no archon text_layer_id) skip the gate. Combines
        /// with --dry-run for a no-write audit.
        #[arg(long, conflicts_with = "no_verify_quotes")]
        verify_quotes: bool,
        /// Clauses only: SKIP the quote-verification gate (NOT recommended — anchored
        /// entries enter the store without a check that the quote stands in its document).
        #[arg(long)]
        no_verify_quotes: bool,
        /// Sources only: allow an incoming row to REPLACE an existing source_id whose
        /// stored identity (sha256/title) differs. Without this, identity conflicts are
        /// quarantined — a keyed upsert would silently cross-wire the old source's clauses.
        #[arg(long)]
        replace_sources: bool,
    },
    /// Remove records by id (verifies existence; requires --yes)
    Remove {
        /// Record kind: sources|clauses|claims|edges|tensions|terms|groups
        kind: String,
        /// The record's key value
        id: Option<String>,
        /// File with one key value per line (batch removal)
        #[arg(long)]
        ids_file: Option<std::path::PathBuf>,
        /// Actually remove (without this flag: report only and exit non-zero)
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Full-text search over the index itself — clause quotes and claim texts.
    /// This is the discovery surface dump/show cannot provide: an orphaned clause
    /// (referenced by no claim) is findable here by its own words.
    Search {
        /// The query (FTS: stemmed, case-insensitive; punctuation is stripped)
        query: String,
        /// Restrict to one kind: clauses|claims (default: both)
        #[arg(long)]
        kind: Option<String>,
        /// Maximum hits per kind
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Reverse lookup: which index clauses anchor to a given doc chunk. Bridges
    /// `docs search` / `verify-quote` hits (which return chunk ids) back to the
    /// index's verbatim evidence layer.
    ClausesForChunk {
        /// The chunk id (as reported by docs search / verify-quote fragments)
        chunk_id: String,
    },
    /// Dump the block layer of one document as JSONL: every `doc_chunk_blocks` row joined
    /// with its chunk, the byte slice the row's span selects and that slice's sha256, the
    /// chunk's page-break rows, and the sentence rows. This is the read surface the
    /// paragraph layer and its audits are built on; nothing here writes.
    DumpBlocks {
        /// The document id (as reported by docs list)
        #[arg(long)]
        doc: String,
    },
    /// Build (or rebuild) the paragraph layer `doc_paragraphs` — one content-addressed row
    /// per body/list/caption block — for one document or every Ingested document.
    /// Idempotent: a rebuild reports whether the id set changed.
    BuildParagraphs {
        /// One document id
        #[arg(long, conflicts_with = "all")]
        doc: Option<String>,
        /// Every Ingested document
        #[arg(long)]
        all: bool,
    },
    /// Dump one document's paragraph rows as JSONL, each with the slice sha256 recomputed
    /// from the chunk content so an audit can compare it with the stored text_sha256.
    DumpParagraphs {
        /// The document id
        #[arg(long)]
        doc: String,
    },
    /// Build (or rebuild) the element layer `doc_elements` — tables from Table blocks,
    /// figures from the placements the ingest stored (`--figures` for a document without
    /// them), each paired with its nearest caption paragraph — for one document or every
    /// Ingested document.
    BuildElements {
        /// One document id
        #[arg(long, conflicts_with = "all")]
        doc: Option<String>,
        /// Every Ingested document
        #[arg(long)]
        all: bool,
        /// Directory of <document_id>.jsonl placement files made earlier, read only for a
        /// document whose ingest stored no placements
        #[arg(long, default_value = ".archon/figures")]
        figures: String,
    },
    /// Dump one document's element rows as JSONL.
    DumpElements {
        /// The document id
        #[arg(long)]
        doc: String,
    },
    /// Import accepted annotation records (an annotation export: one JSON file per
    /// document with {document_id, model, prompt_sha256, vocab_sha256, vocab_status, records})
    /// into para_annotations / para_concept. Records whose para_id is not a body paragraph or
    /// whose text hash disagrees with the store are refused and listed. A record that
    /// carries its own `provenance` (from a later pass that added or retagged records) is
    /// stored with that provenance instead of the file's top level.
    ImportAnnotations {
        /// A document JSON file, or a directory of them
        path: std::path::PathBuf,
        /// Run id recorded on every row (default: the file's prompt sha prefix + model); a record
        /// with its own provenance gets `<run id>:<pass>` (default run id: its own sha prefix + model)
        #[arg(long)]
        run_id: Option<String>,
    },
    /// Body paragraphs vs annotation rows, corpus-wide or for one document; prints
    /// "missing N", the number of body paragraphs without an annotation.
    AnnotationCoverage {
        /// Restrict to one document id
        #[arg(long)]
        doc: Option<String>,
    },
    /// Dump one document's annotation rows as JSONL.
    DumpAnnotations {
        /// The document id
        #[arg(long)]
        doc: String,
    },
    /// Remove one document's annotation rows and concept edges (a retracted or test run).
    /// Prints how many rows went; refuses when the document had none.
    ClearAnnotations {
        /// The document id
        #[arg(long)]
        doc: String,
    },
    /// Import study-card bundles (a study-card bundle export, format
    /// studycard-import-v1) into study_cards / card_results / card_anchors, and statistic rows of
    /// doc_elements for numeric anchors with a word-tight box. Every anchor is checked
    /// again against the store's bytes first; one failing anchor refuses the whole card. A card whose
    /// card_json differs from the stored one drops the document's card_relevance row.
    ImportCards {
        /// A *.bundle.json file, or a directory of them
        path: std::path::PathBuf,
    },
    /// Import relevance blocks (a relevance-block export, format
    /// card-relevance-v1: one `doc-*.json` per card) into card_relevance. A block is
    /// refused, with its reasons, when its row's keys are not exactly the columns, it has no
    /// card_sha256 or its card_sha256 is not sha256(study_cards.card_json) of the store's card, its
    /// app context is not the required one, or the document has no study card. The row is stored with
    /// the block's card_sha256 (a card_relevance made before it had that column is upgraded on
    /// the first write, its rows kept with card_sha256 ""). A re-import replaces the document's row.
    ImportRelevance {
        /// A directory of doc-*.json block files, or one block file
        path: std::path::PathBuf,
        /// The sha256 of the approved app context (the approved app-context file's sha256); a block
        /// written on another app context is refused
        #[arg(long = "app-context-sha256")]
        app_context_sha256: String,
    },
    /// Ingested documents vs study cards (complete, incomplete, missing), and the relevance rows:
    /// current (written on the card), stale (written on another card or not recorded), orphan (no
    /// card) and missing, corpus-wide or for one document.
    CardCoverage {
        /// Restrict to one document id
        #[arg(long)]
        doc: Option<String>,
    },
    /// Dump one document's study card, its relevance row (`{"card_relevance": row|null}`) and its
    /// verified anchors as JSONL.
    DumpCards {
        /// The document id
        #[arg(long)]
        doc: String,
    },
    /// Remove one document's study card, results, anchors, statistic elements and card_relevance
    /// row; refuses when the document had neither a card nor a relevance row.
    ClearCards {
        /// The document id
        #[arg(long)]
        doc: String,
    },
    /// Remove one document's paragraph, element, element-part and block-size rows. To retire an ingested
    /// document, run clear-cards, clear-annotations, this, then `docs delete`, which does not reach these
    /// relations. Prints the rows removed per relation; refuses when the document had none.
    ClearLayers {
        /// The document id
        #[arg(long)]
        doc: String,
    },
    /// Export the document layers and the index as sorted JSONL files that other tools read instead
    /// of the locked store: doc_sources, doc_paragraphs, doc_elements, para_annotations,
    /// para_concept, corpus_claims, corpus_clauses, corpus_edges, corpus_tensions, plus
    /// counts.json. Deterministic bytes; a relation with 0 rows still gets a file.
    ExportSnapshot {
        /// Output directory; by default `reports/snapshot` under the current directory
        #[arg(long, default_value = "reports/snapshot")]
        out: String,
    },
    /// Load per-block font sizes (a block-size export: doc-*.jsonl rows with
    /// chunk_id, block_idx, font_size, lines, source) into doc_chunk_block_sizes.
    ImportBlockSizes {
        /// A doc-*.jsonl file, or a directory of them
        path: std::path::PathBuf,
    },
    /// Traversal: one claim with its full evidence — the referenced clauses' quotes,
    /// pages, and sources (what backs claim X).
    Evidence {
        /// The claim id
        claim_id: String,
    },
    /// Traversal: every edge touching an id (as subject or object), with relation
    /// and the other endpoint; claim endpoints are resolved to their text.
    EdgesFor {
        /// Any typed id (claim-/cl-/ten-/grp-/term-)
        id: String,
        /// Maximum edges to print
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::CorpusIndexAction;

    #[derive(Parser)]
    struct Wrap {
        #[command(subcommand)]
        action: CorpusIndexAction,
    }

    /// clap resolves `export-snapshot` with no `--out` to `reports/snapshot`.
    #[test]
    fn snapshot_default_export_snapshot_out_is_reports_snapshot() {
        let parsed = Wrap::try_parse_from(["corpus-index", "export-snapshot"]).expect("parses");
        assert_eq!(
            parsed.action,
            CorpusIndexAction::ExportSnapshot {
                out: "reports/snapshot".to_string()
            }
        );
    }
}
