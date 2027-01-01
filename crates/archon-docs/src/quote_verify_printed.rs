//! Quote verification: the number a page prints as its own.
//!
//! The ingest takes every paragraph that is only a number of one to three digits out of the text
//! and stores it as a `PageNumber` locator with its box. Most are page numbers. The others are
//! the number of a heading, a piece of an equation, a line number in a margin. The ingest sees one
//! block at a time and cannot tell them apart; here the whole document is at hand. A lone number
//! is taken for the page's printed number only if the document bears it out:
//!
//! - it is set apart: no other lone number in its line (the marks of a ruler), no text right
//!   beside it (a heading after its number);
//! - it stands at the head or the foot of its page, outside everything else on the page, and the
//!   sheet before or after carries the number before or after it, or two other sheets fit it;
//! - or, with something printed outside it, two other sheets carry a fitting number at the same
//!   height;
//! - or, in a document read without boxes, two other sheets carry a fitting number.
//!
//! Two numbers fit if they are as far apart as their sheets. A page with no such number has none:
//! a missing number can be looked up, a wrong one is cited.
//!
//! Roman numerals and numbers of four digits stay in the text at the ingest. They are read from
//! the block rows here, by the same rules.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::models::{ChunkArtifact, ChunkBlock, Locator, LocatorKind};
use crate::quote_verify_fragments::parse_bbox;

/// Boxes of one line or one edge differ by less than this (PDF points).
const TOLERANCE: f32 = 3.0;
/// A page number has at least this many times its own height of white beside it.
const WHITE_BESIDE: f32 = 2.0;

type Boxed = [f32; 4];

/// A paragraph that is only a number.
struct Lone {
    page: u32,
    text: String,
    roman: bool,
    value: i64,
    bbox: Option<Boxed>,
    place: Place,
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Outside everything else on its page.
    Edge,
    /// Set apart, with something printed outside it.
    Within,
    /// No box is known.
    Unknown,
}

impl Lone {
    fn read(page: u32, text: &str, bbox: Option<Boxed>) -> Option<Lone> {
        let text = text.trim();
        let digits = (1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        let value = if digits {
            text.parse().ok()?
        } else {
            roman_value(text)?
        };
        Some(Lone {
            page,
            text: text.to_string(),
            roman: !digits,
            value,
            bbox,
            place: Place::Unknown,
        })
    }

    /// What two numbers that fit have in common.
    fn series(&self) -> (bool, i64) {
        (self.roman, self.value - i64::from(self.page))
    }

    /// How many other sheets bear the number out, or `None` if they are too few.
    fn borne_out(&self, series: &[&Lone]) -> Option<usize> {
        let near = |a: &Boxed, b: &Boxed| (a[1] - b[1]).abs() <= TOLERANCE;
        let others: BTreeSet<u32> = series
            .iter()
            .filter(|o| o.page != self.page)
            .filter(|o| match (self.place, &self.bbox, &o.bbox) {
                (Place::Edge, ..) => o.place == Place::Edge,
                (Place::Within, Some(a), Some(b)) => near(a, b),
                (place, ..) => place == o.place,
            })
            .map(|o| o.page)
            .collect();
        let beside = others.iter().any(|p| p.abs_diff(self.page) == 1);
        (others.len() >= 2 || (self.place == Place::Edge && beside)).then_some(others.len())
    }
}

/// The printed number of each page that has one, by PDF page.
pub(crate) fn printed_pages(
    locators: &[Locator],
    chunks: &[ChunkArtifact],
    blocks: &BTreeMap<String, Vec<ChunkBlock>>,
) -> BTreeMap<u32, String> {
    let mut lone: Vec<Lone> = locators
        .iter()
        .filter(|l| l.kind == LocatorKind::PageNumber)
        .filter_map(|l| Lone::read(l.page_num, &l.value, parse_bbox(&l.bbox).filter(has_area)))
        .collect();
    let mut text_boxes: BTreeMap<u32, Vec<Boxed>> = BTreeMap::new();
    for chunk in chunks {
        for b in blocks.get(&chunk.chunk_id).into_iter().flatten() {
            let bbox = [b.x0, b.y0, b.x1, b.y1];
            let text = chunk.content.get(b.char_start..b.char_end).unwrap_or("");
            match Lone::read(b.page, text, Some(bbox)) {
                Some(l) => lone.push(l),
                None => text_boxes.entry(b.page).or_default().push(bbox),
            }
        }
    }
    let mut on_page: BTreeMap<u32, Vec<Lone>> = BTreeMap::new();
    for l in lone {
        // Page 0 stands for all the sheets whose page is not known.
        if l.page > 0 {
            on_page.entry(l.page).or_default().push(l);
        }
    }
    let placed: Vec<Lone> = on_page
        .into_iter()
        .flat_map(|(page, lone)| {
            set_apart(lone, text_boxes.get(&page).map_or(&[][..], Vec::as_slice))
        })
        .filter(|l| l.value > 0) // no page is numbered 0
        .collect();
    let mut series: HashMap<(bool, i64), Vec<&Lone>> = HashMap::new();
    for l in &placed {
        series.entry(l.series()).or_default().push(l);
    }
    // The best borne out number of each page; two different ones borne out alike are none.
    let mut best: BTreeMap<u32, (usize, Option<&str>)> = BTreeMap::new();
    for l in &placed {
        let Some(count) = l.borne_out(&series[&l.series()]) else {
            continue;
        };
        let e = best.entry(l.page).or_insert((count, Some(&l.text)));
        if count > e.0 {
            *e = (count, Some(&l.text));
        } else if count == e.0 && e.1 != Some(&l.text) {
            e.1 = None;
        }
    }
    best.into_iter()
        .filter_map(|(page, (_, text))| Some((page, text?.to_string())))
        .collect()
}

/// The numbers of one page that are set apart, each with its place on the page.
fn set_apart(lone: Vec<Lone>, text: &[Boxed]) -> Vec<Lone> {
    let boxes: Vec<Option<Boxed>> = lone.iter().map(|l| l.bbox).collect();
    let mut out = Vec::new();
    for (i, mut l) in lone.into_iter().enumerate() {
        if let Some(b) = l.bbox {
            let numbers: Vec<Boxed> = boxes
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .filter_map(|(_, o)| *o)
                .collect();
            let white = WHITE_BESIDE * (b[3] - b[1]);
            if numbers.iter().any(|o| same_line(&b, o))
                || text
                    .iter()
                    .any(|o| same_line(&b, o) && o[0] - b[2] < white && b[0] - o[2] < white)
            {
                continue;
            }
            let others = || numbers.iter().chain(text).filter(|o| !same_line(&b, o));
            let head = others().all(|o| o[1] >= b[3] - TOLERANCE);
            let foot = others().all(|o| o[3] <= b[1] + TOLERANCE);
            l.place = if head || foot {
                Place::Edge
            } else {
                Place::Within
            };
        }
        out.push(l);
    }
    out
}

/// Whether `o` is printed in the line of `b`: they overlap by half the lower of the two.
fn same_line(b: &Boxed, o: &Boxed) -> bool {
    let overlap = b[3].min(o[3]) - b[1].max(o[1]);
    overlap > 0.5 * (b[3] - b[1]).min(o[3] - o[1])
}

fn has_area(b: &Boxed) -> bool {
    b[2] > b[0] && b[3] > b[1]
}

/// The value of a Roman numeral as front matter prints it: one case, the usual spelling.
fn roman_value(text: &str) -> Option<i64> {
    const LAST: i64 = 399;
    let lower = text.to_ascii_lowercase();
    let one_case = text == lower || text == text.to_ascii_uppercase();
    if !one_case || lower.is_empty() || !lower.bytes().all(|b| b"ivxlc".contains(&b)) {
        return None;
    }
    (1..=LAST).find(|&n| roman_numeral(n) == lower)
}

fn roman_numeral(mut n: i64) -> String {
    const SIGNS: [(&str, i64); 9] = [
        ("c", 100),
        ("xc", 90),
        ("l", 50),
        ("xl", 40),
        ("x", 10),
        ("ix", 9),
        ("v", 5),
        ("iv", 4),
        ("i", 1),
    ];
    let mut out = String::new();
    for (sign, worth) in SIGNS {
        while n >= worth {
            out.push_str(sign);
            n -= worth;
        }
    }
    out
}

#[cfg(test)]
#[path = "quote_verify_printed_tests.rs"]
mod tests;
