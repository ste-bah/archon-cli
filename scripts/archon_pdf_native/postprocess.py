"""Shared post-processing: running heads, captions and two-column order."""

from __future__ import annotations

import re
from bisect import bisect_left, bisect_right
from collections import defaultdict

from .common import CAPTION_RE, PAGE_NUM_RE, _visual_lines


def doc_body_size(blocks):
    """Text-length-weighted median glyph size across the document = body size."""
    weighted = []
    for b in blocks:
        if b.kind in ("Table", "Equation"):
            continue
        n = max(1, b.word_count())
        weighted.append((b.median_size(), n))
    if not weighted:
        return 0.0
    total = sum(n for _s, n in weighted)
    acc = 0
    for s, n in sorted(weighted):
        acc += n
        if acc * 2 >= total:
            return s
    return weighted[-1][0]


def strip_running_heads(blocks, page_dims, min_pages=3, stats=None):
    """Drop running decorations; keep bare page numbers (Rust locator capture).

    Two rules make a text a candidate, both requiring the same digit-masked text on
    >= min_pages DISTINCT pages:
      - band rule: any text in the top-6% / bottom-8% band (classic running head)
      - repeat rule: any >= 3-word block ANYWHERE on the page (rotated margin
        watermarks — e.g. "Downloaded by [library] at <time>" — sit mid-page)
    A block of a band text goes when it stands in the band as a head does (`_heads_in_band`). Outside the band the
    masked text alone takes nothing: a head '3.2' has the form of every section number, table value and equation
    number of the document, and a head that names the section has the words of its heading.
    And a third rule for what the band does not reach: a line on the edge of the page's text, at the same
    height on several pages, its page number set aside (`_running_edge_heads`). `stats`: counted there.
    """
    def in_band(b):
        w_h = page_dims.get(b.page)
        if not w_h:
            return False
        _w, h = w_h
        return b.y0 < h * 0.06 or b.y1 > h * 0.92

    norm = lambda t: re.sub(r"\d+", "#", t.strip().lower())  # noqa: E731
    band_pages = defaultdict(set)
    repeat_pages = defaultdict(set)
    for b in blocks:
        if b.kind == "Table":
            continue  # every Table block reads "[table]": a page-filling table is not a running head
        # the words as poppler set them, a script with its space: Springer's '1 3' mark, which reads
        # '13' once its superscript joins, is still a running decoration and not a page's number
        t = b.spaced_text().strip()
        if PAGE_NUM_RE.match(t):
            continue
        if in_band(b):
            band_pages[norm(t)].add(b.page)
        if b.word_count() >= 3:
            repeat_pages[norm(t)].add(b.page)
    confirmed = {t for t, pages in band_pages.items() if len(pages) >= min_pages}
    # The repeat rule (mid-page watermarks) needs the text on at least half the document's pages:
    # with digits masked, data rows ("N = 10; healthy adults; 21–35 years") recur on a
    # few pages and were deleted — 34,617 words of tables and outcome lines corpus-wide.
    repeat_min = max(min_pages, (len(page_dims) + 1) // 2)
    confirmed |= {t for t, pages in repeat_pages.items() if len(pages) >= repeat_min}
    candidates = defaultdict(list)
    for b in blocks:
        t = b.spaced_text().strip()
        if b.kind != "Table" and not PAGE_NUM_RE.match(t) and norm(t) in confirmed:
            candidates[norm(t)].append(b)
    heads = {t for t, pages in band_pages.items() if len(pages) >= min_pages}
    gone = {i for t in heads for i in _heads_in_band([b for b in candidates[t] if in_band(b)], page_dims, min_pages)}
    gone |= _furniture_by_place(candidates, heads, gone, page_dims, min_pages, repeat_min)
    edge = _running_edge_heads([b for b in blocks if id(b) not in gone], min_pages)
    if stats is not None and edge:
        stats["running_heads_at_page_edge"] += len(edge)
    return [b for b in blocks if id(b) not in gone and id(b) not in edge]


RUNNING_EDGE_TOL = 2.0   # pt: a running head is printed at the same height on every page that carries it
TURNED_MARGIN = 0.08     # share of the page's width: where the head or foot of a page set across stands, turned


def _heads_in_band(blocks, page_dims, min_pages):
    """The ids of the heads and feet among `blocks`, the blocks in the band with one masked text. A body line that
    reaches into the band can have that form too ('This code is used in section 82.', a row of numbers, a date): it
    stays when neither its place nor its words are those of the others. A head has one of the two on `min_pages`
    pages: the same height, from the top or from the foot of the page (pages of two sizes), or the same text, each
    number the same or going with the pages (a paper's first page can have its head lower)."""
    def heights(b):
        return b.y0, page_dims.get(b.page, (612.0, 792.0))[1] - b.y1

    def level(at, y):
        pages = set()
        for i in range(bisect_left(at, (y - RUNNING_EDGE_TOL, -1)), len(at)):
            if at[i][0] > y + RUNNING_EDGE_TOL or len(pages) >= min_pages:
                break
            pages.add(at[i][1])
        return len(pages) >= min_pages

    def same_text(b):
        own = numbers_of[id(b)]
        return len({page for page, ns in numbers
                    if all(m == n or m - b.page == n - page for m, n in zip(own, ns))}) >= min_pages

    numbers_of = {id(b): [int(n) for n in re.findall(r"\d+", b.spaced_text())] for b in blocks}
    numbers = [(b.page, numbers_of[id(b)]) for b in blocks]
    edges = [sorted((heights(b)[k], b.page) for b in blocks) for k in (0, 1)]
    return {id(b) for b in blocks if any(map(level, edges, heights(b))) or same_text(b)}


def _furniture_by_place(candidates, heads, gone, page_dims, min_pages, half):
    """The ids of the running decorations outside the band. `candidates`: {masked text: its blocks}; `heads`: the masked
    texts the band confirmed, whose blocks in the band are `gone`. A block goes when

    - the same text stands at its height (RUNNING_EDGE_TOL) on `half` of the document's pages (a stamp, a slide's
      sidebar), or on `min_pages` pages in the band, whose rim its line crosses on some pages. The same text: each
      number is the same, or goes with the pages ('Page 8 of 15' on p8, 'Page 9 of 15' on p9), so that a table's
      row with other values is another text;
    - it is a text of the band, turned, in the side margin: the page is set across and its head with it; or
    - it stands at its height on two pages, on the line of a decoration found by its height: the title on a short
      paper's right pages, beside the name of the proceedings that every page has."""
    found, lines = set(), defaultdict(list)
    numbers = {id(b): [int(n) for n in re.findall(r"\d+", b.spaced_text())] for bs in candidates.values() for b in bs}

    def same(a, b):
        return all(m == n or m - a.page == n - b.page for m, n in zip(numbers[id(a)], numbers[id(b)]))

    def turned_head(b):
        w = page_dims[b.page][0] if b.page in page_dims else 612.0
        return (b.y1 - b.y0 > b.x1 - b.x0 and (b.x0 < w * TURNED_MARGIN or b.x1 > w * (1 - TURNED_MARGIN))
                and sum(c.isalpha() for c in b.spaced_text()) >= 4)

    ranks = {}
    for key, blocks in candidates.items():
        blocks.sort(key=lambda b: b.y0)
        tops = [b.y0 for b in blocks]
        for b in blocks:
            if id(b) in gone:
                continue
            near = slice(bisect_left(tops, b.y0 - RUNNING_EDGE_TOL), bisect_right(tops, b.y0 + RUNNING_EDGE_TOL))
            level = [o for o in blocks[near] if same(b, o)]
            ranks[id(b)] = len({o.page for o in level})
            if ranks[id(b)] >= half or len({o.page for o in level if id(o) in gone}) >= min_pages:
                found.add(id(b))
                lines[b.page].append(b)
            elif key in heads and turned_head(b):
                found.add(id(b))
    for blocks in candidates.values():
        found.update(id(b) for b in blocks if ranks.get(id(b), 0) >= 2 and any(
            min(o.y1, b.y1) - max(o.y0, b.y0) >= 0.5 * min(o.y1 - o.y0, b.y1 - b.y0)
            for o in lines[b.page] if o.x1 - o.x0 > o.y1 - o.y0))
    return found


_RUNNING_FOLIO_RE = re.compile(r"^(\d{1,4})\s+(\S.*)$|^(.*\S)\s+(\d{1,4})$")


def _running_edge_heads(blocks, min_pages=3):
    """The running heads and feet the band of `strip_running_heads` does not reach, set at the edge of the
    page's text rather than of its paper (LNCS's head at 94 pt of a 792-pt page, Chen 2026, where the page number joined
    to the names made '2 C.-S. Chen and G. A. Brat' a heading on 9 pages; SAGE's at 46 pt of 648, Peng 2024; Wiley's at
    48.4 pt of 794, Cerrillo-Urbina 2015). A block is on the page's edge when it is its first line of text (no block of
    the page wholly above it, page numbers aside) or its last. Its key is its text with a page number beside it set
    aside: a leading or trailing number in the block, or a bare number block on the same line. The rest is compared
    as printed, its digits too: a running head differs from page to page only by its page number, while a table's row
    repeated at the foot of three pages ('N = 10; healthy adults; 21 to 35 years') differs by its values.
    A key of two words or more is a running head when it stands on the edge, at the same height
    (RUNNING_EDGE_TOL), on `min_pages` pages, or on two pages whose page numbers go with the pages (the number less the
    page's index the same: a short paper's alternating heads, '350 Nghia Duong-Trung et al.' on p2, '352 …' on p4).
    Every block of that key at that height goes, on whichever page, with a separator on its line ('•'); a bare page
    number stays (Rust's locator reads it). Only a block of one printed line is a running head: not a turned stamp, a
    paragraph, a caption ('Table 2 (continued)') or a table. Returns the ids of the blocks to drop."""
    by_page = defaultdict(list)
    for b in blocks:
        if b.lines:                              # a block without words has no place on the page
            by_page[b.page].append(b)
    cands = []                                   # (key, block, folio, top edge, bottom edge)
    for page, bs in by_page.items():
        numbers = [b for b in bs if PAGE_NUM_RE.match(b.spaced_text().strip())]
        rest = [b for b in bs if not PAGE_NUM_RE.match(b.spaced_text().strip())]
        for b in rest:
            t = " ".join(b.spaced_text().split())
            # a running head is one printed line: not a turned stamp ('Author Manuscript' up a PMC page's margin), not
            # a paragraph, a caption ('Table 2 (continued)') or a table
            if (b.kind == "Table" or not t or CAPTION_RE.match(t) or b.x1 - b.x0 <= b.y1 - b.y0
                    or len(_visual_lines(b.line_geoms())) > 1):
                continue
            m = _RUNNING_FOLIO_RE.match(t)
            folio = int(m.group(1) or m.group(4)) if m else None
            text = (m.group(2) or m.group(3)) if m else t
            if folio is None:
                beside = [n for n in numbers
                          if min(n.y1, b.y1) - max(n.y0, b.y0) >= 0.5 * min(n.y1 - n.y0, b.y1 - b.y0)]
                folio = int(beside[0].spaced_text().strip()) if len(beside) == 1 else None
            key = text.lower()
            if sum(1 for w in key.split() if re.search(r"[^\W\d_]", w)) < 2:
                continue
            top = not any(o is not b and o.y1 <= b.y0 + 0.5 for o in rest)
            bottom = not any(o is not b and o.y0 >= b.y1 - 0.5 for o in rest)
            cands.append((key, b, folio, top, bottom))
    drop = set()
    for side in ("top", "bottom"):
        groups = defaultdict(list)
        for key, b, folio, top, bottom in cands:
            groups[key].append((b.y0 if side == "top" else b.y1, b, folio, top if side == "top" else bottom))
        for entries in groups.values():
            for y, seed, _f, on_edge in entries:
                if not on_edge or id(seed) in drop:
                    continue
                at = [e for e in entries if abs(e[0] - y) <= RUNNING_EDGE_TOL]
                edge = [e for e in at if e[3]]
                pages = {e[1].page for e in edge}
                offsets = {e[2] - e[1].page for e in edge if e[2] is not None}
                with_folio = {e[1].page for e in edge if e[2] is not None}
                if len(pages) >= min_pages or (len(with_folio) >= 2 and len(offsets) == 1):
                    drop.update(id(e[1]) for e in at)
    # a separator printed on a dropped head's line goes with it ('1:2 • Y. Lei et al.', ACM)
    heads = [b for bs in by_page.values() for b in bs if id(b) in drop]
    for b in heads:
        for o in by_page[b.page]:
            if (id(o) not in drop and not re.search(r"[^\W_]", o.spaced_text())
                    and min(o.y1, b.y1) - max(o.y0, b.y0) >= 0.5 * min(o.y1 - o.y0, b.y1 - b.y0)):
                drop.add(id(o))
    return drop


COLUMN_FRACTIONS = (0.5, 0.45, 0.55, 0.4, 0.6, 0.35, 0.65)   # trial gutters, as shares of the page's width
COLUMN_MIDDLE_REACH = 0.03   # the middle's trial line is first put in the gutter's clear part this near the middle


def _words_of(b):
    """A block's words for `column_gutter` (at least 1: a table's or an empty block's box still crosses)."""
    n = b.word_count() if hasattr(b, "word_count") else len(b.text().split())
    return max(1, n)


def column_gutter(blocks, lo, hi, centre):
    """The x between `lo` and `hi` where a two-column page's gutter is clearest: where the fewest words
    cross (the words of the blocks whose boxes the line runs through); of the stretches at that count, the widest (then
    the one nearest `centre`), at its middle. None when lo >= hi."""
    if hi - lo <= 1e-6:
        return None
    cuts = sorted({lo, hi} | {v for b in blocks for v in (b.x0, b.x1) if lo < v < hi})
    stretches = []   # (crossing words, x0, x1) of each stretch between two block edges
    for a, z in zip(cuts, cuts[1:]):
        if z - a <= 1e-6:
            continue
        mid = (a + z) / 2
        n = sum(_words_of(b) for b in blocks if b.x0 < mid < b.x1)
        if stretches and stretches[-1][0] == n and abs(stretches[-1][2] - a) <= 1e-6:
            stretches[-1] = (n, stretches[-1][1], z)
        else:
            stretches.append((n, a, z))
    fewest = min(n for n, _a, _z in stretches)
    _n, a, z = max((t for t in stretches if t[0] == fewest),
                   key=lambda t: (round(t[2] - t[1], 3), -abs((t[1] + t[2]) / 2 - centre)))
    return (a + z) / 2


def order_two_column(page_blocks, page_w):
    """Conservative 2-column reorder. Returns the input list unchanged unless the page has a high-confidence gutter
    AND geometric order differs from input. A trial line is a gutter when three blocks or more lie wholly on each
    side of it and at most a fifth of the blocks cross it; a block crossing it is full-width and divides the page into
    vertical segments, each read left column then right column. The first trial line is the middle's, put in the
    clear part of the gutter within COLUMN_MIDDLE_REACH of the page's middle (`column_gutter`); then the fixed
    fractions. Akgül 2026 p4's gutter runs from x 299 to 313 of 595; the fraction 0.50 (x 297.6) ran
    1.4 pt into the left column's text, and 0.45, which runs through it, passed the test because a display formula's
    pieces made the page 59 blocks: every left-column paragraph became a divider, and the page was read band by band.
    Bare numbers are column-neutral only outside the columns' text or across the gutter: a folio, above or below all
    of the text or centred under it, re-attaches at its y-position after the columns are ordered. A bare number among
    the text is a block of its column (Noman 2018 p5's superscript '2' of its formulas, the '4' poppler
    reads over Sugano 2013 p4's '≜', a figure's axis ticks), never a divider that cuts the page into bands."""
    if len(page_blocks) < 6:
        return page_blocks
    bare = [b for b in page_blocks if PAGE_NUM_RE.match(b.text().strip())]
    body = [b for b in page_blocks if id(b) not in {id(n) for n in bare}]
    if len(body) < 6:
        return page_blocks
    middle = column_gutter(body, page_w * (0.5 - COLUMN_MIDDLE_REACH), page_w * (0.5 + COLUMN_MIDDLE_REACH), page_w / 2)
    for s in [middle] + [page_w * f for f in COLUMN_FRACTIONS]:
        if s is None:
            continue
        left = [b for b in body if b.x1 <= s]
        right = [b for b in body if b.x0 >= s]
        span = [b for b in body if b.x0 < s < b.x1]
        if len(left) >= 3 and len(right) >= 3 and len(span) <= max(1, len(body) // 5):
            break
    else:
        return page_blocks
    top, bottom = min(b.y0 for b in body), max(b.y1 for b in body)
    neutral = []
    for b in bare:
        mid = (b.y0 + b.y1) / 2
        if mid < top or mid > bottom or b.x0 < s < b.x1:
            neutral.append(b)
        elif b.x1 <= s:
            left.append(b)
        else:
            right.append(b)
    span = sorted(span + neutral, key=lambda b: b.y0)
    # Full-width (spanning) blocks split the page into vertical segments; within
    # each segment: left column top->bottom, then right column top->bottom.
    ordered = []
    seg_top = float("-inf")
    for sp in span + [None]:
        seg_bot = sp.y0 if sp is not None else float("inf")
        seg_l = sorted((b for b in left if seg_top <= b.y0 < seg_bot), key=lambda b: b.y0)
        seg_r = sorted((b for b in right if seg_top <= b.y0 < seg_bot), key=lambda b: b.y0)
        ordered.extend(seg_l)
        ordered.extend(seg_r)
        if sp is not None:
            ordered.append(sp)
            seg_top = sp.y0
    if [id(b) for b in ordered] == [id(b) for b in page_blocks]:
        return page_blocks
    return ordered
