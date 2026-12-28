use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use cozo::DbInstance;

use archon_docs::answer;
use archon_docs::inspect;
use archon_docs::quote_verify::{self, MatchKind, QuoteLocation, Verdict, steps_named};
use archon_docs::retrieval;
use archon_docs::retrieval_image;
use archon_docs::store;
use archon_docs::vlm::factory::{self as vlm_factory, VlmProviderInitStatus};

mod dispatch;
mod doctor;
mod ingest_output;
pub(crate) mod kb_ingest;
pub(crate) mod pipeline_output;
pub use dispatch::handle_docs_command;

fn docs_db_path() -> PathBuf {
    crate::command::store_paths::evidence_db_path(&["ARCHON_DOCS_DB_PATH"])
}

pub(crate) fn open_db() -> Result<Arc<DbInstance>> {
    archon_docs::acquire_docs_db(docs_db_path())
}

/// V-4: locate a quote in the corpus and report its source document, page(s), and bbox(es) so the
/// citation can be verified against the source (and a PDF highlight drawn).
async fn handle_verify_quote(
    quote: &str,
    doc: Option<&str>,
    limit: usize,
    json: bool,
) -> Result<()> {
    let db = open_db()?;
    // Without this, a mistyped id reads as "the quote is not in that document".
    if let Some(d) = doc
        && store::get_doc_source(&db, d)?.is_none()
    {
        anyhow::bail!("no document `{d}` in the store; `archon docs list` prints the ids");
    }
    let locations = match doc {
        Some(d) => quote_verify::find_fragment_bboxes(&db, d, quote)?
            .into_iter()
            .collect::<Vec<_>>(),
        None => quote_verify::locate_quote(&db, quote, limit.max(1))?,
    };

    if json {
        let out = serde_json::json!({
            "quote": quote,
            "found": !locations.is_empty(),
            "locations": locations.iter().map(location_json).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    let shown: String = quote.chars().take(70).collect();
    println!(
        "\nQUOTE VERIFICATION — \"{}{}\"",
        shown,
        if quote.chars().count() > 70 {
            "…"
        } else {
            ""
        }
    );
    if locations.is_empty() {
        println!("  ✗ NOT FOUND — no corpus document contains this quote (above the match floor).");
        println!(
            "    (A real quote not found here may be from a source not in the corpus, or misquoted.)"
        );
        return Ok(());
    }
    for (i, l) in locations.iter().enumerate() {
        let (mark, label) = verdict_heading(l);
        let name = std::path::Path::new(&l.source_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| l.document_id.clone());
        println!("\n  [{}] {mark} {label}", i + 1);
        println!("      source: {name}");
        let pages = if l.page_start == l.page_end {
            format!("p.{}", l.page_start)
        } else {
            format!("pp.{}–{}", l.page_start, l.page_end)
        };
        let boxes: Vec<String> = l
            .fragments
            .iter()
            .map(|f| {
                let chunk_box = match f.bbox {
                    Some(b) => format!("[{:.0},{:.0},{:.0},{:.0}]", b[0], b[1], b[2], b[3]),
                    None => "(no bbox)".to_string(),
                };
                let tight = match f.tight_bbox {
                    Some(b) => format!(" tight [{:.0},{:.0},{:.0},{:.0}]", b[0], b[1], b[2], b[3]),
                    None => String::new(),
                };
                let span = match (f.byte_start, f.byte_end) {
                    (Some(s), Some(e)) => format!(" bytes {s}..{e}"),
                    _ => " (no offsets: fuzzy)".to_string(),
                };
                format!("p{} {chunk_box}{tight}{span}", f.page)
            })
            .collect();
        println!("      {pages}   bbox: {}", boxes.join(" · "));
        // Exact spans are short; a fuzzy span is the whole matched chunk — truncate for display.
        let span = l.source_span.trim();
        let shown_span: String = if span.chars().count() > 320 {
            format!("{}…", span.chars().take(320).collect::<String>())
        } else {
            span.to_string()
        };
        println!("      source text: \"{shown_span}\"");
    }
    Ok(())
}

/// The text output's heading of one location: its mark and its verdict. A match that stepped over
/// display-equation rows is verified, but it is never called a plain exact match: its heading is
/// its own kind and names the rows.
fn verdict_heading(l: &QuoteLocation) -> (&'static str, String) {
    match (l.verdict(), steps_named(&l.steps_over)) {
        (Verdict::Stepped, Some(rows)) => ("✓", format!("EXACT, STEPPING OVER {rows}")),
        (Verdict::Fuzzy, _) => (
            "~",
            format!(
                "FUZZY {:.0}% — {}",
                l.similarity * 100.0,
                if l.similarity >= 0.90 {
                    "near-verbatim; minor differences"
                } else {
                    "REVIEW: source differs from the quote"
                }
            ),
        ),
        _ => ("✓", "EXACT MATCH".to_string()),
    }
}

/// One location of `docs verify-quote --json`: the report contract a downstream reader parses.
fn location_json(l: &QuoteLocation) -> serde_json::Value {
    serde_json::json!({
        "document_id": l.document_id,
        "source_path": l.source_path,
        "page_start": l.page_start,
        "page_end": l.page_end,
        "match_kind": if l.match_kind == MatchKind::Exact { "exact" } else { "fuzzy" },
        // The kind a report prints and totals: "exact", "fuzzy", or "stepped" for an exact
        // match that stepped over display-equation rows (`steps_over` not empty), which is
        // verified but never counted as plain exact.
        "verdict": l.verdict().as_str(),
        "similarity": l.similarity,
        "source_span": l.source_span,
        // sha256 of the verbatim source span (UTF-8 bytes) — the clause row's quote_sha256.
        "source_span_sha256": archon_docs::hash::sha256_str(&l.source_span),
        "fragments": l.fragments.iter().map(|f| serde_json::json!({
            "chunk_id": f.chunk_id,
            "page": f.page,
            // "offsets" | "alignment" (fuzzy) | "chunk" (no page-break map)
            "page_basis": f.page_basis,
            "page_printed": f.page_printed,
            "bbox": f.bbox,
            "coord_space": f.coord_space,
            // Chunk-local UTF-8 byte span into doc_chunks.content; absent (null) for a
            // fuzzy match — an approximate alignment has no exact span.
            "byte_start": f.byte_start,
            "byte_end": f.byte_end,
            "offset_semantics": if f.byte_start.is_some() { "utf8-byte" } else { "absent" },
            "offset_scope": "chunk",
            "tight_bbox": f.tight_bbox,
        })).collect::<Vec<_>>(),
        // The display-equation rows an exact match stepped over, in reading order;
        // always present, `[]` when the quote was found as the text reads.
        "steps_over": l.steps_over.iter().map(|e| serde_json::json!({
            "chunk_id": e.chunk_id,
            "block_idx": e.block_idx,
            // Chunk-local UTF-8 byte span of the row in doc_chunks.content.
            "byte_start": e.byte_start,
            "byte_end": e.byte_end,
            "page": e.page,
            "bbox": e.bbox,
            "latex": e.latex,
            // The `\tag{…}` numbers of the LaTeX; `[]` for an unnumbered equation.
            "tags": e.tags,
        })).collect::<Vec<_>>(),
    })
}

/// Verify chunk-integrity (`chunks_root`) for one or all documents. Recomputes the Merkle-style
/// root over the document's per-chunk commit hashes and compares it to the sealed
/// `extract_text_spatial` provenance record — any drift (a chunk added, removed, or edited after
/// ingestion) flips the root and fails the check. A document with no sealed record (ingested before
/// integrity sealing existed) is reported separately, not as a failure.
async fn handle_verify_integrity(doc: Option<&str>, json: bool) -> Result<()> {
    use archon_docs::{provenance_chunks, store};

    let db = open_db()?;
    let sources = store::list_doc_sources(&db)?;
    let targets: Vec<_> = match doc {
        Some(d) => sources.into_iter().filter(|s| s.document_id == d).collect(),
        None => sources,
    };
    if targets.is_empty() {
        match doc {
            Some(d) => println!("No such document: {d}"),
            None => println!("No documents ingested."),
        }
        return Ok(());
    }

    struct Report {
        document_id: String,
        source: String,
        status: &'static str, // "pass" | "fail" | "no-record"
        chunks: usize,
        record_id: Option<String>,
    }

    let mut reports = Vec::new();
    for s in &targets {
        // The chunks_root record hangs off the ocr_text artifact (see persist_chunk_integrity):
        // record_id = prov-extract-<ocr_artifact_id>. A doc may have more than one ocr_text
        // artifact (text + image union under C3); the authoritative root is the one sealed over
        // the current full chunk set, so PASS if ANY sealed record verifies.
        let sealed: Vec<_> = store::list_artifacts_for_doc(&db, &s.document_id)?
            .into_iter()
            .filter(|a| a.artifact_type == "ocr_text" && !a.provenance_record_id.is_empty())
            .collect();
        let n_chunks = store::get_doc_commit_hashes(&db, &s.document_id)?.len();
        let name = std::path::Path::new(&s.source_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| s.document_id.clone());

        if sealed.is_empty() {
            reports.push(Report {
                document_id: s.document_id.clone(),
                source: name,
                status: "no-record",
                chunks: n_chunks,
                record_id: None,
            });
            continue;
        }
        let mut matched: Option<String> = None;
        for a in &sealed {
            if provenance_chunks::verify_chunks_root(&db, &s.document_id, &a.provenance_record_id)?
            {
                matched = Some(a.provenance_record_id.clone());
                break;
            }
        }
        let status = if matched.is_some() { "pass" } else { "fail" };
        let record_id = matched.or_else(|| sealed.first().map(|a| a.provenance_record_id.clone()));
        reports.push(Report {
            document_id: s.document_id.clone(),
            source: name,
            status,
            chunks: n_chunks,
            record_id,
        });
    }

    if json {
        let out = serde_json::json!({
            "all_pass": reports.iter().all(|r| r.status == "pass"),
            "documents": reports.iter().map(|r| serde_json::json!({
                "document_id": r.document_id,
                "source": r.source,
                "status": r.status,
                "chunks": r.chunks,
                "record_id": r.record_id,
            })).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    println!("\nCHUNK-INTEGRITY VERIFICATION (chunks_root)");
    let (mut pass, mut fail, mut none) = (0usize, 0usize, 0usize);
    for r in &reports {
        let (mark, label) = match r.status {
            "pass" => {
                pass += 1;
                (
                    "✓",
                    "INTACT — recomputed root matches the sealed record".to_string(),
                )
            }
            "fail" => {
                fail += 1;
                (
                    "✗",
                    "MISMATCH — chunks changed since sealing (integrity violation)".to_string(),
                )
            }
            _ => {
                none += 1;
                (
                    "!",
                    "NO INTEGRITY RECORD — ingested before chunks_root sealing".to_string(),
                )
            }
        };
        println!("\n  {mark} {label}");
        println!("      source: {}", r.source);
        println!("      doc:    {}", r.document_id);
        println!("      chunks: {}", r.chunks);
        if let Some(rec) = &r.record_id {
            println!("      record: {rec}");
        }
    }
    println!(
        "\n  Summary: {pass} intact · {fail} mismatch · {none} no-record  ({} document(s))",
        reports.len()
    );
    Ok(())
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .map(|e| e.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
}

/// LOUD pre-ingest report of how the image-enrichment classifier will treat this PDF, so a
/// misclassification is visible (and abortable) before any OCR/VLM runs.
fn print_enrichment_plan(
    path: &Path,
    plan: &archon_docs::pdf::EnrichmentClassification,
    policy: &archon_policy::EffectivePolicy,
) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let vlm_on = policy.docs.vlm.enabled && policy.docs.vlm.provider != "disabled";
    println!("\n========================================================================");
    println!("  ENRICHMENT PLAN — {name}");
    println!("========================================================================");
    println!(
        "  Pages: {}   Embedded images: {}   Page-scans detected: {} (active detector: {})",
        plan.page_count, plan.embedded_images, plan.page_scans, plan.detector
    );
    // A/B: show both detector verdicts so a divergence is visible before committing.
    let verdict = |scanned: bool| if scanned { "SCANNED" } else { "born-digital" };
    let coverage_line = match (plan.coverage_scanned, plan.coverage_max) {
        (Some(scanned), Some(max)) => {
            format!(
                "{} ({} page-scan(s), peak coverage {:.0}%){}",
                verdict(scanned),
                plan.coverage_page_scans.unwrap_or(0),
                max * 100.0,
                if plan.coverage_low_confidence {
                    " — LOW CONFIDENCE (some images deferred to aspect; review)"
                } else {
                    ""
                }
            )
        }
        _ => "unavailable (no page dimensions readable)".to_string(),
    };
    println!(
        "  Detectors:  aspect = {} ({} page-scan(s))    coverage = {}",
        verdict(plan.aspect_scanned),
        plan.aspect_page_scans,
        coverage_line
    );
    if plan.divergent {
        println!(
            "  !! DETECTORS DISAGREE — aspect says {}, coverage says {}. Review before trusting the",
            verdict(plan.aspect_scanned),
            plan.coverage_scanned.map(verdict).unwrap_or("?")
        );
        println!(
            "     active verdict; the '{}' detector is currently in force.",
            plan.detector
        );
    }
    if plan.is_scanned_book && plan.has_text_layer {
        println!("  Classification: SCANNED BOOK (text layer present)");
        println!(
            "    -> image enrichment SKIPPED: {} full-page scan(s) will NOT be OCR'd/VLM'd",
            plan.embedded_images
        );
        println!("       (Marker / the text layer already owns the pages).");
        println!("  !! If this is actually a born-digital doc with REAL figures, abort and review");
        println!("     -- the scan detector may have misfired.");
    } else if plan.is_scanned_book {
        // Scanned but NO text layer → the page scans are the ONLY content, so they get OCR'd.
        println!("  Classification: IMAGE-ONLY SCAN (no text layer)");
        println!(
            "    -> {} full-page scan(s) WILL be OCR'd for content (Marker if configured, else",
            plan.embedded_images
        );
        println!("       image OCR); VLM skipped -- these are page reproductions, not figures.");
    } else if plan.embedded_images == 0 {
        println!("  Classification: no embedded images -- nothing to enrich.");
    } else {
        println!("  Classification: BORN-DIGITAL");
        println!(
            "    -> {} figure(s) WILL be ENRICHED: image OCR{}",
            plan.will_enrich,
            if vlm_on {
                " + VLM description"
            } else {
                " (VLM off)"
            }
        );
        println!(
            "  !! If this is actually a SCANNED book, abort -- enriching page-scans wastes the"
        );
        println!("     VLM and duplicates the page text.");
    }
    println!("========================================================================");
}

fn confirm_proceed() -> Result<bool> {
    use std::io::Write;
    eprint!("Proceed with this enrichment plan? [y/N] ");
    std::io::stderr().flush().ok();
    let mut input = String::new();
    std::io::stdin().read_line(&mut input)?;
    Ok(matches!(input.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Resolve `--jobs` to a concrete image-enrichment worker count.
///
/// - An explicit integer wins outright (clamped to the enrichment engine's 1..=16), no prompt.
/// - `auto` probes the accelerators and derives a recommendation from FREE VRAM (free, not
///   card size — co-tenancy can starve a big card). Interactive sessions get to confirm or
///   override the recommendation; `--yes` (or a non-tty stdin) takes it unattended.
fn resolve_jobs(jobs: &str, yes: bool) -> Result<u32> {
    if !jobs.eq_ignore_ascii_case("auto") {
        // Explicit numeric value: reject out-of-range rather than silently coercing, so `--jobs 0`
        // or `--jobs 99` surfaces the user's mistake instead of quietly becoming 1 or 16. (The
        // 1..=16 clamp is kept only for the auto-derived value, which is machine-generated.)
        let n: u32 = jobs.parse().map_err(|_| {
            anyhow::anyhow!("--jobs must be \"auto\" or an integer 1..=16 (got: {jobs})")
        })?;
        if !(1..=16).contains(&n) {
            anyhow::bail!("--jobs must be \"auto\" or an integer 1..=16 (got: {n})");
        }
        return Ok(n);
    }
    let report = archon_accel::detect();
    let recommended = archon_docs::auto_image_workers(&report);
    match report.best_gpu() {
        Some(gpu) => println!(
            "GPU: {} — {} MB free → recommended {} parallel VLM workers (1 = serial).{}",
            gpu.name,
            gpu.free_mb,
            recommended,
            if report.unified_memory {
                " [unified memory: capped at 2]"
            } else {
                ""
            }
        ),
        None => println!("No GPU detected → recommended 1 VLM worker (serial)."),
    }
    if yes || !std::io::stdin().is_terminal() {
        // Unattended (--yes or piped stdin): take the probe's answer, but say so — the run
        // log should show why N workers were chosen.
        println!("Using {recommended} image-enrichment worker(s) (--jobs auto).");
        return Ok(recommended);
    }
    use std::io::Write;
    eprint!("Image-enrichment workers? [{recommended}]: ");
    std::io::stderr().flush().ok();
    let mut input = String::new();
    std::io::stdin().read_line(&mut input)?;
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(recommended);
    }
    let n: u32 = trimmed.parse().map_err(|_| {
        anyhow::anyhow!(
            "expected an empty line (accept {recommended}) or a number 1..=16 (got: {trimmed})"
        )
    })?;
    Ok(n.clamp(1, 16))
}

async fn handle_ingest(
    path_str: &str,
    yes: bool,
    jobs: Option<&str>,
    options: archon_knowledge::pipeline::PipelineOptions,
) -> Result<()> {
    let result = handle_ingest_inner(path_str, yes, jobs, options).await;
    archon_docs::vlm::clear_provider_blocking_safe().await;
    result
}

async fn handle_ingest_inner(
    path_str: &str,
    yes: bool,
    jobs: Option<&str>,
    options: archon_knowledge::pipeline::PipelineOptions,
) -> Result<()> {
    // Validate the path FIRST — before the (possibly interactive) `--jobs auto` probe/prompt —
    // so a typo'd path errors immediately instead of after the user answers a worker-count prompt.
    let path = PathBuf::from(path_str);
    if !path.exists() {
        anyhow::bail!("Path does not exist: {}", path_str);
    }

    // Before the store is opened: a policy that does not load may name another PDF engine than the
    // default one, so the run stops here instead of storing the default engine's text.
    let mut policy = crate::command::docs_reprocess::load_policy()?;
    let db = open_db()?;
    pipeline_output::prepare_index(&db, options);
    // `--jobs` overrides the policy's image-enrichment worker count at runtime, resolved
    // BEFORE any ingest work so the probe/prompt happens once up front. When the flag is
    // absent the policy value stands untouched — the zero-regression default (a policy.toml
    // that sets its own worker count keeps working exactly as before this flag existed).
    if let Some(jobs) = jobs {
        let workers = resolve_jobs(jobs, yes)?;
        policy.docs.pdf.image_enrichment_workers = workers;
        if workers > 1 {
            // The workers fan out over one ollama server; unless it accepts parallel
            // requests they just queue there and the run is serial anyway.
            println!(
                "Note: {workers} parallel VLM workers need the ollama server to accept \
                 parallel requests (OLLAMA_NUM_PARALLEL >= {workers}); otherwise they queue serially."
            );
        }
    }
    // Preflight the persistent Marker server BEFORE any ingest work: a set `marker_url` means the
    // run expects real bboxes, so a wrong/forgotten URL or a still-loading/dead server must hard-
    // stop here rather than silently degrade the whole corpus to bbox-less text. Tolerates a just-
    // started server by polling /health (it doesn't bind its port until models finish loading).
    if let Some(marker_url) = policy.docs.pdf.marker_url.clone() {
        println!("Marker server: preflighting {marker_url}/health (waiting for warm models)…");
        archon_docs::marker_source::preflight_health(
            &marker_url,
            std::time::Duration::from_secs(archon_docs::marker_source::HEALTH_MAX_WAIT_SECS),
            std::time::Duration::from_secs(archon_docs::marker_source::HEALTH_POLL_INTERVAL_SECS),
        )
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        println!("Marker server: ready (models resident).");
    }

    let vlm_report = vlm_factory::configure_registered_provider_blocking_safe(&policy).await;

    if !path.is_dir() {
        if archon_docs::ingest::is_video_path(&path) {
            let result = archon_video::ingest::ingest_video(
                archon_video::ingest::IngestOpts {
                    project_root: std::env::current_dir()?,
                    source: path.display().to_string(),
                    transcript_path: None,
                    metadata_only: false,
                    frames_mode: None,
                    asr_provider: None,
                    vlm: false,
                    yes: false,
                },
                &policy,
                &db,
            )
            .await?;
            println!(
                "Ingested video: {} ({} chunk(s))",
                result.video_id, result.chunk_count
            );
            crate::command::evidence_index::index_pending_evidence(&db, "video evidence");
            return Ok(());
        }
        // Pre-ingest enrichment classification: LOUD report + confirm, so a mis-detected doc (a
        // born-digital paper wrongly flagged as scanned, or a scanned book wrongly enriched) is
        // caught BEFORE any OCR/VLM. Skipped for non-PDFs, with --yes, or when non-interactive.
        if is_pdf_path(&path) {
            let plan = archon_docs::pdf::classify_pdf_enrichment(&path, &policy.docs.pdf);
            print_enrichment_plan(&path, &plan, &policy);
            if !yes && std::io::stdin().is_terminal() && !confirm_proceed()? {
                println!("Aborted — no changes made.");
                return Ok(());
            }
        }
    }

    // The default pipeline: ingest, index with the completion audit, vector-compact, paragraphs,
    // block sizes, paragraphs under the heading rule, elements (`--defer-index`/`--defer-layers`).
    let db_path = docs_db_path();
    let mut on_event = |event: archon_knowledge::pipeline::PipelineEvent<'_>| {
        use archon_knowledge::pipeline::{IngestOutcome, PipelineEvent};
        match &event {
            PipelineEvent::Ingested(IngestOutcome::Directory(result)) => {
                ingest_output::print_directory(result, &vlm_report)
            }
            PipelineEvent::Ingested(IngestOutcome::File(r)) => {
                ingest_output::print_file(r, &vlm_report)
            }
            _ => pipeline_output::print_stage(&event),
        }
    };
    let report = archon_knowledge::pipeline::ingest_path(
        &db,
        Some(&db_path),
        archon_knowledge::pipeline::IngestSource::Path(&path),
        &policy,
        options,
        &mut on_event,
    )
    .await
    .map_err(|e| anyhow::anyhow!("Ingest failed: {e}"))?;
    pipeline_output::finish(&report)
}

fn print_vlm_init_warning_if_needed(report: &vlm_factory::VlmProviderInitReport) {
    if matches!(report.status, VlmProviderInitStatus::Skipped) {
        println!("Warning: {}", report.message);
    }
}

async fn handle_list() -> Result<()> {
    let db = open_db()?;
    let sources = archon_docs::store::list_doc_sources(&db)?;
    println!("{}", inspect::format_list_output(&sources));
    Ok(())
}

async fn handle_show(document_id: &str) -> Result<()> {
    let db = open_db()?;
    let output = inspect::inspect_document(&db, document_id)?;
    println!("{}", inspect::format_inspect_output(&output));
    Ok(())
}

async fn handle_chunks(document_id: &str) -> Result<()> {
    let db = open_db()?;
    let chunks = archon_docs::store::list_chunks_for_doc(&db, document_id)?;
    if chunks.is_empty() {
        println!("No chunks for document {document_id}");
        return Ok(());
    }
    println!("{} chunk(s) for document {document_id}:", chunks.len());
    for chunk in &chunks {
        println!(
            "  {}  pages {}-{}  hash={}  embed={}",
            chunk.chunk_id,
            chunk.page_start,
            chunk.page_end,
            &chunk.content_hash[..16.min(chunk.content_hash.len())],
            chunk.embedding_status
        );
    }
    Ok(())
}

async fn handle_inspect(document_id: &str) -> Result<()> {
    let db = open_db()?;
    let output = inspect::inspect_document(&db, document_id)?;
    println!("{}", inspect::format_inspect_output(&output));
    Ok(())
}

// ── Phase 2: retrieval, answer, provenance ──────────────

async fn handle_search_images(query: &str, limit: usize) -> Result<()> {
    let db = open_db()?;
    match retrieval_image::search_images(&db, query, limit) {
        Ok(results) => {
            if results.is_empty() {
                println!(
                    "No image results. Ingest standalone images (.jpg/.png) first, and ensure a \
                     multimodal (CLIP) embedding provider is configured."
                );
                return Ok(());
            }
            println!(
                "Found {} image result(s) for \"{}\":\n",
                results.len(),
                query
            );
            for (i, r) in results.iter().enumerate() {
                println!("  {}. score={:.3}  {}", i + 1, r.score, r.source_path);
                println!(
                    "     page {} · doc {} · distance {:.4}",
                    r.page_number, r.document_id, r.distance
                );
            }
            Ok(())
        }
        Err(e) => Err(anyhow::anyhow!("{e}")),
    }
}

async fn handle_search(query: &str, mode: &str, doc: Option<&str>, debug: bool) -> Result<()> {
    // Before the store is opened: a policy that does not load may give other weights than the default.
    let cwd = std::env::current_dir()?;
    let policy =
        archon_policy::load_effective_policy(&cwd).map_err(|e| anyhow::anyhow!(e.refusal(&cwd)))?;
    let db = open_db()?;
    let mode = retrieval::SearchMode::parse(mode).map_err(|e| anyhow::anyhow!("{e}"))?;
    if mode != retrieval::SearchMode::Exact {
        crate::command::docs_vector::print_left_behind_vectors(&db);
        crate::command::docs_vector::print_missing_vectors(&db);
    }
    // --doc is a post-filter: retrieval ranks corpus-wide, then results outside the
    // pinned document are dropped (the retrieval-contamination rule once several
    // versions of one work coexist in the store).
    let over_fetch = if doc.is_some() { 50 } else { 10 };
    match retrieval::search_with_policy(&db, query, over_fetch, mode, &policy) {
        Ok(mut results) => {
            if let Some(d) = doc {
                results.results.retain(|r| r.document_id == d);
                results.results.truncate(10);
            }
            if results.results.is_empty() && results.total_chunks == 0 {
                println!("No documents indexed. Use 'archon docs ingest <path>' first.");
                return Ok(());
            }
            let print_warnings = || {
                for warning in &results.warnings {
                    println!("Warning: {warning}");
                }
            };
            if results.results.is_empty() {
                if let Some(d) = doc {
                    println!(
                        "No results within document {d} (corpus-wide hits may exist — rerun without --doc)."
                    );
                } else {
                    println!(
                        "No results found. {} chunks stored, {} chunks indexed, but none matched your query.",
                        results.total_chunks, results.total_indexed_chunks
                    );
                }
                print_warnings();
                return Ok(());
            }
            println!(
                "Found {} result(s) ({} chunks indexed, mode={}):\n",
                results.results.len(),
                results.total_indexed_chunks,
                results.mode.as_str()
            );
            if debug {
                match results.query_embedding_norm {
                    Some(norm) => println!("Query embedding norm: {:.6}", norm),
                    None => println!("Query embedding norm: n/a"),
                }
                println!("Top-k raw scores and citation chains:");
            }
            for (i, r) in results.results.iter().enumerate() {
                println!(
                    "  {}. {}  pages {}-{}  score={:.3}",
                    i + 1,
                    r.chunk_id,
                    r.page_start,
                    r.page_end,
                    r.score
                );
                if debug {
                    println!("     document: {}", r.document_id);
                    println!("     raw distance:        {:.4}", r.distance);
                    println!("     raw exact score:     {:.4}", r.exact_score);
                    println!("     raw semantic score:  {:.4}", r.semantic_score);
                    println!("     post-rerank score:   n/a");
                    println!("     final score:         {:.4}", r.score);
                    print_citation_chain(&db, &r.chunk_id)?;
                    println!("     content:  {}", debug_content(&r.content));
                }
            }
            print_warnings();
            if !debug {
                println!("\nUse --debug for full content and provenance details.");
            }
        }
        Err(archon_docs::errors::DocsError::Embedding { message }) => {
            println!("{message}");
        }
        Err(archon_docs::errors::DocsError::ModelNotConfigured { message }) => {
            let mut msg = format!("Error: {message}");
            if let Some(init_err) = archon_docs::embed::last_init_error() {
                msg.push_str(&format!(
                    "\nLast init failure: {init_err}\nRun 'archon docs model-status' for details."
                ));
            }
            println!("{msg}");
        }
        Err(e) => {
            anyhow::bail!("search failed: {e}");
        }
    }

    Ok(())
}

/// The extractive answer path (REQ-DOCS-013/014/015).
///
/// Kept as the fallback `docs_answer` uses when no LLM provider is configured:
/// cited evidence with no model is still a usable answer, and removing it would
/// have made the command fail outright on an unauthenticated machine.
pub(crate) async fn handle_answer(query: &str) -> Result<()> {
    let db = open_db()?;

    match answer::answer(&db, query, 5) {
        Ok(ans) => {
            let edge_count = answer::persist_answer_provenance(&db, &ans)?;
            println!("Answer ID: {}\n", ans.answer_id);
            println!("{}\n", ans.text);
            if !ans.citations.is_empty() {
                println!("Citations ({edge_count} provenance edge(s)):");
                for (i, c) in ans.citations.iter().enumerate() {
                    println!(
                        "  [{}] {}  pages {}-{}  doc={}",
                        i + 1,
                        c.chunk_id,
                        c.page_start,
                        c.page_end,
                        c.document_id
                    );
                }
            }
        }
        Err(archon_docs::errors::DocsError::Embedding { message }) => {
            println!("{message}");
        }
        Err(archon_docs::errors::DocsError::ModelNotConfigured { message }) => {
            let mut msg = format!("Error: {message}");
            if let Some(init_err) = archon_docs::embed::last_init_error() {
                msg.push_str(&format!(
                    "\nLast init failure: {init_err}\nRun 'archon docs model-status' for details."
                ));
            }
            println!("{msg}");
        }
        Err(e) => {
            anyhow::bail!("answer failed: {e}");
        }
    }

    Ok(())
}

async fn handle_provenance(chunk_or_answer_id: &str) -> Result<()> {
    let db = open_db()?;

    // Try to look up as chunk ID directly
    match archon_docs::store::get_chunk_by_id(&db, chunk_or_answer_id) {
        Ok(Some(chunk)) => {
            println!("Chunk: {}", chunk.chunk_id);
            println!("  Document:  {}", chunk.document_id);
            println!("  Pages:     {}-{}", chunk.page_start, chunk.page_end);
            println!(
                "  Content:   {}",
                &chunk.content[..chunk.content.len().min(200)]
            );
            println!("  Hash:      {}", chunk.content_hash);
            println!("  Embedding: {}", chunk.embedding_status);
        }
        Ok(None) => {} // Not a chunk ID; will still print provenance edges below
        Err(e) => {
            tracing::warn!(chunk_or_answer_id = %chunk_or_answer_id, error = %e, "chunk lookup failed");
        }
    }

    // Always try to trace provenance edges
    let edges =
        archon_docs::store::list_provenance_from(&db, chunk_or_answer_id).unwrap_or_default();
    if !edges.is_empty() {
        println!("\nProvenance edges (outgoing):");
        for e in &edges {
            println!(
                "  {}  {:?}  -> {}",
                e.edge_id, e.edge_type, e.to_artifact_id
            );
        }
    }

    let edges_to =
        archon_docs::store::list_provenance_to(&db, chunk_or_answer_id).unwrap_or_default();
    if !edges_to.is_empty() {
        println!("\nProvenance edges (incoming):");
        for e in &edges_to {
            println!(
                "  {}  {:?}  <- {}",
                e.edge_id, e.edge_type, e.from_artifact_id
            );
        }
    }

    if edges.is_empty() && edges_to.is_empty() {
        println!(
            "No results found for '{}'. Provide a chunk_id or artifact_id.",
            chunk_or_answer_id
        );
    }

    Ok(())
}

fn print_citation_chain(db: &DbInstance, chunk_id: &str) -> Result<()> {
    let outgoing = store::list_provenance_from(db, chunk_id)?;
    let incoming = store::list_provenance_to(db, chunk_id)?;
    if outgoing.is_empty() && incoming.is_empty() {
        println!("     citation chain: none recorded");
        return Ok(());
    }
    for edge in outgoing.iter().chain(incoming.iter()) {
        println!(
            "     citation chain: {} --{:?}--> {}",
            edge.from_artifact_id, edge.edge_type, edge.to_artifact_id
        );
    }
    Ok(())
}

/// The first 120 bytes of a result's text for `docs search --debug`, cut before a character that
/// stands across byte 120: a byte slice there would panic.
fn debug_content(content: &str) -> String {
    if content.len() <= 120 {
        return content.to_string();
    }
    let mut end = 120;
    while !content.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &content[..end])
}

#[cfg(test)]
mod tests {
    //! `docs verify-quote` names the equation rows a match steps over (`steps_over`); such a match
    //! is its own kind, `stepped`, in the JSON's `verdict` and in the text output's heading,
    //! never a plain exact match. The locations are built by hand with the rows, boxes and LaTeX
    //! of the crate's stepped-equation test
    //! (`crates/archon-docs/src/quote_verify_equations_tests.rs`), so no store is opened;
    //! The crate's stepped-equation tests prove `find_fragment_bboxes` fills them.

    use super::*;
    use archon_docs::quote_verify::{QuoteFragment, SteppedEquation};
    use serde_json::{Value, json};

    #[test]
    fn debug_content_cuts_before_a_character_that_stands_across_byte_120() {
        // 119 ASCII bytes, then "é" at bytes 119 and 120: byte 120 is inside it.
        let text = format!("{}é and more", "a".repeat(119));
        assert_eq!(debug_content(&text), format!("{}...", "a".repeat(119)));
        let short = "é".repeat(60);
        assert_eq!(debug_content(&short), short, "120 bytes are printed whole");
        let ascii = "b".repeat(130);
        assert_eq!(debug_content(&ascii), format!("{}...", "b".repeat(120)));
    }

    const EQ43: &str = r"\hat{\mathcal{K}}_{\mathrm{dec}}=\mathbf{W}_{t}^{\top}\left(\mathbf{W}_{c}\mathbf{W}_{c}^{\top}+\lambda\mathbf{I}\right)^{-1}\mathbf{W}_{t} \tag{43}";
    const EQ44: &str = r"=\mathbf{W}_{t}^{\top}\mathbf{W}_{t}-\mathbf{W}_{t}^{\top}\mathbf{W}_{c}\left(\lambda\mathbf{I}+\mathbf{W}_{c}^{\top}\mathbf{W}_{c}\right)^{-1}\mathbf{W}_{c}^{\top}\mathbf{W}_{t} \tag{44}";
    const EQ45: &str = r"=\mathcal{K}_{\mathrm{cal}}. \tag{45}";
    const THUS: &str = "Thus,";
    const AFTER: &str = "The equivalence between the first and second lines can be obtained by \
                         the Woodbury matrix identity.";
    const CHUNK: &str = "chunk-chen-0";
    const B_BEFORE: [f32; 4] = [47.88, 96.2, 300.0, 117.9];
    const B_EQ43: [f32; 4] = [62.14, 121.4, 300.0, 146.3];
    const B_EQ44: [f32; 4] = [72.91, 149.0, 300.0, 174.8];
    const B_EQ45: [f32; 4] = [72.91, 177.5, 300.0, 197.04];
    const B_AFTER: [f32; 4] = [47.88, 200.3, 300.0, 233.6];

    const LOCATION_KEYS: [&str; 11] = [
        "document_id",
        "fragments",
        "match_kind",
        "page_end",
        "page_start",
        "similarity",
        "source_path",
        "source_span",
        "source_span_sha256",
        "steps_over",
        "verdict",
    ];
    const STEP_KEYS: [&str; 8] = [
        "bbox",
        "block_idx",
        "byte_end",
        "byte_start",
        "chunk_id",
        "latex",
        "page",
        "tags",
    ];

    fn fragment(page: u32, span: Option<(usize, usize)>, tight: Option<[f32; 4]>) -> QuoteFragment {
        QuoteFragment {
            chunk_id: CHUNK.to_string(),
            page,
            page_basis: if span.is_some() {
                "offsets"
            } else {
                "alignment"
            },
            bbox: Some([47.88, 96.2, 300.0, 233.6]),
            coord_space: "pdf-native".to_string(),
            byte_start: span.map(|s| s.0),
            byte_end: span.map(|s| s.1),
            tight_bbox: tight,
            page_printed: None,
        }
    }

    fn equation(
        block_idx: u32,
        at: usize,
        latex: &str,
        page: u32,
        bbox: [f32; 4],
    ) -> SteppedEquation {
        let mut tags = Vec::new();
        let mut rest = latex;
        while let Some(i) = rest.find(r"\tag{") {
            let arg = &rest[i + 5..];
            let end = arg.find('}').unwrap();
            tags.push(arg[..end].to_string());
            rest = &arg[end..];
        }
        SteppedEquation {
            chunk_id: CHUNK.to_string(),
            block_idx,
            byte_start: at,
            byte_end: at + latex.len(),
            page,
            bbox,
            latex: latex.to_string(),
            tags,
        }
    }

    fn location(
        match_kind: MatchKind,
        source_span: &str,
        fragments: Vec<QuoteFragment>,
        steps_over: Vec<SteppedEquation>,
    ) -> QuoteLocation {
        let page_start = fragments.iter().map(|f| f.page).min().unwrap();
        let page_end = fragments.iter().map(|f| f.page).max().unwrap();
        QuoteLocation {
            document_id: "doc-chen".to_string(),
            source_path: "./papers/chen-2022.pdf".to_string(),
            page_start,
            page_end,
            similarity: if match_kind == MatchKind::Exact {
                1.0
            } else {
                0.952
            },
            match_kind,
            source_span: source_span.to_string(),
            fragments,
            steps_over,
        }
    }

    /// The stored chunk of the sample page: 'Thus,', (43)-(45) a row each, 'The equivalence …'.
    fn chen_p19() -> (String, QuoteLocation) {
        let content = format!("{THUS}\n{EQ43}\n{EQ44}\n{EQ45}\n{AFTER}");
        let at = |s: &str| content.find(s).unwrap();
        let after = at(AFTER);
        let loc = location(
            MatchKind::Exact,
            &format!("{THUS}\n{AFTER}"),
            vec![
                fragment(19, Some((0, THUS.len())), Some(B_BEFORE)),
                fragment(19, Some((after, after + AFTER.len())), Some(B_AFTER)),
            ],
            vec![
                equation(1, at(EQ43), EQ43, 19, B_EQ43),
                equation(2, at(EQ44), EQ44, 19, B_EQ44),
                equation(3, at(EQ45), EQ45, 19, B_EQ45),
            ],
        );
        (content, loc)
    }

    fn keys(v: &Value) -> Vec<&str> {
        let mut k: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        k.sort_unstable();
        k
    }

    #[test]
    fn verify_quote_json_lists_each_equation_row_a_match_steps_over() {
        let (content, loc) = chen_p19();
        let v = location_json(&loc);
        assert_eq!(keys(&v), LOCATION_KEYS);
        let steps = v["steps_over"].as_array().unwrap();
        assert_eq!(steps.len(), 3);
        for (s, (idx, latex, bbox, tag)) in steps.iter().zip([
            (1, EQ43, B_EQ43, "43"),
            (2, EQ44, B_EQ44, "44"),
            (3, EQ45, B_EQ45, "45"),
        ]) {
            assert_eq!(keys(s), STEP_KEYS);
            assert_eq!(s["chunk_id"], CHUNK);
            assert_eq!(s["block_idx"], idx);
            assert_eq!(s["page"], 19);
            assert_eq!(s["latex"], latex);
            assert_eq!(s["tags"], json!([tag]));
            let box_: [f32; 4] = serde_json::from_value(s["bbox"].clone()).unwrap();
            assert_eq!(box_, bbox);
            // the offsets slice the row's LaTeX out of the stored chunk
            let (a, b) = (
                s["byte_start"].as_u64().unwrap() as usize,
                s["byte_end"].as_u64().unwrap() as usize,
            );
            assert_eq!(&content[a..b], latex);
        }
        // one fragment per prose piece; their slices joined with '\n' are source_span
        let frags = v["fragments"].as_array().unwrap();
        let pieces: Vec<&str> = frags
            .iter()
            .map(|f| {
                let a = f["byte_start"].as_u64().unwrap() as usize;
                &content[a..f["byte_end"].as_u64().unwrap() as usize]
            })
            .collect();
        assert_eq!(pieces, [THUS, AFTER]);
        assert_eq!(v["source_span"], pieces.join("\n"));
        // The words are verbatim (match_kind), the verdict is a kind of its own
        assert_eq!(v["match_kind"], "exact");
        assert_eq!(v["verdict"], "stepped");
    }

    #[test]
    fn verify_quote_text_heads_a_stepped_match_with_its_own_kind_and_the_rows() {
        let (_, loc) = chen_p19();
        assert_eq!(
            verdict_heading(&loc),
            (
                "✓",
                "EXACT, STEPPING OVER (43), (44), (45) on p19".to_string()
            )
        );
        assert_eq!(
            steps_named(&loc.steps_over).as_deref(),
            Some("(43), (44), (45) on p19")
        );
    }

    #[test]
    fn verify_quote_json_has_an_empty_steps_over_when_nothing_was_stepped_over() {
        // exact as the text reads: one fragment, the key present and empty
        let exact = location(
            MatchKind::Exact,
            AFTER,
            vec![fragment(19, Some((10, 10 + AFTER.len())), Some(B_AFTER))],
            Vec::new(),
        );
        // fuzzy: no offsets, nothing stepped over (stepping happens only on an exact reading)
        let fuzzy = location(
            MatchKind::Fuzzy,
            "the whole best chunk",
            vec![fragment(19, None, None)],
            Vec::new(),
        );
        let headings = [
            ("✓", "EXACT MATCH".to_string()),
            (
                "~",
                "FUZZY 95% — near-verbatim; minor differences".to_string(),
            ),
        ];
        for ((loc, kind), heading) in [(exact, "exact"), (fuzzy, "fuzzy")]
            .into_iter()
            .zip(headings)
        {
            let v = location_json(&loc);
            assert_eq!(keys(&v), LOCATION_KEYS, "{kind}");
            assert_eq!(v["match_kind"], kind);
            assert_eq!(
                v["verdict"], kind,
                "{kind}: nothing stepped over, the kind is the match's"
            );
            assert_eq!(
                v["steps_over"],
                json!([]),
                "{kind}: the key is always there"
            );
            assert!(steps_named(&loc.steps_over).is_none(), "{kind}: no rows");
            assert_eq!(verdict_heading(&loc), heading, "{kind}");
        }
        let v = location_json(&location(
            MatchKind::Fuzzy,
            "x",
            vec![fragment(19, None, None)],
            Vec::new(),
        ));
        let f = &v["fragments"][0];
        assert_eq!(
            (&f["byte_start"], &f["byte_end"]),
            (&Value::Null, &Value::Null)
        );
        assert_eq!(f["offset_semantics"], "absent");
    }

    #[test]
    fn verify_quote_names_an_unnumbered_equation_by_its_page_and_box() {
        let latex = r"\mathcal{L}=\sum_{i}\ell_{i}";
        let e = equation(4, 120, latex, 7, [72.91, 177.62, 300.0, 197.04]);
        assert!(e.tags.is_empty());
        let loc = location(
            MatchKind::Exact,
            "a\nb",
            vec![
                fragment(7, Some((100, 101)), None),
                fragment(7, Some((150, 151)), None),
            ],
            vec![e],
        );
        let v = location_json(&loc);
        assert_eq!(v["steps_over"][0]["tags"], json!([]));
        assert_eq!(v["steps_over"][0]["latex"], latex);
        assert_eq!(v["verdict"], "stepped");
        assert_eq!(
            verdict_heading(&loc).1,
            "EXACT, STEPPING OVER unnumbered equation [73,178,300,197] on p7"
        );
    }

    #[test]
    fn verify_quote_names_stacked_equations_in_reading_order_page_by_page() {
        // two stacked rows on p5 between three prose pieces
        let two = [
            equation(
                1,
                30,
                r"\mathcal{L}_{g}=\frac{1}{N}\sum_{i} \tag{1}",
                5,
                B_EQ43,
            ),
            equation(
                3,
                120,
                r"\hat{\mathbf{g}}_{i}=f_{\theta}(\mathbf{I}_{i}) \tag{2}",
                5,
                B_EQ44,
            ),
        ];
        assert_eq!(steps_named(&two).as_deref(), Some("(1), (2) on p5"));
        // an aligned display numbering two rows, then a numbered and an unnumbered row on the
        // next page
        let pages = [
            equation(2, 40, r"a=b \tag{51} \\ c=d \tag{52}", 19, B_EQ43),
            equation(0, 0, r"e=f \tag{53}", 20, B_EQ44),
            equation(1, 20, "g=h", 20, [72.91, 177.62, 300.0, 197.04]),
        ];
        assert_eq!(
            steps_named(&pages).as_deref(),
            Some("(51), (52) on p19; (53), unnumbered equation [73,178,300,197] on p20")
        );
        let v = location_json(&location(
            MatchKind::Exact,
            "a\nb",
            vec![
                fragment(19, Some((0, 1)), None),
                fragment(20, Some((30, 31)), None),
            ],
            pages.to_vec(),
        ));
        let tags: Vec<&Value> = v["steps_over"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| &s["tags"])
            .collect();
        assert_eq!(tags, [&json!(["51", "52"]), &json!(["53"]), &json!([])]);
    }
}
