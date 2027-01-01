//! Rows for `paragraphs_front`'s tests: built, classified by `classify_document`, their roles in order.

use crate::paragraphs_sections::{BlockView, classify_document};

/// (page, block type, text, rel_size) rows, classified; the roles in order.
pub(crate) fn roles(rows: &[(u32, &str, String, f32)]) -> Vec<&'static str> {
    let views: Vec<BlockView<'_>> = rows
        .iter()
        .enumerate()
        .map(|(i, (page, bt, text, rel))| BlockView {
            page: *page,
            block_type: bt,
            text,
            bbox: [60.0, 60.0 + 20.0 * i as f32, 540.0, 75.0 + 20.0 * i as f32],
            word_count: text.split_whitespace().count() as u32,
            rel_size: *rel,
        })
        .collect();
    classify_document(&views)
        .into_iter()
        .map(|c| c.role)
        .collect()
}

pub(crate) fn row(page: u32, bt: &str, text: &str) -> (u32, String, String, f32) {
    (page, bt.to_string(), text.to_string(), 0.0)
}

pub(crate) fn sized(page: u32, text: &str, rel: f32) -> (u32, String, String, f32) {
    (page, "Text".to_string(), text.to_string(), rel)
}

pub(crate) fn run(rows: &[(u32, String, String, f32)]) -> Vec<&'static str> {
    let owned: Vec<(u32, &str, String, f32)> = rows
        .iter()
        .map(|(p, bt, t, r)| (*p, bt.as_str(), t.clone(), *r))
        .collect();
    roles(&owned)
}

/// A paragraph of `n` words that stops at a full stop.
pub(crate) fn words(lead: &str, n: usize) -> String {
    let mut w: Vec<String> = vec![lead.to_string()];
    w.extend((1..n).map(|i| format!("word{i}")));
    format!("{}.", w.join(" "))
}
