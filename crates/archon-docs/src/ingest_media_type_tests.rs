use std::path::Path;

use super::{detect_media_type, is_supported_media_type};

/// Every extension archon knows, as it is usually written.
const KNOWN: &[(&str, &str)] = &[
    ("pdf", "application/pdf"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("xls", "application/vnd.ms-excel"),
    ("csv", "text/csv"),
    ("tsv", "text/tab-separated-values"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("tiff", "image/tiff"),
    ("tif", "image/tiff"),
    ("md", "text/markdown"),
    ("markdown", "text/markdown"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("json", "application/json"),
    ("jsonl", "application/x-ndjson"),
    ("ndjson", "application/x-ndjson"),
    ("xml", "application/xml"),
    ("yaml", "application/yaml"),
    ("yml", "application/yaml"),
    ("toml", "application/toml"),
    ("txt", "text/plain"),
];

#[test]
fn capitals_in_the_extension_do_not_change_the_media_type() {
    for (extension, media_type) in KNOWN {
        let (first, rest) = extension.split_at(1);
        let capitals = extension.to_uppercase();
        let capitalized = format!("{}{rest}", first.to_uppercase());
        for written in [extension.to_string(), capitals, capitalized] {
            let name = format!("Report.{written}");
            assert_eq!(detect_media_type(Path::new(&name)), *media_type, "{name}");
        }
    }
}

#[test]
fn a_name_without_an_extension_has_no_known_media_type() {
    // A leading dot hides a file; it does not begin an extension.
    for name in ["README", "pdf", "PDF", ".pdf", ".PDF", "report.", ".md"] {
        let media_type = detect_media_type(Path::new(name));
        assert_eq!(media_type, "application/octet-stream", "{name}");
        assert!(!is_supported_media_type(media_type), "{name}");
    }
}
