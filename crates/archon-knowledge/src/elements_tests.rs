use super::*;

#[test]
fn element_id_is_stable_and_content_addressed() {
    let b = [10.0, 20.0, 300.0, 200.0];
    let a = element_id("doc", "figure", 3, b, "xref:12");
    assert_eq!(a, element_id("doc", "figure", 3, b, "xref:12"));
    assert!(a.starts_with("el-") && a.len() == 3 + 32);
    assert_ne!(
        a,
        element_id("doc", "table", 3, b, "xref:12"),
        "kind is part of the address"
    );
    assert_ne!(
        a,
        element_id("doc", "figure", 4, b, "xref:12"),
        "page is part of the address"
    );
    assert_ne!(
        a,
        element_id("doc", "figure", 3, [10.0, 20.0, 300.0, 201.0], "xref:12"),
        "box is part of the address"
    );
    assert_ne!(a, element_id("other", "figure", 3, b, "xref:12"));
}

#[test]
fn table_header_dimensions() {
    assert_eq!(
        table_dims("[TABLE] Page 3, 18 rows × 5 columns\n| a |"),
        Some((18, 5))
    );
    assert_eq!(
        table_dims("[TABLE] Page 12, 1 rows × 3 columns\n"),
        Some((1, 3))
    );
    assert_eq!(table_dims("| a | b |\n"), None, "no header — not a table");
    assert_eq!(table_dims(""), None);
    // A one-row block is not a table and says why; a real table passes.
    assert_eq!(
        table_skip_reason("[TABLE] Page 12, 1 rows × 3 columns\n| a | b | c |"),
        Some("1 row × 3 columns — not a table".to_string())
    );
    assert_eq!(
        table_skip_reason("| a | b |\n"),
        Some("no [TABLE] header — not a table".to_string())
    );
    assert_eq!(
        table_skip_reason("[TABLE] Page 3, 18 rows × 5 columns\n| a |"),
        None
    );
}
