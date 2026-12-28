use std::path::{Path, PathBuf};

use anyhow::Result;
use cozo::DbInstance;

use crate::errors::DocsError;
use crate::ingest::{
    IngestFileResult, detect_media_type, ingest_file_with_policy, is_image_media_type,
    is_supported_media_type, is_video_path,
};
use crate::schema::ensure_doc_schema;

/// Result of a directory ingest operation.
#[derive(Clone, Debug, Default)]
pub struct IngestResult {
    pub sources_registered: usize,
    pub sources_skipped_duplicate: usize,
    pub sources_failed: usize,
    /// Files that were not read because archon does not know their type; hidden files and the
    /// files of hidden folders are not counted.
    pub files_passed_over: usize,
    /// Videos, which no run over a folder reads.
    pub videos_passed_over: usize,
    /// Links that lead out of the folder, to a folder or to nothing; `warnings` names each with the
    /// reason.
    pub links_not_followed: usize,
    pub images_skipped: usize,
    pub image_ocr_completed: usize,
    pub vlm_descriptions: usize,
    pub pdf_embedded_images_extracted: usize,
    pub pdf_embedded_images_skipped_filter: usize,
    pub pdf_image_ocr_runs: usize,
    pub pdf_image_vlm_failures: usize,
    pub pdf_image_ocr_failures: usize,
    pub pdf_pages_rendered: usize,
    /// Integrity tally across PDFs: how many landed in `COORD_MARKER` / `COORD_PDF_NATIVE`
    /// (real bboxes) vs `COORD_NONE` (bbox-less text fallback). For the corpus re-ingest,
    /// `pdf_coord_none == 0` is the at-a-glance proof that no document silently degraded.
    pub pdf_coord_marker: usize,
    pub pdf_coord_native: usize,
    pub pdf_coord_none: usize,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

/// Ingest a directory: walk all files, ingest supported types, skip duplicates.
pub async fn ingest_directory(db: &DbInstance, dir: &Path) -> Result<IngestResult> {
    ingest_directory_with_policy(db, dir, &archon_policy::EffectivePolicy::default()).await
}

/// Ingest a directory with an explicit policy for optional multimodal steps.
pub async fn ingest_directory_with_policy(
    db: &DbInstance,
    dir: &Path,
    policy: &archon_policy::EffectivePolicy,
) -> Result<IngestResult> {
    ingest_directory_telling(db, dir, policy, |_| {}).await
}

/// The files of `dir` that a run reads, in the order of the run (the read-ahead needs it); `result`
/// gets the count of the others.
///
/// A link to a file of the folder is read as the file is when the link is named by itself: under the
/// path and the type of the link. Such links come last, so a file that has a link beside it is
/// stored under its own path. A link to a folder is not followed: it can lead back into the folder
/// or out to any other. Nor is one to a file outside the folder: the folder may come from somebody
/// else, who does not choose which files of this user are stored.
fn files_to_read(dir: &Path, result: &mut IngestResult) -> Vec<PathBuf> {
    // The folder itself may be a link, or be named through one.
    let folder = std::fs::canonicalize(dir);
    let (mut files, mut links) = (Vec::new(), Vec::new());
    for entry in walkdir::WalkDir::new(dir).into_iter().filter_entry(|e| {
        // Never skip the root directory; skip hidden subdirectories.
        e.depth() == 0
            || !e
                .file_name()
                .to_str()
                .map(|s| s.starts_with('.'))
                .unwrap_or(false)
    }) {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                result.errors.push(e.to_string());
                continue;
            }
        };

        let path = entry.path();
        let list = if entry.depth() > 0 && entry.path_is_symlink() {
            let why = match std::fs::metadata(path) {
                Ok(target) if target.is_file() => match std::fs::canonicalize(path) {
                    Ok(file) if folder.as_ref().is_ok_and(|f| file.starts_with(f)) => None,
                    Ok(file) => Some(format!(
                        "it leads out of the folder, to {}; name the file by itself to read it",
                        file.display()
                    )),
                    Err(e) => Some(e.to_string()),
                },
                Ok(target) if target.is_dir() => Some(
                    "it leads to a folder, which is read when you name it by itself".to_string(),
                ),
                Ok(_) => Some("it leads to something that is not a file".to_string()),
                Err(e) => Some(e.to_string()),
            };
            if let Some(why) = why {
                result.links_not_followed += 1;
                let warning = format!("link not followed: {}: {why}", path.display());
                result.warnings.push(warning);
                continue;
            }
            &mut links
        } else if entry.file_type().is_file() {
            &mut files
        } else {
            continue;
        };

        if is_supported_media_type(detect_media_type(path)) {
            list.push(entry.into_path());
        } else if is_video_path(path) {
            result.videos_passed_over += 1;
        } else {
            result.files_passed_over += 1;
        }
    }
    files.append(&mut links);
    files
}

/// [`ingest_directory_with_policy`], which calls `before_pdfs` once before the first PDF is stored,
/// with the number of sidecars that run at once. A folder without a PDF gives no call.
pub async fn ingest_directory_telling(
    db: &DbInstance,
    dir: &Path,
    policy: &archon_policy::EffectivePolicy,
    before_pdfs: impl FnOnce(usize),
) -> Result<IngestResult> {
    ensure_doc_schema(db)?;

    let mut result = IngestResult::default();
    let files = files_to_read(dir, &mut result);

    // the next PDFs' sidecars run ahead, at most J at once; a file the run will skip as a
    // duplicate (met earlier in this folder, or its content registered by a document that is not
    // resumable) gets none. This is only a hint for the read-ahead: the duplicate decision itself
    // is the hash reservation in `ingest_file_with_policy`. A registration left in Discovered or
    // Ingesting is resumed there (`store::reserve_doc_source_by_hash`) and a Failed one processed
    // again in place, so each gets a read-ahead.
    let jobs = crate::pdf_native_source::read_ahead_jobs();
    let read_ahead = if jobs > 1 {
        let mut seen = std::collections::HashSet::new();
        let docs = files
            .iter()
            .map(|p| {
                let pdf = detect_media_type(p) == "application/pdf";
                let fresh = pdf
                    && std::fs::read(p).is_ok_and(|bytes| {
                        let hash = crate::hash::sha256_hex(&bytes);
                        seen.insert(hash.clone())
                            && crate::store::get_doc_by_hash(db, &hash).is_ok_and(|existing| {
                                existing.is_none_or(|d| {
                                    matches!(
                                        d.status,
                                        crate::models::DocumentStatus::Discovered
                                            | crate::models::DocumentStatus::Ingesting
                                            | crate::models::DocumentStatus::Failed
                                    )
                                })
                            })
                    });
                (p.clone(), fresh)
            })
            .collect();
        crate::pdf_native_source::ReadAhead::start(docs, &policy.docs.pdf, jobs)
    } else {
        None
    };

    let is_pdf = |path: &PathBuf| detect_media_type(path) == "application/pdf";
    if files.iter().any(is_pdf) {
        before_pdfs(read_ahead.as_ref().map_or(1, |r| r.jobs()));
    }

    for (position, path) in files.iter().enumerate() {
        if let Some(r) = &read_ahead {
            r.advance(position);
        }
        let path = path.as_path();
        let media_type = detect_media_type(path);

        match ingest_file_with_policy(db, path, policy).await {
            Ok(r) if r.pipeline_failed => {
                result.sources_failed += 1;
                let source = path.display().to_string();
                result.errors.extend(r.failure_line(&source));
                result.vlm_descriptions += r.vlm_descriptions;
                add_pdf_counts(&mut result, &r);
                result.warnings.extend(r.warnings);
            }
            Ok(r) if r.was_new && r.ocr_skipped => {
                result.sources_registered += 1;
                result.images_skipped += 1;
                result.vlm_descriptions += r.vlm_descriptions;
                add_pdf_counts(&mut result, &r);
                result.warnings.extend(r.warnings);
            }
            Ok(r) if r.was_new => {
                result.sources_registered += 1;
                if is_image_media_type(media_type) {
                    result.image_ocr_completed += 1;
                }
                result.vlm_descriptions += r.vlm_descriptions;
                add_pdf_counts(&mut result, &r);
                result.warnings.extend(r.warnings);
            }
            Ok(_) => {
                result.sources_skipped_duplicate += 1;
            }
            Err(DocsError::StoreBusy(busy)) => return Err(busy.into()),
            // A missing environment (the native sidecar's exit 4) or an equations folder that is
            // not there: every later PDF would fail the same way, so the run stops here with the
            // error, which names the way out.
            Err(e) if e.stops_the_run() => return Err(e.into()),
            Err(e) => {
                result.sources_failed += 1;
                result.errors.push(format!("{}: {}", path.display(), e));
            }
        }
    }
    drop(read_ahead);

    Ok(result)
}

fn add_pdf_counts(result: &mut IngestResult, file: &IngestFileResult) {
    result.pdf_embedded_images_extracted += file.pdf_embedded_images_extracted;
    result.pdf_embedded_images_skipped_filter += file.pdf_embedded_images_skipped_filter;
    result.pdf_image_ocr_runs += file.pdf_image_ocr_runs;
    result.pdf_image_vlm_failures += file.pdf_image_vlm_failures;
    result.pdf_image_ocr_failures += file.pdf_image_ocr_failures;
    result.pdf_pages_rendered += file.pdf_pages_rendered;
    match file.pdf_coord {
        Some(crate::block_chunking::COORD_MARKER) => result.pdf_coord_marker += 1,
        Some(crate::block_chunking::COORD_PDF_NATIVE) => result.pdf_coord_native += 1,
        Some(_) => result.pdf_coord_none += 1,
        None => {}
    }
}

#[cfg(test)]
#[path = "ingest_directory_tests.rs"]
mod tests;
