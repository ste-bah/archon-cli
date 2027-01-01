//! Blocks for the tests of `paragraphs_sections` and its sibling modules.

use crate::paragraphs_sections::BlockView;

pub(crate) fn bv(
    page: u32,
    bt: &'static str,
    text: &'static str,
    bbox: [f32; 4],
) -> BlockView<'static> {
    BlockView {
        page,
        block_type: bt,
        text,
        bbox,
        word_count: text.split_whitespace().count() as u32,
        rel_size: 0.0,
    }
}

pub(crate) fn bvs(
    page: u32,
    bt: &'static str,
    text: &'static str,
    bbox: [f32; 4],
    rel_size: f32,
) -> BlockView<'static> {
    BlockView {
        rel_size,
        ..bv(page, bt, text, bbox)
    }
}
