"""Block font sizes and figure placements (docs/ingestion/native-extraction.md)."""

from __future__ import annotations

from collections import defaultdict


NATIVE_EXTRAS_VERSION = 1
SIZE_MARGIN = 2.0          # a line is a block's when its centre lies in the block's box grown by this (points)
FIGURE_MIN_SHARE = 0.02    # a placement under this share of its page is a logo, a rule or an icon: kept, with its reason


def readable_size(size):
    """A span size MuPDF could read: a positive finite number (a Type 3 font can report 0)."""
    return isinstance(size, (int, float)) and size == size and 0 < size < float("inf")


def size_lines(pdf_path):
    """{page0: [(x0, y0, x1, y1, size or None, chars)]}: MuPDF's text lines in the displayed frame (the page
    rotation applied, as the blocks are), each with the character-weighted size of its spans that have a
    readable size; None when none has. Every page is read, a rotated one too (`page_font_lines` skips them)."""
    import pymupdf  # noqa: PLC0415 — the engines that call this have it
    out = defaultdict(list)
    with pymupdf.open(pdf_path) as doc:
        for page in doc:
            turn = page.rotation_matrix if page.rotation else None
            for blk in page.get_text("dict")["blocks"]:
                for line in blk.get("lines", []):
                    spans = [(sp.get("size"), len(sp["text"].strip())) for sp in line["spans"] if sp["text"].strip()]
                    if not spans:
                        continue
                    sized = [(s, n) for s, n in spans if readable_size(s)]
                    weight = sum(n for _s, n in sized)
                    size = round(sum(s * n for s, n in sized) / weight, 2) if weight else None
                    r = pymupdf.Rect(line["bbox"]) * turn if turn is not None else pymupdf.Rect(line["bbox"])
                    out[page.number].append((min(r.x0, r.x1), min(r.y0, r.y1), max(r.x0, r.x1), max(r.y0, r.y1),
                                             size, sum(n for _s, n in spans)))
    return dict(out)


def block_font_size(page0, bbox, lines):
    """(font size or None, lines with a size) of a block: the character-weighted median size of the lines
    whose centre lies in `bbox` grown by SIZE_MARGIN. A line without a readable size is not weighed; a block
    with no sized line has no size (null), never a guess."""
    x0, y0, x1, y1 = bbox[0] - SIZE_MARGIN, bbox[1] - SIZE_MARGIN, bbox[2] + SIZE_MARGIN, bbox[3] + SIZE_MARGIN
    hits = sorted((size, n) for lx0, ly0, lx1, ly1, size, n in lines.get(page0, ())
                  if size is not None and x0 <= (lx0 + lx1) / 2 <= x1 and y0 <= (ly0 + ly1) / 2 <= y1)
    total = sum(n for _s, n in hits)
    acc = 0
    for size, n in hits:
        acc += n
        if acc * 2 >= total:
            return round(size, 2), len(hits)
    return None, 0


def figure_placements(pdf_path, min_share=FIGURE_MIN_SHARE):
    """Every image placement of the PDF, in page order: {page (1-indexed), xref, bbox (displayed frame, top-left
    origin, points), area_share, rotation, skip (null, or why the element layer leaves it out)}. Nothing is
    dropped: a skipped placement keeps its row and its reason."""
    import pymupdf  # noqa: PLC0415
    rows = []
    with pymupdf.open(pdf_path) as doc:
        for page in doc:
            rot = page.rotation
            page_area = page.rect.width * page.rect.height   # displayed size
            # get_image_rects(xref) gives every placement of the xref, so each xref is visited once
            for xref in dict.fromkeys(img[0] for img in page.get_images(full=True)):
                for r in page.get_image_rects(xref):
                    rr = r * page.rotation_matrix if rot else r   # unrotated page coordinates → displayed
                    x0, y0, x1, y1 = min(rr.x0, rr.x1), min(rr.y0, rr.y1), max(rr.x0, rr.x1), max(rr.y0, rr.y1)
                    w, h = x1 - x0, y1 - y0
                    share = (w * h) / page_area if page_area > 0 else 0.0
                    skip = None
                    if w <= 1 or h <= 1:
                        skip = "degenerate rect"
                    elif share < min_share:
                        skip = f"area {share * 100:.2f}% of page < {min_share * 100:.0f}%"
                    rows.append({"page": page.number + 1, "xref": xref,
                                 "bbox": [round(x0, 2), round(y0, 2), round(x1, 2), round(y1, 2)],
                                 "area_share": round(share, 4), "rotation": rot, "skip": skip})
    return rows


def attach_native_extras(tree, pdf_path):
    """Write `font_size` and `size_lines` on every leaf of `tree` (the Marker-shaped tree `to_marker_json`
    builds) and `native_extras` on its root; returns the extras. The leaf's page is its Page's id."""
    lines = size_lines(pdf_path)
    for page in tree["children"]:
        page0 = int(page["id"].split("/")[2])
        for leaf in page["children"]:
            leaf["font_size"], leaf["size_lines"] = block_font_size(page0, leaf["bbox"], lines)
    extras = {"version": NATIVE_EXTRAS_VERSION, "sizes": "pymupdf-dict", "figure_min_share": FIGURE_MIN_SHARE,
              "figures": figure_placements(pdf_path)}
    tree["native_extras"] = extras
    return extras
