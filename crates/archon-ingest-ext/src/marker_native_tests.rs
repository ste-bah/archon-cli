//! The native sidecar's tree goes through the marker walk, which refuses a
//! block of a kind it does not know with the kind and the block named, where it passed over it with its words. The
//! Marker route still passes over Marker's own non-text types. Its own file: `marker_tests.rs` is near 500 lines.

use super::*;

/// A native sidecar tree: one page (`/page/2/` → page 3) holding the given `(kind, text)` blocks.
fn native_page(blocks: &[(&str, &str)]) -> Value {
    let children: Vec<Value> = (blocks.iter().enumerate())
        .map(|(i, (k, t))| serde_json::json!({"block_type": k, "id": format!("/page/2/{k}/{i}"),
            "html": format!("<p>{t}</p>"), "bbox": [10, 20 + 30 * i, 300, 40 + 30 * i], "children": []}))
        .collect();
    serde_json::json!({"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/2/Page/2",
        "bbox": [0, 0, 612, 792], "children": children}]})
}

#[test]
fn native_walk_refuses_a_kind_it_does_not_know_naming_it_and_the_block() {
    // a kind the sidecar never wrote (a sidecar newer than the binary) was passed over with its words
    let tree = native_page(&[
        ("Text", "Body text."),
        ("MadeUpKind", "Participants walked three times a week."),
        ("Text", "More body text."),
    ]);
    let e = parse_native_json(&tree).expect_err("an unknown kind is refused");
    let want = (
        "MadeUpKind",
        Some("/page/2/MadeUpKind/1"),
        3,
        "Participants walked three times a week.",
    );
    assert_eq!(
        (e.kind.as_str(), e.id.as_deref(), e.page, e.text.as_str()),
        want
    );
    let said = NativeTreeError::UnknownKind(e).to_string();
    assert!(
        said.starts_with(
            "pdf-native sidecar wrote a block of kind \"MadeUpKind\" that this archon does not \
        know (block /page/2/MadeUpKind/1, page 3: \"Participants walked three times a week.\")"
        ),
        "{said}"
    );
    // the Marker route still passes over a type it does not know: no change there
    assert_eq!(parse_marker_json(&tree).len(), 2);
}

#[test]
fn native_walk_refuses_a_tree_whose_only_block_is_unknown_and_marker_kinds_it_never_writes() {
    // before: no block at all, so the document fell back to flat text; Marker-only types and a block with no kind or
    // a heading level the walk does not take are not the sidecar's either
    for kind in [
        "MadeUpKind",
        "PageHeader",
        "Figure",
        "Heading9",
        "RunIn2:0",
        "",
    ] {
        let e =
            parse_native_json(&native_page(&[(kind, "Words that would be lost.")])).unwrap_err();
        assert_eq!(
            (e.kind.as_str(), e.page, e.text.as_str()),
            (kind, 3, "Words that would be lost.")
        );
    }
    let none = serde_json::json!({"block_type": "Document", "children": [{"html": "<p>x</p>", "bbox": [0, 0, 1, 1]}]});
    assert!(
        parse_native_json(&none)
            .unwrap_err()
            .to_string()
            .starts_with("a block with no kind")
    );
    assert!(matches!(
        parse_native_str("{not json"),
        Err(NativeTreeError::Json(_))
    ));
}

#[test]
fn native_walk_takes_every_kind_the_sidecar_writes_as_the_marker_walk_does() {
    // every text kind the sidecar wrote over the 499 PDFs at this commit but Table, below (the kind census;
    // one run-in length per level, lengths 4 to 97 written), and Heading6, known though not written: each one block,
    // the Marker walk's
    for kind in [
        "Text",
        "FigureText",
        "Caption",
        "ListItem",
        "FrontMatter",
        "Equation",
        "Footnote",
        "TableText",
        "ReferenceCont",
        "Abstract",
        "SectionHeader",
        "Heading1",
        "Heading2",
        "Heading3",
        "Heading4",
        "Heading5",
        "Heading6",
        "RunIn1:19",
        "RunIn2:4",
        "RunIn3:13",
        "RunIn4:38",
        "RunIn5:30",
    ] {
        let tree = native_page(&[(kind, "Participants walked three times a week.")]);
        let (native, marker) = (parse_native_json(&tree).unwrap(), parse_marker_json(&tree));
        assert_eq!(native.len(), 1, "{kind}");
        assert_eq!(format!("{native:?}"), format!("{marker:?}"), "{kind}");
    }
    // a Table block is the [TABLE] block it was (its own gate decides, unchanged)
    let html = "<table><tr><td>Year</td><td>N</td></tr><tr><td>2019</td><td>12</td></tr><tr><td>2020</td><td>8</td></tr></table>";
    let tree = serde_json::json!({"block_type": "Document", "children": [{"block_type": "Page", "id": "/page/0/Page/0",
        "children": [{"block_type": "Table", "id": "/page/0/Table/0", "html": html, "bbox": [0, 0, 100, 50], "gated": true}]}]});
    let native = parse_native_json(&tree).unwrap();
    assert!(
        native[0]
            .text
            .starts_with("[TABLE] Page 1, 3 rows × 2 columns"),
        "{}",
        native[0].text
    );
    assert_eq!(
        format!("{native:?}"),
        format!("{:?}", parse_marker_json(&tree))
    );
}

#[test]
fn native_walk_refuses_a_run_in_kind_with_a_malformed_level_not_level_zero() {
    // Edge case: `RunIn<level>:<chars>` with a level that is not 1 to 6 (or no level at all) is not a
    // kind the sidecar writes; the native walk refuses it by name, and no block of level 0 (or any level) appears on
    // either walk.
    for kind in [
        "RunIn:x:3",
        "RunInx:3",
        "RunIn:3",
        "RunIn0:3",
        "RunIn7:3",
        "RunIn-1:3",
        "RunIn2:x",
    ] {
        assert_eq!(heading_type_from_str(kind), None, "{kind}");
        let tree = native_page(&[(kind, "Methods. We asked twice.")]);
        let e = parse_native_json(&tree).expect_err(kind);
        assert_eq!(
            (e.kind.as_str(), e.page, e.text.as_str()),
            (kind, 3, "Methods. We asked twice.")
        );
        assert!(e.to_string().contains(&format!("kind {kind:?}")), "{e}");
        let marker = parse_marker_json(&tree);
        assert!(marker.is_empty(), "{kind}: {marker:?}");
    }
    // the well-formed neighbour is taken with its level and length
    let ok = parse_native_json(&native_page(&[("RunIn2:8", "Methods. We asked twice.")])).unwrap();
    assert_eq!(
        ok.iter().map(|b| b.block_type).collect::<Vec<_>>(),
        vec![BlockType::RunIn(2, 8)]
    );
}

#[test]
fn decode_entities_leaves_a_bare_ampersand_and_decodes_amp() {
    // Edge case: a bare `&` beside a `&amp;` — the bare one is left, the reference is decoded, nothing
    // panics on a trailing, doubled or unterminated ampersand or an out-of-range code point.
    assert_eq!(decode_entities("R & D &amp; Co"), "R & D & Co");
    assert_eq!(strip_html("<p>R & D &amp; Co</p>"), "R & D & Co");
    for (raw, want) in [
        ("&", "&"),
        ("&&amp;", "&&"),
        ("&amp;&", "&&"),
        ("tail &", "tail &"),
        ("&amp", "&amp"),
        ("& amp;", "& amp;"),
        ("&#;", "&#;"),
        ("&#0;", "&#0;"),
        ("&#x110000;", "&#x110000;"),
        ("&#xD800;", "&#xD800;"),
    ] {
        assert_eq!(decode_entities(raw), want, "{raw}");
    }
}
