"""PyMuPDF engine: table columns the layout model fused or missed."""

from __future__ import annotations

import re
from collections import defaultdict


# A column edge that splits a phrase leaves a word-space gap between the two cells' words; a real
# column gap is wider. Calibrated on the reviewed tables: split phrases 0.22–0.36 word
# heights (Mood|Type, Experiment|with, Sampling|rate), the tightest real columns 0.72–0.88.
SPLIT_GAP = 0.5
_CONT_WORDS = {"and", "or", "of", "the", "in", "for", "with", "to", "a", "an", "on", "by", "at", "from", "per", "vs", "vs."}


def _overlaps(w, box):
    return min(w[3], box[2]) - max(w[1], box[0]) > 0 and min(w[4], box[3]) - max(w[2], box[1]) > 0


def _split_gap(a, b):
    """The smallest gap (in word heights) between a word of `a` and a word of `b` to its right on a
    shared line, or None when they share no line."""
    best = None
    for wa in a:
        h = wa[4] - wa[2]
        for wb in b:
            if h <= 0 or min(wa[4], wb[4]) - max(wa[2], wb[2]) < 0.5 * h or wb[1] < wa[3] - 0.5 * h:
                continue
            g = (wb[1] - wa[3]) / h
            best = g if best is None else min(best, g)
    return best


_DATA_RE = re.compile(r"\d[.,]\d|%|±|\d+\s*\[|\d\s+\(?\d")
_NUM_TOKEN = re.compile(r"^[(\[]?[-−+±]?\d")
_ENUMERATOR = re.compile(r"\(?(\d{1,2}|[a-zA-Z]|[ivx]{1,4})[.)]")


def _is_number(t):
    """A numeric token, not a list enumerator ('1.', '(a)', 'iv.')."""
    t = t.strip()
    return bool(_NUM_TOKEN.match(t)) and not _ENUMERATOR.fullmatch(t)


def split_fused_first_row(cells, placed, grid, stats):
    """Row 0 of the layout model sometimes holds the header line and the first data row
    (Psarra 2026 TA4 'Participant | Black/Black' above 'P01 | 844 ± 605 …'), or a
    two-line header ('Accuracy of replication -' set across the columns above '1 2 3',
    Suryadarma 2025 T-I). Split it at the gap after its first line when that line holds no
    numbers and either the rest holds data in at least half its cells or the first line is one
    phrase across the cells. Works on the cell boxes and word lists in place."""
    if not cells or not placed or not placed[0]:
        return
    row = [w for ws in placed[0] for w in ws]
    if len(row) < 3:
        return
    ordered = reading_order(row)
    first_cy = (ordered[0][2] + ordered[0][4]) / 2
    h = max(ordered[0][4] - ordered[0][2], 0.1)
    upper = [w for w in row if abs((w[2] + w[4]) / 2 - first_cy) <= 0.5 * h]
    lower = [w for w in row if w not in upper]
    if not lower or not upper or any(_NUM_TOKEN.match(w[5]) for w in upper):
        return
    # the clearly next line (a label centred between the two lines, like Suryadarma's
    # 'Algorithms', overlaps both and does not count)
    nxt = [w for w in lower if (w[2] + w[4]) / 2 > first_cy + 0.75 * h] or lower
    if min(w[2] for w in nxt) < max(w[4] for w in upper) - 0.3 * h:
        return  # the lines overlap: not two rows
    cut = (max(w[4] for w in upper) + min(w[2] for w in nxt)) / 2
    up_cells = [k for k, ws in enumerate(placed[0]) if any(w in upper for w in ws)]
    low_cells = [k for k, ws in enumerate(placed[0]) if any(w in lower for w in ws)]
    if len(up_cells) < 2 or not low_cells:
        return
    data = sum(1 for k in low_cells if _DATA_RE.search(" ".join(w[5] for w in placed[0][k] if w in lower)))
    words_up = sorted(upper, key=lambda w: w[1])
    phrase = all((b[1] - a[3]) / max(a[4] - a[2], 0.1) < SPLIT_GAP for a, b in zip(words_up, words_up[1:]))
    if phrase:
        # a spanning header has sub-headers under it: at least two cells of the lower part within
        # its width (Suryadarma '1 | 2 | 3'); a heading wrapped over two lines has one
        # (Stevenson 2018 p18 'Control environment/' over 'stimuli')
        x0, x1 = words_up[0][1], words_up[-1][3]
        under = {k for k, ws in enumerate(placed[0]) for w in ws if w in lower and x0 <= (w[1] + w[3]) / 2 <= x1}
        phrase = len(under) >= 2
    if not (2 * data >= len(low_cells) or phrase):
        return
    top = [[w for w in ws if w in upper] for ws in placed[0]]
    bottom = [[w for w in ws if w not in upper] for ws in placed[0]]
    top_boxes = [(c[0], c[1], c[2], cut) if c else None for c in cells[0]]
    bottom_boxes = [(c[0], cut, c[2], c[3]) if c else None for c in cells[0]]
    placed[0:1] = [top, bottom]
    cells[0:1] = [top_boxes, bottom_boxes]
    grid[0:1] = [[" ".join(w[5] for w in reading_order(ws)) for ws in top],
                 [" ".join(w[5] for w in reading_order(ws)) for ws in bottom]]
    stats["fused_first_row_split"] += 1


# A missing column boundary leaves a column-sized gap inside one layout column. The
# gap must be at least this many word heights, in at least MISSED_COL_MIN_ROWS rows and this
# share of the column's non-empty rows, at one x that no word in the column crosses.
MISSED_COL_GAP = 0.9
MISSED_COL_MIN_ROWS = 3
MISSED_COL_SHARE = 0.7


def split_missed_columns(cells, placed, grid, stats):
    """Split a layout column that holds two printed columns (Stevenson 2018 T15 stores
    the Control group's n and Pre mean (SD) together, '74 77.09 (42.15)'). Works in place."""
    k = 0
    while k < max((len(r) for r in placed), default=0):
        rows = [r for r in range(len(placed)) if k < len(placed[r]) and placed[r][k]]
        if len(rows) < MISSED_COL_MIN_ROWS:
            k += 1
            continue
        intervals = {}
        for r in rows:
            ws = reading_order(placed[r][k])
            spans = []
            for a, b in zip(ws, ws[1:]):
                h = max(a[4] - a[2], 0.1)
                same_line = abs((a[2] + a[4]) / 2 - (b[2] + b[4]) / 2) <= 0.5 * h
                if same_line and (b[1] - a[3]) / h >= MISSED_COL_GAP:
                    spans.append((a[3], b[1]))
            intervals[r] = spans
        # a column with data decides on its data rows: a group heading above ('Control
        # environment/stimuli') spans the columns and may cross the gap; a column without numbers
        # decides on every row, so running text that wraps differently never splits
        data = [r for r in rows if any(_is_number(w[5]) for w in placed[r][k])]
        judge = data if len(data) >= MISSED_COL_MIN_ROWS else rows
        candidates = sorted({(lo + hi) / 2 for r in judge for lo, hi in intervals[r]})
        best, best_n = None, 0
        for x in candidates:
            if any(w[1] < x < w[3] for r in judge for w in placed[r][k]):
                continue  # a word crosses x
            n = sum(1 for r in judge if any(lo <= x <= hi for lo, hi in intervals[r]))
            if n > best_n:
                best, best_n = x, n
        # a list's bullets or numbers are not a column of their own (Alkabbany 2021 '• • •',
        # Ferreira 2024 '1. 2. 3.' beside their items)
        if best is not None and all(set(w[5]) <= set("•◦▪▫‣∙·-–*") or _ENUMERATOR.fullmatch(w[5])
                                    for r in rows for w in placed[r][k] if (w[1] + w[3]) / 2 < best):
            best = None
        if best is None or best_n < MISSED_COL_MIN_ROWS or best_n < MISSED_COL_SHARE * len(judge):
            k += 1
            continue
        for r in range(len(placed)):
            if k >= len(placed[r]):
                continue
            left = [w for w in placed[r][k] if (w[1] + w[3]) / 2 < best]
            right = [w for w in placed[r][k] if (w[1] + w[3]) / 2 >= best]
            placed[r][k:k + 1] = [left, right]
            box = cells[r][k] if k < len(cells[r]) else None
            cells[r][k:k + 1] = [(box[0], box[1], best, box[3]), (best, box[1], box[2], box[3])] if box else [None, None]
            text = [" ".join(w[5] for w in reading_order(ws)) for ws in (left, right)]
            grid[r][k:k + 1] = text if (left or right) else [grid[r][k], ""]
        stats["missed_columns_split"] += 1
        k += 2


STUB_TABLE_MIN_WORDS = 5.0  # mean words per filled cell for a text table


def _lines(ws):
    """Words grouped into lines (reading_order's rule): [(top, bottom, [words])] top to bottom."""
    out = []
    for w in reading_order(ws):
        cy, h = (w[2] + w[4]) / 2, max(w[4] - w[2], 0.1)
        if out and abs(cy - (out[-1][0] + out[-1][1]) / 2) <= 0.5 * max(h, out[-1][1] - out[-1][0]):
            out[-1] = (min(out[-1][0], w[2]), max(out[-1][1], w[4]), out[-1][2] + [w])
        else:
            out.append((w[2], w[4], [w]))
    return out


def _partition(lines, entries, pitch):
    """Consecutive groups of a column's lines, one per first-column entry (top, bottom, centre),
    either centred on each entry or top-aligned with it; None when neither fits."""
    for mode in ("centred", "top"):
        groups, i, ok = [], 0, True
        for e, (etop, ebot, ec) in enumerate(entries):
            nxt = entries[e + 1] if e + 1 < len(entries) else None
            grp = []
            if i < len(lines) and (nxt is None or abs((lines[i][0] + lines[i][1]) / 2 - ec) <= abs((lines[i][0] + lines[i][1]) / 2 - nxt[2])
                                   or (mode == "top" and lines[i][0] < nxt[0] - 0.5 * pitch)):
                if nxt is None:
                    grp, i = lines[i:], len(lines)
                elif mode == "centred":
                    target = 2 * ec - lines[i][0]
                    j = min(range(i, len(lines)), key=lambda j: abs(lines[j][1] - target))
                    grp, i = lines[i:j + 1], j + 1
                else:
                    j = i
                    while j < len(lines) and lines[j][0] < nxt[0] - 0.5 * pitch:
                        j += 1
                    grp, i = lines[i:j], j
            if grp:
                gtop, gbot = grp[0][0], grp[-1][1]
                fits = abs((gtop + gbot) / 2 - ec) <= 0.75 * pitch if mode == "centred" else abs(gtop - etop) <= 0.75 * pitch
                ok = ok and fits
            groups.append(grp)
        if ok and i >= len(lines):
            return groups
    return None


def reanchor_rows_on_stub(cells, placed, grid, stats):
    """Rows of a text table re-cut at its first-column entries (Ansari 2026 T1, a related-
    work table whose long 'Relevance' cells, set solid and centred on their rows, the layout
    model's row edges cut mid-sentence, and whose first layout row holds two model names).
    Applies only when the table is text (at least STUB_TABLE_MIN_WORDS words per filled cell),
    has at least 3 first-column entries, and some cell starts lower-case under a cell that
    stopped mid-sentence. First-column lines form entries where the gap between lines exceeds 1.5
    line pitches; every other column's lines are cut into consecutive groups centred on the
    entries (or top-aligned with them). When a column fits neither, nothing changes."""
    n = len(placed)
    if n < 3:
        return
    filled = [ws for row in placed for ws in row if ws]
    if not filled or sum(map(len, filled)) / len(filled) < STUB_TABLE_MIN_WORDS:
        return

    def cut_sentence(r, k):
        above, here = reading_order(placed[r - 1][k]), reading_order(placed[r][k])
        return (above and here and here[0][5][:1].islower()
                and not re.search(r"[.!?;:)\]]$", above[-1][5]))

    if not any(cut_sentence(r, k) for r in range(1, n) for k in range(1, min(len(placed[r]), len(placed[r - 1])))):
        return
    ncol = max(len(row) for row in placed)
    col_lines = [_lines([w for row in placed if k < len(row) for w in row[k]]) for k in range(ncol)]
    stub = col_lines[0]
    if len(stub) < 3:
        return
    pitches = sorted(b[0] - a[0] for a, b in zip(stub, stub[1:]))
    body_pitches = sorted(b[0] - a[0] for ls in col_lines[1:] for a, b in zip(ls, ls[1:]))
    pitch = body_pitches[len(body_pitches) // 2] if body_pitches else pitches[0]
    entries = []
    for ln in stub:
        if entries and ln[0] - entries[-1][1] <= 0.6 * pitch:
            entries[-1] = (entries[-1][0], ln[1])
        else:
            entries.append((ln[0], ln[1]))
    # never fewer entries than the layout model's rows with a first-column entry: rows set
    # closer than a line pitch would merge (Yupanqui 2026 p11)
    if len(entries) < 3 or len(entries) < sum(1 for row in placed if row and row[0]):
        stats["stub_reanchor_skipped"] += 1
        return
    entries = [(t, b, (t + b) / 2) for t, b in entries]
    parts = [_partition(ls, entries, pitch) for ls in col_lines]
    if any(p is None for p in parts):
        stats["stub_reanchor_no_fit"] += 1
        return
    bands = [[[w for ln in parts[k][e] for w in ln[2]] for k in range(ncol)] for e in range(len(entries))]
    xs = []
    for k in range(ncol):
        box = next((row[k] for row in cells if k < len(row) and row[k]), None)
        xs.append((box[0], box[2]) if box else None)
    top = min(c[1] for row in cells for c in row if c)
    bottom = max(c[3] for row in cells for c in row if c)
    edges = [top] + [(entries[e][1] + entries[e + 1][0]) / 2 for e in range(len(entries) - 1)] + [bottom]
    cells[:] = [[(x[0], edges[e], x[1], edges[e + 1]) if x else None for x in xs] for e in range(len(entries))]
    placed[:] = bands
    grid[:] = [[" ".join(w[5] for w in reading_order(ws)) for ws in row] for row in bands]
    stats["rows_reanchored_on_stub"] += 1


def reading_order(words):
    """Words (line_key, x0, y0, x1, y1, text) of one cell in reading order.

    Poppler's own text lines (the line key) are kept, because poppler builds them from the font's
    metrics and so keeps subscripts, superscripts and tall math glyphs ('𝑅₂ Marginal', '∗ 𝑝 <',
    '√') on their line, where word-box geometry cannot. A key whose words sit on clearly separate
    lines (centres more than half a height apart) is split. The lines are then ordered by their
    centres, top to bottom (poppler numbers blocks in its own order: Yupanqui 2026 p9 puts
    '(workstation GPU)', y 218, before 'Quadro', y 205), lines sharing a visual line (centres
    within half a height) are merged, and each line reads left to right. Kaduk 2023 sets its
    12.8 pt word boxes on lines 10 pt apart: two poppler lines, kept apart."""
    groups = defaultdict(list)
    for w in words:
        groups[w[0]].append(w)
    lines = []  # (centre, height, [words])
    for ws in groups.values():
        ws = sorted(ws, key=lambda w: (w[2] + w[4]) / 2)
        hs = sorted(max(w[4] - w[2], 0.1) for w in ws)
        h = hs[len(hs) // 2]
        cur = [ws[0]]
        for w in ws[1:]:
            if (w[2] + w[4]) / 2 - (cur[-1][2] + cur[-1][4]) / 2 > 0.5 * h:
                lines.append(cur)
                cur = [w]
            else:
                cur.append(w)
        lines.append(cur)

    def centre(ln):
        cs = sorted((w[2] + w[4]) / 2 for w in ln)
        return cs[len(cs) // 2]

    def height(ln):
        hs = sorted(max(w[4] - w[2], 0.1) for w in ln)
        return hs[len(hs) // 2]

    lines.sort(key=centre)
    merged = []
    for ln in lines:
        if merged and centre(ln) - centre(merged[-1]) <= 0.5 * max(height(ln), height(merged[-1])):
            merged[-1] = merged[-1] + ln
        else:
            merged.append(ln)
    return [w for ln in merged for w in sorted(ln, key=lambda w: w[1])]
