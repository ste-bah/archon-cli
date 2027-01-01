//! What `docs ingest` prints for its ingest stage: the directory tally or the
//! one file's result. The stage rows after it come from [`super::pipeline_output`].

use archon_docs::ingest::{IngestFileResult, IngestResult};
use archon_docs::vlm::factory::VlmProviderInitReport;

use super::print_vlm_init_warning_if_needed;
use crate::command::docs_reprocess::{CoordTally, coord_line};

pub(super) fn print_directory(result: &IngestResult, vlm_report: &VlmProviderInitReport) {
    println!("Ingested: {} sources", result.sources_registered);
    if result.sources_skipped_duplicate > 0 {
        println!("Skipped: {} duplicates", result.sources_skipped_duplicate);
    }
    if result.images_skipped > 0 {
        println!("Skipped OCR: {} image file(s)", result.images_skipped);
    }
    if result.image_ocr_completed > 0 {
        println!("Image OCR: {} image file(s)", result.image_ocr_completed);
    }
    if result.vlm_descriptions > 0 {
        println!(
            "VLM described: {} image file(s) via {}/{}",
            result.vlm_descriptions, vlm_report.provider, vlm_report.model
        );
    }
    if result.pdf_embedded_images_extracted > 0 || result.pdf_pages_rendered > 0 {
        println!(
            "PDF images: {} embedded extracted, {} skipped by filter, {} rendered page(s)",
            result.pdf_embedded_images_extracted,
            result.pdf_embedded_images_skipped_filter,
            result.pdf_pages_rendered
        );
        println!(
            "PDF image OCR: {} run(s), {} failure(s); VLM failures: {}",
            result.pdf_image_ocr_runs, result.pdf_image_ocr_failures, result.pdf_image_vlm_failures
        );
    }
    print_vlm_init_warning_if_needed(vlm_report);
    // COORD integrity summary: for the re-ingest we must see at a glance that no PDF silently
    // fell back to bbox-less text. Printed whenever any PDF carried a coordinate verdict.
    let coords = CoordTally {
        marker: result.pdf_coord_marker,
        native: result.pdf_coord_native,
        none: result.pdf_coord_none,
    };
    if let Some(line) = coords.summary() {
        println!("{line}");
        if result.pdf_coord_none > 0 {
            println!(
                "  WARNING: {} PDF(s) landed in COORD_NONE — those chunks carry NO bboxes.",
                result.pdf_coord_none
            );
        }
    }
    for warning in &result.warnings {
        println!("Warning: {warning}");
    }
    if result.sources_failed > 0 {
        println!("Failed: {} sources", result.sources_failed);
        for e in &result.errors {
            eprintln!("  Error: {e}");
        }
    }
}

pub(super) fn print_file(r: &IngestFileResult, vlm_report: &VlmProviderInitReport) {
    if r.pipeline_failed {
        println!(
            "Registered: {}  (processing failed; document status is Failed)",
            r.document_id
        );
        print_vlm_init_warning_if_needed(vlm_report);
        print_warnings(r);
    } else if r.was_new && r.ocr_skipped {
        println!("Ingested: {}  (OCR skipped)", r.document_id);
        print_vlm_init_warning_if_needed(vlm_report);
        print_warnings(r);
    } else if r.was_new {
        println!("Ingested: {}", r.document_id);
        if let Some(coord) = r.pdf_coord {
            println!("{}", coord_line(coord));
        }
        if r.vlm_descriptions > 0 {
            println!(
                "VLM descriptions: {} via {}/{}",
                r.vlm_descriptions, vlm_report.provider, vlm_report.model
            );
        }
        if r.image_embeddings_stored > 0 {
            println!("Image embeddings: {}", r.image_embeddings_stored);
        }
        if r.pdf_embedded_images_extracted > 0 || r.pdf_pages_rendered > 0 {
            println!(
                "PDF images: {} embedded extracted, {} skipped by filter, {} rendered page(s)",
                r.pdf_embedded_images_extracted,
                r.pdf_embedded_images_skipped_filter,
                r.pdf_pages_rendered
            );
            println!(
                "PDF image OCR: {} run(s), {} failure(s); VLM failures: {}",
                r.pdf_image_ocr_runs, r.pdf_image_ocr_failures, r.pdf_image_vlm_failures
            );
        }
        print_vlm_init_warning_if_needed(vlm_report);
        print_warnings(r);
    } else {
        println!("Skipped: duplicate (same content hash)");
    }
}

fn print_warnings(r: &IngestFileResult) {
    for warning in &r.warnings {
        println!("Warning: {warning}");
    }
}
