"""The pipeline: every pass over the blocks in order, and the Marker-format tree it emits."""

from __future__ import annotations

import html as html_mod
import sys
from collections import Counter, defaultdict

from .common import figure_box_of, PAGE_NUM_RE
from .mupdf_chars import join_surrogates, SURROGATE_RE
from .postprocess import doc_body_size, order_two_column, strip_running_heads
from .blocks import classify, detect_tsv_tables, merge_line_blocks, split_paragraphs
from .front_pages import cover_sheets, mark_front_pages
from .heading_numbers import join_heading_numbers
from .heading_styles import headings_found
from .headings import mark_headings
from .footnotes import mark_face_abstract, mark_footnotes
from .equations import merge_equations, write_equation_log
from .reference_entries import _line_boxes, _merge_lines, PAGE_LABEL_RE
from .references import mark_reference_lists
from .text_kinds import mark_code_blocks, mark_figure_text, mark_table_text
from .native_equations import mark_native_equations, native_equation_rows


def block_html(b, body_size):
    if b.kind in ("Table", "Equation") and b.html is not None:
        return b.html
    text = html_mod.escape(b.printed_text())   # spaced as pdftotext prints it
    if b.kind and b.kind.startswith("Heading"):               # a heading whose level is known
        return f"<h{b.kind[7:]}>{text}</h{b.kind[7:]}>"
    if b.kind == "SectionHeader":
        tag = "h1" if body_size > 0 and b.median_size() > body_size * 1.4 else "h2"
        return f"<{tag}>{text}</{tag}>"
    return f"<p>{text}</p>"


def to_marker_json(page_dims, blocks, body_size=None):
    """Emit the Marker-compatible nested tree (Document -> Page -> leaf blocks). `body_size` (heading
    levels) is measured before an equation merge, so that merge changes no other block's markup."""
    by_page = defaultdict(list)
    for b in blocks:
        by_page[b.page].append(b)
    body_size = doc_body_size(blocks) if body_size is None else body_size
    stats = Counter()

    def writable(text):
        """The markup without a surrogate, whatever it came from (a table cell can keep pymupdf4llm's text): UTF-8
        has no form for one, and the tree could not be printed."""
        if not SURROGATE_RE.search(text):
            return text
        return "".join(c for c, _ in join_surrogates([(c, None) for c in text], stats))

    pages = []
    all_pages = sorted(set(page_dims) | set(by_page))
    for p in all_pages:
        w, h = page_dims.get(p, (612.0, 792.0))
        children = []
        for i, b in enumerate(by_page.get(p, [])):
            children.append(
                {
                    "block_type": b.kind,
                    "id": f"/page/{p}/{b.kind}/{i}",
                    "html": writable(block_html(b, body_size)),
                    "bbox": [round(v, 2) for v in b.bbox],
                    "children": [],
                    # a table the layout guards already passed: the ingest checks
                    # only that it is a grid
                    **({"gated": True} if b.kind == "Table" and b.gated else {}),
                }
            )
        pages.append(
            {
                "block_type": "Page",
                "id": f"/page/{p}/Page/{p}",
                "bbox": [0, 0, round(w, 2), round(h, 2)],
                "children": children,
            }
        )
    if stats["lone_surrogates"]:
        print(f"pdf-native: lone surrogates dropped from the markup: {stats['lone_surrogates']}", file=sys.stderr)
    return {"block_type": "Document", "children": pages}


def pipeline_blocks(page_dims, blocks, engine, font_lines=None, equations=None, font_styles=None, outline=None,
                    figures=None):
    """The blocks in reading order, as `run_pipeline` emits them, and the body size their markup is measured
    against (`to_marker_json`). `figures`: the pages' figure boxes (`extract_hybrid`), for `mark_figure_text`."""
    covers = cover_sheets(blocks)  # before the running heads go
    running = Counter()
    blocks = strip_running_heads(blocks, page_dims, stats=running)
    if running:
        print(f"pdf-native: running heads: {dict(running)}", file=sys.stderr)
    if engine == "tsv":
        by_page = defaultdict(list)
        for b in blocks:
            by_page[b.page].append(b)
        rebuilt = []
        for p in sorted(by_page):
            rebuilt.extend(detect_tsv_tables(by_page[p]))
        blocks = rebuilt
    # Paragraph geometry: join double-spaced line blocks, then cut every
    # multi-line block at paragraph starts. Both are no-ops on already-good blocks.
    blocks = merge_line_blocks(blocks)
    blocks = split_paragraphs(blocks)
    # a cover sheet and contents pages are front matter, and the first-page passes read the first content page
    front = Counter()
    first = mark_front_pages(blocks, covers, front)
    if front:
        print(f"pdf-native: front pages: {dict(front)}", file=sys.stderr)
    # section headings from the outline and the paper's heading styles, before `classify`
    heads = Counter()
    if font_styles is not None or outline:
        blocks = mark_headings(blocks, outline, font_styles, heads, first=first, figures=figures, page_dims=page_dims)
        if heads:
            print(f"pdf-native: headings: {dict(heads)}", file=sys.stderr)
    body_size = doc_body_size(blocks)
    classify(blocks, body_size, size_headings=not headings_found(heads))
    notes = Counter()
    blocks = mark_footnotes(blocks, page_dims, body_size, notes, font_lines, first=first)
    if notes:
        print(f"pdf-native: footnotes: {dict(notes)}", file=sys.stderr)
    # an unlabelled abstract set in a face of its own, after the first page's notes are split
    if mark_face_abstract(blocks, font_styles, first, front):
        print("pdf-native: abstract told apart by its face", file=sys.stderr)
    by_page = defaultdict(list)
    for b in blocks:
        by_page[b.page].append(b)
    # route B: Marker's display equations replace the native lines under them, page by page,
    # after the reading order is set, so that no other block moves or changes
    eqs_by_page = defaultdict(list)
    for e in (equations or {}).get("equations", []):
        eqs_by_page[e["page"] - 1].append(e)
    markup_size = doc_body_size([b for p in by_page for b in by_page[p]])
    eq_stats, eq_log = Counter(), []
    ordered = []
    for p in sorted(set(by_page) | set(eqs_by_page)):
        w = page_dims.get(p, (612.0, 792.0))[0]
        page_blocks = order_two_column(by_page.get(p, []), w)
        if eqs_by_page.get(p):
            rec_size = (equations.get("pages") or {}).get(str(p + 1))
            page_blocks = merge_equations(page_blocks, p, eqs_by_page[p], body_size, eq_stats, eq_log,
                                          page_dims.get(p), rec_size, (equations.get("frames") or {}).get(p + 1))
        ordered.extend(page_blocks)
    # a printed line poppler cut in two blocks is one row again, before the reference lists
    cuts = Counter()
    ordered = join_cut_lines(ordered, cuts, figures, page_dims)
    if cuts:
        print(f"pdf-native: cut lines: {dict(cuts)}", file=sys.stderr)
    # the reference lists: one entry per row with its number, after the reading order is set
    refs = Counter()
    ordered = mark_reference_lists(ordered, page_dims, font_styles, refs)
    if refs:
        print(f"pdf-native: references: {dict(refs)}", file=sys.stderr)
    figs = Counter()
    mark_figure_text(ordered, figures, page_dims, figs)
    if figs:
        print(f"pdf-native: figure text: {dict(figs)}", file=sys.stderr)
    # code listings and algorithms, and the text of tables the extraction did not take, are not the body
    code = Counter()
    mark_code_blocks(ordered, font_styles, code)
    mark_table_text(ordered, figures, first, code)
    if code:
        print(f"pdf-native: code and table text: {dict(code)} (table text is TableText)", file=sys.stderr)
    # display formulas left as the PDF's text, last, so that no other pass reads them as text
    native = Counter()
    unmerged = defaultdict(list)
    for entry in eq_log:
        if entry.get("status") == "not merged" and entry.get("box"):
            unmerged[entry["page"] - 1].append(entry["box"])
    mark_native_equations(ordered, font_styles, unmerged, native)
    if native:
        print(f"pdf-native: native equations: {dict(native)}", file=sys.stderr)
    if equations is not None:
        eq_stats["equations_in_record"] = len(equations.get("equations", []))
        # the store's equation rows: the merged and inserted equations and these (`equation_merge_check.py`)
        eq_stats["equations_native_rows"] = native_equation_rows(ordered)
        print(f"pdf-native: equations: {dict(eq_stats)}", file=sys.stderr)
        write_equation_log(equations, eq_stats, eq_log)
    # last, so that every pass above reads the blocks as they were delivered
    numbers = Counter()
    ordered = join_heading_numbers(ordered, body_size, numbers)
    if numbers["heading_numbers_joined"]:
        print(f"pdf-native: numbers joined to their headings: {numbers['heading_numbers_joined']}", file=sys.stderr)
    return ordered, markup_size


def continues_printed_line(last, first, size, block_x0, one_line):
    """`first`, a block's first line, goes on from `last`, the line the block before ended: level with it (middles
    within half the lower line), starting where it stops (at most 1.5 em after its end), and set mid-line: 2 em or
    more in from its own block's left edge (its other lines start at the column's edge), or, a block of one line, at
    most 1 em after the line's end. A paragraph in the next column starts at its own edge."""
    gap = first[0] - last[2]
    if abs((last[1] + last[3]) / 2 - (first[1] + first[3]) / 2) > 0.5 * min(last[3] - last[1], first[3] - first[1]):
        return False
    if not -1.0 <= gap <= 1.5 * size:
        return False
    return gap <= 1.0 * size if one_line else first[0] >= block_x0 + 2.0 * size


def join_cut_lines(blocks, stats=None, figures=None, page_dims=None):
    """A text block whose first line goes on from the line the block before it ended (`continues_printed_line`)
    joins that block, its first line into that line (prose split around inline math, Chen 2023 p5 '… group
    [F' / '(16 , 418) = 1.738, …'; an author line split at an ORCID icon; a caption's description). The block before
    is text, a list item or a caption; the block joining is text or a list item. Page numbers and labels (the page's
    printed number) never join; nor do headings, notes, or text inside a figure's box (`figures`: an axis's ticks on
    one baseline stay apart for `mark_figure_text`). Words and their order are kept."""
    stats = stats if stats is not None else Counter()
    figures, page_dims = figures or {}, page_dims or {}

    def in_figure(b):
        w, h = page_dims.get(b.page, (612.0, 792.0))
        return figure_box_of(b.bbox, figures.get(b.page, []), w * h) is not None

    out = []
    for b in blocks:
        prev = out[-1] if out else None
        t, pt = b.text().strip(), (prev.text().strip() if prev is not None else "")
        if (prev is not None and prev.page == b.page and prev.kind in ("Text", "ListItem", "Caption")
                and b.kind in ("Text", "ListItem") and b.lines and prev.lines
                and not (PAGE_NUM_RE.match(t) or PAGE_LABEL_RE.match(t) or PAGE_NUM_RE.match(pt) or PAGE_LABEL_RE.match(pt))):
            pl, bl = _line_boxes(prev), _line_boxes(b)
            if (continues_printed_line(pl[-1], bl[0], prev.median_size() or 10.0, b.x0, len(bl) == 1)
                    and not in_figure(b) and not in_figure(prev)):
                merged = _merge_lines(prev, b.line_geoms())
                merged.kind = prev.kind
                out[-1] = merged
                stats["cut_lines_joined"] += 1
                continue
        out.append(b)
    return out


def run_pipeline(page_dims, blocks, engine, font_lines=None, equations=None, font_styles=None, outline=None,
                 figures=None):
    ordered, markup_size = pipeline_blocks(page_dims, blocks, engine, font_lines, equations, font_styles, outline,
                                           figures)
    return to_marker_json(page_dims, ordered, markup_size)
