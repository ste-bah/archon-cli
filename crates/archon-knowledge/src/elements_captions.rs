//! Element layer: the caption rules. The caption paragraph an element on a page takes,
//! the caption group that paragraph belongs to, the notes under a table, and the nearest body paragraph,
//! which owns an element that has no caption.

/// How far below a table (points) its first note may start (mirrors the paragraph rule).
pub const NOTE_REACH: f32 = crate::paragraphs_sections::TABLE_NOTE_REACH;

/// How far (points) a caption may sit from an element's edge and still belong to it.
pub const CAPTION_REACH: f32 = 150.0;

/// A caption candidate: paragraph id, box, text.
#[derive(Clone, Debug)]
pub struct CaptionCandidate {
    pub para_id: String,
    pub page: u32,
    pub bbox: [f32; 4],
    pub text: String,
    pub role: String,
    /// Reading-order position on the page (the paragraph's ordinal).
    pub ordinal: u32,
}

/// The caption group that contains candidate `i`: a label-only caption ("Table 8")
/// with the caption paragraphs that directly follow it (consecutive ordinals, at most two,
/// stopping after one that ends its sentence, never a caption that has its own label).
/// Any other caption is a group of one. Indices into `candidates`, in reading order.
pub fn caption_group(i: usize, candidates: &[CaptionCandidate]) -> Vec<usize> {
    use crate::paragraphs_sections::{is_bare_caption_label, is_caption_text};
    let at = |page: u32, ordinal: u32| {
        candidates
            .iter()
            .position(|c| c.page == page && c.ordinal == ordinal && c.role == "caption")
    };
    let words = |c: &CaptionCandidate| c.text.split_whitespace().count() as u32;
    let continues = |c: &CaptionCandidate| {
        !is_caption_text(&c.text, words(c)) && !is_bare_caption_label(&c.text)
    };
    let ends = |c: &CaptionCandidate| c.text.trim_end().ends_with(['.', ':']);
    let c = &candidates[i];
    // find the head: this paragraph, or a bare label one or two paragraphs before it
    let mut head = i;
    if !is_bare_caption_label(&c.text)
        && continues(c)
        && let Some(p1) = c.ordinal.checked_sub(1).and_then(|o| at(c.page, o))
    {
        if is_bare_caption_label(&candidates[p1].text) {
            head = p1;
        } else if continues(&candidates[p1])
            && !ends(&candidates[p1])
            && let Some(p2) = c.ordinal.checked_sub(2).and_then(|o| at(c.page, o))
            && is_bare_caption_label(&candidates[p2].text)
        {
            head = p2;
        }
    }
    let h = &candidates[head];
    let mut group = vec![head];
    // the second half of a caption set across two columns (same top edge, to the right)
    let beside: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(k, c)| {
            *k != head
                && c.page == h.page
                && c.role == "caption"
                && (c.bbox[1] - h.bbox[1]).abs() <= 4.0
                && c.bbox[0] >= h.bbox[2] - 2.0
                && continues(c)
        })
        .map(|(k, _)| k)
        .collect();
    if !is_bare_caption_label(&h.text) {
        group.extend(beside);
        return group;
    }
    for k in 1..=2 {
        let Some(n) = at(h.page, h.ordinal + k) else {
            break;
        };
        if !continues(&candidates[n]) {
            break;
        }
        group.push(n);
        if ends(&candidates[n]) {
            break;
        }
    }
    group.extend(beside);
    group
}

/// The notes under a table: the `table-note` paragraph that starts within
/// NOTE_REACH below the table and overlaps it horizontally, and the `table-note` paragraphs
/// that directly follow it (consecutive ordinals). Indices into `candidates`, in order.
pub fn table_notes(page: u32, b: [f32; 4], candidates: &[CaptionCandidate]) -> Vec<usize> {
    let first = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            let gap = c.bbox[1] - b[3];
            c.page == page
                && c.role == "table-note"
                && (-2.0..=NOTE_REACH).contains(&gap)
                && c.bbox[2].min(b[2]) - c.bbox[0].max(b[0]) > 0.0
        })
        .min_by(|x, y| x.1.bbox[1].total_cmp(&y.1.bbox[1]))
        .map(|(i, _)| i);
    let Some(first) = first else {
        return Vec::new();
    };
    let mut out = vec![first];
    let mut ord = candidates[first].ordinal;
    while let Some(n) = candidates
        .iter()
        .position(|c| c.page == page && c.role == "table-note" && c.ordinal == ord + 1)
    {
        out.push(n);
        ord += 1;
    }
    out
}

/// Index of the caption that belongs to an element on `page` with box `b`: same page, within
/// `CAPTION_REACH` of the element's nearer edge; the preferred side (`below` for figures,
/// above for tables) wins when both sides have one, else the nearest.
pub fn nearest_caption(
    page: u32,
    b: [f32; 4],
    below_preferred: bool,
    candidates: &[CaptionCandidate],
) -> Option<usize> {
    let mut best: Option<(bool, f32, usize)> = None; // (preferred side, distance, index)
    for (i, c) in candidates.iter().enumerate() {
        if c.page != page || c.role != "caption" {
            continue;
        }
        let horizontal_overlap = c.bbox[0] < b[2] + 20.0 && b[0] < c.bbox[2] + 20.0;
        if !horizontal_overlap {
            continue;
        }
        let is_below = c.bbox[1] >= b[3] - 5.0;
        let is_above = c.bbox[3] <= b[1] + 5.0;
        let distance = if is_below {
            c.bbox[1] - b[3]
        } else if is_above {
            b[1] - c.bbox[3]
        } else {
            0.0 // overlaps the element box (caption inside the figure area)
        };
        if distance > CAPTION_REACH {
            continue;
        }
        let preferred = if below_preferred { is_below } else { is_above };
        let key = (preferred, distance.max(0.0), i);
        best = match best {
            None => Some(key),
            Some(cur) => {
                // preferred side first, then the shorter distance
                if (key.0 && !cur.0) || (key.0 == cur.0 && key.1 < cur.1) {
                    Some(key)
                } else {
                    Some(cur)
                }
            }
        };
    }
    best.map(|(_, _, i)| i)
}

/// Nearest body paragraph on the page (vertical distance between boxes).
pub(crate) fn nearest_body(
    page: u32,
    b: [f32; 4],
    candidates: &[CaptionCandidate],
) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (i, c) in candidates.iter().enumerate() {
        if c.page != page || c.role != "body" {
            continue;
        }
        let d = if c.bbox[1] >= b[3] {
            c.bbox[1] - b[3]
        } else if c.bbox[3] <= b[1] {
            b[1] - c.bbox[3]
        } else {
            0.0
        };
        if best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

#[cfg(test)]
#[path = "elements_captions_tests.rs"]
mod tests;
