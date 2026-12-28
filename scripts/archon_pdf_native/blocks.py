"""Shared post-processing: tsv tables, paragraphs and block kinds."""

from __future__ import annotations

from collections import defaultdict

from .model import RawBlock
from .common import (
    _block_from_lines, CAPTION_LABEL_RE, CAPTION_RE, cluster, LIST_RE, _median, nearest, PAGE_NUM_RE, table_html,
    TERMINAL_PUNCT,
)


def detect_tsv_tables(page_blocks):
    """Grid detection for the tsv engine: a run of short blocks forming >= 3
    aligned rows x >= 2 aligned columns becomes ONE Table block. Cells are
    consumed; other blocks pass through in order."""
    short = [b for b in page_blocks if b.kind is None and b.word_count() <= 4 and len(b.lines) == 1]
    if len(short) < 6:
        return page_blocks
    # Split candidates into vertical groups on big y-gaps (stray shorts elsewhere
    # on the page must not glue into the grid).
    short.sort(key=lambda b: (b.y0, b.x0))
    groups, cur = [], [short[0]]
    for b in short[1:]:
        if b.y0 - cur[-1].y0 > 40:
            groups.append(cur)
            cur = [b]
        else:
            cur.append(b)
    groups.append(cur)

    consumed = set()
    tables = []
    for g in groups:
        if len(g) < 6:
            continue
        rows = cluster(sorted(b.y0 for b in g), tol=3.0)
        cols = cluster(sorted(b.x0 for b in g), tol=5.0)
        if len(rows) < 3 or len(cols) < 2 or len(g) < len(rows) * len(cols) * 0.7:
            continue
        grid = defaultdict(dict)
        for b in g:
            r = nearest(rows, b.y0)
            c = nearest(cols, b.x0)
            grid[r][c] = (grid[r].get(c, "") + " " + b.text()).strip()
            consumed.add(id(b))
        cells = [[grid[r].get(c, "") for c in sorted(cols)] for r in sorted(rows)]
        tb = RawBlock(g[0].page)
        tb.x0 = min(b.x0 for b in g)
        tb.y0 = min(b.y0 for b in g)
        tb.x1 = max(b.x1 for b in g)
        tb.y1 = max(b.y1 for b in g)
        tb.kind = "Table"
        tb.html = table_html(cells)
        tb.lines = [(0, ["[table]"])]
        tables.append(tb)

    if not tables:
        return page_blocks
    out, inserted = [], set()
    for b in page_blocks:
        if id(b) in consumed:
            for t in tables:  # insert each table at its first cell's position
                if id(t) not in inserted and t.page == b.page and t.y0 <= b.y0 + 3:
                    out.append(t)
                    inserted.add(id(t))
            continue
        out.append(b)
    for t in tables:
        if id(t) not in inserted:
            out.append(t)
    return out


def split_paragraphs(blocks):
    """Cut a multi-line block at paragraph starts.

    poppler's "paragraph" is a run of uniformly spaced lines, so an indent-only layout
    (IEEE, LNCS, Elsevier, MDPI, PLOS…) arrives as one block per column. Inside a
    left-aligned block a new paragraph starts at a line that is
      - indented by >= 0.6 em relative to the block's dominant left edge, or
      - preceded by a line that stops >= 15 % short of the block's right edge and is
        not a hyphenated break (the classic ragged last line), or
      - separated from the previous line by an extra vertical gap (>= 1.8 x pitch).
    Hanging-indent blocks (reference lists: most lines indented, first lines flush)
    split at the flush lines instead. Blocks whose lines are not left-aligned (centered
    titles, equations) and single-line blocks are left alone.
    """
    out = []
    for b in blocks:
        if b.kind is not None or len(b.lines) < 2:
            out.append(b)
            continue
        geoms = b.line_geoms()
        size = b.median_size() or 10.0
        xs = [g[2][0] for g in geoms]
        left = min(xs)
        flush = [x - left < 0.3 * size for x in xs]
        indented = [x - left >= 0.6 * size for x in xs]
        # Hanging indent (reference lists): the first line is flush and at least half
        # of the following lines are indented continuation lines.
        hanging = flush[0] and len(xs) >= 2 and sum(indented[1:]) * 2 >= len(xs) - 1
        if not hanging and sum(flush) < max(2, len(xs) // 2):
            out.append(b)  # centered / ragged-left: not body text, leave as is
            continue
        right = max(g[2][2] for g in geoms)
        width = right - left
        pitches = [geoms[i][2][1] - geoms[i - 1][2][1] for i in range(1, len(geoms))]
        pitch = _median([p for p in pitches if p > 0], size * 1.2)
        groups = [[geoms[0]]]
        for i in range(1, len(geoms)):
            _k, words, (x0, y0, _x1, _y1), _s = geoms[i]
            _pk, pwords, (_px0, py0, px1, _py1), _ps = geoms[i - 1]
            if hanging:
                start = (x0 - left) < 0.3 * size
            else:
                start = (x0 - left) >= 0.6 * size
                if not start and width > 4 * size and (x0 - left) < 0.3 * size:
                    prev_short = (right - px1) >= 0.15 * width
                    hyphen = bool(pwords) and pwords[-1].endswith("-")
                    start = prev_short and not hyphen
            if pitch > 0 and (y0 - py0) >= 1.8 * pitch:
                start = True
            if start:
                groups.append([geoms[i]])
            else:
                groups[-1].append(geoms[i])
        if len(groups) == 1:
            out.append(b)
        else:
            out.extend(_block_from_lines(b.page, g) for g in groups)
    return out


def merge_line_blocks(blocks):
    """Join runs of single-line blocks that are really one double-spaced paragraph:
    consecutive, same page, >= 5 words each, similar glyph size, left edges
    within one indent of each other, horizontal overlap (same column), and a vertical
    pitch between 0.8 and 2.6 x the glyph size. The joined block then goes through
    split_paragraphs, so real paragraph starts (indents) are cut again."""
    out = []
    run = []

    def flush_run():
        if len(run) >= 2:
            geoms = []
            for rb in run:
                geoms.extend(rb.line_geoms())
            out.append(_block_from_lines(run[0].page, geoms))
        else:
            out.extend(run)
        run.clear()

    for b in blocks:
        single = (
            b.kind is None
            and len(b.lines) == 1
            and b.word_count() >= 5
            and not PAGE_NUM_RE.match(b.text().strip())
        )
        if not single:
            flush_run()
            out.append(b)
            continue
        if run:
            prev = run[-1]
            size = _median(prev.sizes, 10.0)
            bsize = _median(b.sizes, 10.0)
            same_page = b.page == prev.page
            similar = abs(bsize - size) <= 0.25 * max(size, 1.0)
            overlap = min(b.x1, prev.x1) - max(b.x0, prev.x0) > 0.5 * min(b.x1 - b.x0, prev.x1 - prev.x0)
            aligned = -1.0 <= (b.x0 - min(r.x0 for r in run)) <= 3.0 * size
            gap = b.y0 - prev.y0
            spaced = 0.8 * size <= gap <= 2.6 * size
            if same_page and similar and overlap and aligned and spaced:
                run.append(b)
                continue
            flush_run()
        run.append(b)
    flush_run()
    return out


def classify(blocks, body_size, size_headings=True):
    """Assign a Marker block_type to every non-table block. `size_headings=False` when `mark_headings` found
    the paper's headings: a short line set larger than the body is then not a heading for its size
    alone (in the outlined PDFs, 90 % of such lines match no section title: axis labels, symbols, the
    arXiv stamp)."""
    for b in blocks:
        if b.kind is not None:
            continue
        t = b.text().strip()
        if PAGE_NUM_RE.match(t):
            b.kind = "Text"  # standalone number → Rust locator capture strips it
        elif CAPTION_RE.match(t) or (len(b.lines) > 1 and CAPTION_LABEL_RE.match(" ".join(b.lines[0][1]))):
            # a label alone on the block's first line is one whatever the next line holds (Dougherty
            # 2016 p5, 'Table 1' over 'analysis', the wrapped end of the title poppler set beside it)
            b.kind = "Caption"
        elif LIST_RE.match(t):
            b.kind = "ListItem"
        elif (
            size_headings
            and len(t) < 100
            and not t.endswith(TERMINAL_PUNCT)
            and body_size > 0
            and b.median_size() > body_size * 1.15
        ):
            b.kind = "SectionHeader"
        else:
            b.kind = "Text"
