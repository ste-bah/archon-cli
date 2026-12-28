"""PyMuPDF engine: cells from words, header rows and reading order."""

from __future__ import annotations

import re

from .model import RawBlock
from .table_columns import (
    _is_number, _overlaps, reading_order, reanchor_rows_on_stub, split_fused_first_row, split_missed_columns,
)
from .table_rows import adopt_orphan_headers, continuation_words, drop_empty, merge_header_wraps, merge_wrapped_rows


def cells_from_words(cells, fallback, words, stats, turn=None, spans=None):
    """A table's grid filled with poppler's words (hybrid engine): each word goes to the cell box
    holding its centre (half-open, so a border word lands in one cell), in poppler's line order
    then left to right (upright order for a turned table). A cell with no word centre keeps
    pymupdf4llm's text only when no poppler word overlaps it at all: a word crossing into it
    already sits in its neighbour. A table without a cell matrix keeps pymupdf4llm's grid.
    Then: a phrase split by a column edge rejoins in its first cell (the span is recorded
    in `spans` as {(row, col): n}), wrapped rows merge into the row they continue, and empty
    columns and rows go. Each repair is counted."""
    if not cells:
        stats["tables_without_cells"] += 1
        return fallback
    if turn is not None:  # measure everything in the upright frame
        import pymupdf  # noqa: PLC0415
        def up(r):
            q = pymupdf.Rect(r[0], r[1], r[2], r[3]) * turn
            return (q.x0, q.y0, q.x1, q.y1)
        words = [(w[0],) + up(w[1:5]) + (w[5],) for w in words]
        cells = [[up(c) if c else None for c in (row or [])] for row in cells]
    grid, placed = [], []
    for r, row in enumerate(cells):
        out, ws_row = [], []
        for k, box in enumerate(row or []):
            if box is None:
                out.append("")
                ws_row.append([])
                continue
            x0, y0, x1, y1 = box
            inside = reading_order([w for w in words if x0 <= (w[1] + w[3]) / 2 < x1 and y0 <= (w[2] + w[4]) / 2 < y1])
            text = " ".join(w[5] for w in inside)
            if not text:
                fb = fallback[r][k] if r < len(fallback) and k < len(fallback[r]) else ""
                if fb and any(_overlaps(w, box) for w in words):
                    stats["fallback_suppressed"] += 1
                elif fb:
                    stats["cells_from_extract"] += 1
                    text = fb
            out.append(text)
            ws_row.append(inside)
        grid.append(out)
        placed.append(ws_row)
    cells = [list(r) if r else [] for r in cells]
    split_fused_first_row(cells, placed, grid, stats)
    split_missed_columns(cells, placed, grid, stats)
    reanchor_rows_on_stub(cells, placed, grid, stats)
    # phrases split by a column edge: the words of the next cell that continue the phrase (each a
    # word space from the one before) move into this cell; when the whole next cell moves, this
    # cell spans it. Cells that gained or lost words are re-read in geometric order.
    found_spans = {}
    for r, row in enumerate(grid):
        touched = set()
        # the layout model's phantom columns: cells empty before any word moved
        phantom = [not placed[r][c] and not row[c].strip() for c in range(len(row))]
        k = 0
        last = 0  # the last cell the chain from k absorbed: phantom columns count from there
        while k < len(row) - 1:
            if not placed[r][k]:
                k += 1
                last = k
                continue
            # the next cell with words, past cells with no words and no text (the layout model
            # draws empty columns inside a label: Suryadarma 2025 T-I 'Support Vector | · |
            # Machine (SVM)'); a cell holding fallback text stops the search
            j = k + 1
            while j < len(row) and not placed[r][j] and not row[j].strip():
                j += 1
            if j >= len(row) or not placed[r][j]:
                k = last = j
                continue
            moved = continuation_words(placed[r][k], placed[r][j])
            # across empty cells, only a word that overhangs into them continues the phrase: a
            # separate header set one space away sits wholly inside its own cell, a split one
            # starts in the phantom column before its cell (Suryadarma 'Machine' at x 122, its
            # cell from 128). A header wider than its cell overhangs too and is still joined.
            if moved and any(phantom[last + 1:j]):
                # across phantom columns the whole line of the next cell must move (never split a
                # line mid-way: Akgül 2024 '… ethnicity pair | results.'), and its first word
                # must overhang into the phantom column before its cell
                line = [w for w in placed[r][j] if min(w[4], moved[0][4]) - max(w[2], moved[0][2]) > 0.5 * (moved[0][4] - moved[0][2])]
                overhangs = cells[r][j] is not None and moved[0][1] < cells[r][j][0] - 0.5
                # or the target column holds text in no other row: a real column has data under it
                # (Yakobi 'EF' over its X marks), a phantom one only this fragment (Suryadarma '(KNN)')
                alone = not any(placed[r2][j] or (j < len(grid[r2]) and grid[r2][j].strip())
                                for r2 in range(len(placed)) if r2 != r and j < len(placed[r2]))
                if len(line) != len(moved) or not (overhangs or alone):
                    moved = []
            if not moved:
                k = last = j
                continue
            placed[r][k] = placed[r][k] + moved
            placed[r][j] = [w for w in placed[r][j] if w not in moved]
            touched.update((k, j))
            stats["split_phrases_joined"] += 1
            if any(phantom[last + 1:j]):
                stats["split_phrases_joined_across_empty"] += 1
            if placed[r][j]:
                k = last = j  # the rest of that cell is its own text
                continue
            row[j] = ""  # all its words moved: an empty cell the search may pass
            last = j
            found_spans[(r, k)] = j - k + 1  # this cell now spans up to j; look further right
        for j in touched:
            row[j] = " ".join(w[5] for w in reading_order(placed[r][j]))
    mark_header_row_gaps(grid, placed, found_spans)
    before_merge = [list(r) for r in grid]
    grid = merge_wrapped_rows(grid, stats) if not found_spans else _merge_keep_spans(grid, found_spans, stats)
    grid = merge_header_wraps(grid, stats, found_spans)
    if len(grid) < 2 <= len(before_merge):
        # never merge a table away: its words are already out of the prose (Roy 2023 p4)
        grid = before_merge
        stats["merges_undone_would_empty"] += 1
    grid = adopt_orphan_headers(grid, stats)
    grid, found_spans = drop_empty(grid, found_spans if isinstance(found_spans, dict) else {})
    if spans is not None:
        spans.update(found_spans)
    return grid


HEADER_ROW_GAP = 0.45  # of the upper row's word height (measured below)


def mark_header_row_gaps(grid, placed, found_spans):
    """A single header label over a row of three or more sub-headers, set a clear gap above them, is a
    group label, not a wrapped line (Turčáni 2024 p17 'P1' 6 pt, 0.62 of its height, over
    'bottom | mid | top'; Mrazek 2013 'Indirect' 0.6 pt, 0.05, over 'effect' wraps). The gap alone does
    not tell them apart: wrapped header rows of several labels sit 0.4-0.9 of a height apart in other
    tables (Fisher 2025 'Total sample' over '(N = 150)' 0.67, Stevenson 2018's author names 0.55).
    The label gets a span of one, which keeps `merge_header_wraps` from merging it and goes in
    `drop_empty`. Header rows only: above the first row with a number."""
    first_data = next((i for i, row in enumerate(grid) if any(_is_number(c) for c in row if c.strip())), None)
    if first_data is None:
        return
    for r in range(min(first_data, len(grid), len(placed)) - 1):
        filled_up = [k for k, c in enumerate(grid[r]) if c.strip()]
        if len(filled_up) != 1 or sum(1 for c in grid[r + 1] if c.strip()) < 3:
            continue
        up = [w for ws in placed[r] for w in ws]
        low = [w for ws in placed[r + 1] for w in ws]
        if not up or not low:
            continue
        heights = sorted(w[4] - w[2] for w in up)
        h = heights[len(heights) // 2]
        if h > 0 and min(w[2] for w in low) - max(w[4] for w in up) > HEADER_ROW_GAP * h:
            for k, c in enumerate(grid[r]):
                if c.strip():
                    found_spans.setdefault((r, k), 1)


def _merge_keep_spans(grid, found_spans, stats):
    """merge_wrapped_rows, keeping span row indices in step (spans sit in header rows)."""
    merged = merge_wrapped_rows(grid, stats)
    if len(merged) == len(grid):
        return merged
    # re-find each span's row by its text (rows only merge downward into the row above)
    moved = {}
    for (r, k), n in found_spans.items():
        text = grid[r][k]
        for i, row in enumerate(merged):
            if k < len(row) and text and row[k].startswith(text):
                moved[(i, k)] = n
                break
    found_spans.clear()
    found_spans.update(moved)
    return merged


def upright_order(words, turn):
    """Words (line_key, x0, y0, x1, y1, text) in reading order of the turned frame: centres through
    `turn`, grouped into lines 3 pt apart, then left to right."""
    import pymupdf  # noqa: PLC0415
    pts = []
    for w in words:
        c = pymupdf.Point((w[1] + w[3]) / 2, (w[2] + w[4]) / 2)
        if turn is not None:
            c = c * turn
        pts.append((c.y, c.x, w))
    pts.sort(key=lambda t: t[0])
    lines, last = [], None
    for y, x, w in pts:
        if last is None or y - last > 3.0:
            lines.append([])
        lines[-1].append((x, w))
        last = y
    return [w for line in lines for _, w in sorted(line, key=lambda t: t[0])]


NOTE_MARKS = set("*∗⁎＊†‡§¶#")


def attach_marker_blocks(page_blocks, stats):
    """A block that is only note markers ("***", "†") and sits on the first line of the block just
    to its right joins that line (Zhu 2025 p13 prints "*** p < 0.001, * p < 0.05" and
    poppler puts "***" in a block of its own, which the paragraph layer drops for having no
    letters). Returns the page's blocks without the joined ones."""
    keep = []
    for b in page_blocks:
        words = [w for _, ws in b.lines for w in ws]
        if b.kind != "Table" and words and len(words) <= 3 and all(set(w) <= NOTE_MARKS for w in words):
            h = max(b.y1 - b.y0, 0.1)
            target = None
            for t in page_blocks:
                if t is b or t.kind == "Table" or not t.lines:
                    continue
                k0 = t.lines[0][0]
                lx0, ly0, lx1, ly1 = t.line_boxes.get(k0, [t.x0, t.y0, t.x1, t.y1])
                if min(ly1, b.y1) - max(ly0, b.y0) >= 0.5 * min(h, ly1 - ly0) and -1.0 <= lx0 - b.x1 <= 12.0:
                    target = t
                    break
            if target is not None:
                k0 = target.lines[0][0]
                target.lines[0] = (k0, words + target.lines[0][1])
                target.line_boxes[k0][0] = min(target.line_boxes[k0][0], b.x0)
                target.x0 = min(target.x0, b.x0)
                target.sizes = list(b.sizes) + target.sizes
                target.line_sizes.setdefault(k0, [])[:0] = list(b.sizes)
                stats["marker_blocks_attached"] += 1
                continue
        keep.append(b)
    return keep


def words_to_blocks(p0, words):
    """Prose blocks from a region's words (line_key = (par, block, line), x0, y0, x1, y1, text), one
    per poppler block, words in poppler's line order: what the tsv engine would have made of them."""
    blocks = {}
    for key, x0, y0, x1, y1, text in sorted(words, key=lambda w: (w[0], w[1])):
        b = blocks.setdefault(key[:2], RawBlock(p0))
        b.add_word(text, x0, y0, x1, y1, y1 - y0, key[2])
    return sorted(blocks.values(), key=lambda b: (b.y0, b.x0))


# an author-year reference entry: the last author's surname and initials (or 'et al.'), the year in
# parentheses, a stop and the title ('… & Ben-Shakhar, G. (2003). Dissociations', '… Guinet, E., et al. (2011). A
# visual', Frontiers' '… and Franconeri, S. L. (2007). How many'). A table of studies cites without the stop
# and the title ('Ueberholz, R. Y., & Fiocco, A. J. (2022) | Yes | Yes', Roy 2025).
_AUTHOR_YEAR_ENTRY_RE = re.compile(r"\b[A-ZÀ-Þ][\w'’\-]+,\s+(?:[A-ZÀ-Þ]\.\s?-?){1,3}(?:,?\s+et\s+al\.)?\s*"
                                   r"\((?:19|20)\d\d[a-z]?\)\.\s+[\w“\"‘'(\[]")
REGION_ENTRY_MAX_CHARS = 600


def reads_as_entries(words):
    """A layout table whose words, in poppler's order, read as author-year reference entries: one
    entry or more, and at most 600 characters per entry. The layout model reads pieces of a reference list as
    tables (Lancry-Dayan 2018 p12: the Gronau entry cut into two columns at 'Gronau | , N.'; Chaves 2020
    pp. 11-12; Legault 2013 p6, a page of four reference columns); the numbered lists are caught on the grid
    before (`reference_list_grid`), the author-year ones only here, where the words are whole."""
    text = " ".join(w[5] for w in sorted(words, key=lambda w: (w[0], w[1])))
    n = len(_AUTHOR_YEAR_ENTRY_RE.findall(text))
    return n >= 1 and len(text) <= REGION_ENTRY_MAX_CHARS * n


def return_region_words(page_blocks, p0, words, stats, why):
    """A table region's words were routed out of the prose: put them back, block by block, each before the
    first block of the page that starts below its top and overlaps it horizontally."""
    for wb in words_to_blocks(p0, words):
        stats[why] += 1
        at = next((i for i, b in enumerate(page_blocks)
                   if b.y0 >= wb.y0 and min(b.x1, wb.x1) > max(b.x0, wb.x0)), len(page_blocks))
        page_blocks.insert(at, wb)
