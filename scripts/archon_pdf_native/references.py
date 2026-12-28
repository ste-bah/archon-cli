"""Reference lists: one entry per row, with its number."""

from __future__ import annotations

import re
from collections import Counter

from .mupdf_chars import _GRID_REF_LEAD_RE
from .common import _median, PAGE_NUM_RE
from .reference_lines import (
    _entry_like, is_reference_heading, REF_AUTHOR_RE, REF_KINDS, REF_LABEL_ONLY_RE, _ref_lead, REF_NOTE_RE,
    _ref_vlines, _reference_numbering, _unmarked,
)
from .reference_entries import (
    _prepare_reference_section, _ref_skippable, REF_TAIL_RE, _running_heads, _split_reference_section,
)


# a supplementary figure or table legend set beside the reference list (Chen 2023 p10, Frontiers)
REF_SUPPLEMENT_RE = re.compile(r"supplementary\s+(figure|table|material|data)\b", re.IGNORECASE)


def _continues_reference_list(sec, b):
    """`b`, a heading after the list's blocks `sec`, opens with the entry number that follows the last one of the
    nearest numbered block before it (one number skipped at most): '14. Audiffren' after '13. Tomporowski', '24.
    Sibley' after a block ending in '23. …'. A section after the list ('1 DETAILED THEORETICAL ANALYSIS', Chen
    2021 p17) does not continue it."""
    n = _ref_lead(b.text())[0]
    if n is None:
        return False
    for x in reversed([x for x in sec if not _ref_skippable(x)][-3:]):
        found = [int(v) for v in _GRID_REF_LEAD_RE.findall(x.text())]
        if found:
            return found[-1] < n <= found[-1] + 2
    return False


def _heading_column(h, before, after):
    """(left, right, top) of the column a reference heading is set in, from the heading and the blocks under it that
    overlap it (the list's first rows on the page); `top` is the bottom of the nearest block above it that reaches
    past that column by more than a fifth of its width (a table across the page, Tan 2025 p7; a wider column above,
    García-Baos 2019 p7), or the page's top."""
    under = [b for b in after if b.y0 >= h.y1 - 2.0 and min(b.x1, h.x1) - max(b.x0, h.x0) > 0 and not _ref_skippable(b)]
    x0, x1 = min([h.x0] + [b.x0 for b in under]), max([h.x1] + [b.x1 for b in under])
    tol = 0.2 * (x1 - x0)
    above = sorted((b for b in before + after if b.y1 <= h.y0 + 2.0 and min(b.x1, x1) - max(b.x0, x0) > 0),
                   key=lambda b: -b.y1)
    top = next((b.y1 for b in above if b.x1 > x1 + tol or b.x0 < x0 - tol), 0.0)
    return x0, x1, top


def _list_beside_heading(blocks, i, w, stats, log):
    """A reference heading low in its column, the list running on at the top
    of the column to its right, and the reading order putting that column before the heading (Mathema 2026 p11,
    Kim 2026 p11, Tan 2025 p7, Wilkinson 2013 p10). The blocks read before the heading on its page that lie right of
    its column, below the column's top (`_heading_column`), move to just after it: from the highest that is an
    entry, an entry's tail or an entry number, down, when an entry is among them (other sections above the list
    stay: Frontiers). Then, a heading in the middle column of three (Roberts 2016 p9): the left column's text read
    after it on its page moves in front of it (for a heading with a column on each side).
    Returns the heading's index."""
    h = blocks[i]
    lo, hi = i, i + 1
    while lo > 0 and blocks[lo - 1].page == h.page:
        lo -= 1
    while hi < len(blocks) and blocks[hi].page == h.page:
        hi += 1
    x0, x1, top = _heading_column(h, blocks[lo:i], blocks[i + 1:hi])
    right = [b for b in blocks[lo:i] if b.x0 >= x1 - 2.0 and b.y0 >= top - 2.0]
    # an entry number set apart reads like a page number ('16' beside 'van Dongen-Boomsma M, …', which poppler reads
    # after the heading, Schönenberg 2020 p12)
    label = lambda b: REF_LABEL_ONLY_RE.match(b.text()) and any(  # noqa: E731
        o is not b and not _ref_skippable(o) and 0 <= o.x0 - b.x1 <= 40.0 and o.y0 - 3.0 <= b.y0 <= o.y1
        for o in blocks[lo:hi])
    beside = sorted((b for b in right if not _ref_skippable(b) or label(b)), key=lambda b: (b.y0, b.x0))
    first = next((k for k, b in enumerate(beside) if _entry_like(b) or REF_TAIL_RE.match(b.text().strip())), None)
    # an entry among them: a block that opens like one, or holds a line that does (Fan 2021 p8: one block, the tail of
    # entry 8 then entries 9-15)
    holds = lambda b: _entry_like(b) or any(  # noqa: E731
        _ref_lead(v[2])[0] is not None or REF_AUTHOR_RE.match(_unmarked(v[2])) for v in _ref_vlines(b)[1])
    moved = beside[first:] if first is not None and any(holds(b) for b in beside[first:]) else []
    if moved:
        rest = [b for b in blocks[lo:i] if not any(b is m for m in moved)]
        blocks[lo:i + 1] = rest + [h] + moved
        i = lo + len(rest)
        stats["reference_list_beside_heading"] += 1
        log.append({"page": h.page + 1, "status": "the list's rows right of the heading's column moved after it",
                    "blocks": len(moved), "texts": [b.text()[:40] for b in moved]})
    hi = i + 1
    while hi < len(blocks) and blocks[hi].page == h.page:
        hi += 1
    if not (x0 >= 0.25 * w and x1 <= 0.75 * w and any(b.x0 >= x1 + 5.0 for b in blocks[lo:hi])):
        return i
    under = [b for b in blocks[i + 1:hi] if b.x0 >= x0 - 2.0 and b.y0 >= h.y1 - 2.0]
    y1 = max((b.y1 for b in under), default=h.y1)
    left = [b for b in blocks[i + 1:hi] if b.x1 <= x0 - 5.0 and b.word_count() >= 3 and not _ref_skippable(b)
            and b.y0 < y1 and b.y1 > h.y0]
    if left:
        blocks[i:hi] = left + [h] + [b for b in blocks[i + 1:hi] if not any(b is m for m in left)]
        stats["reference_heading_reordered"] += 1
        log.append({"page": h.page + 1, "status": "left column moved before a middle-column reference heading",
                    "blocks": len(left)})
        i += len(left)
    return i


REF_COLUMN_GAP = 40.0   # rows whose left edges lie further apart start another column (an entry's indented tail lies closer)


def _columns(rows):
    """The columns a page's rows are set in, [(left edge, boundary)], or [] for one. The left edges are those of its
    rows of four words or more (the pieces poppler cuts from a justified line, Ferreira 2023, and a stray 'per-' in
    the gutter, Lancry-Dayan 2018 p12, are no columns) in clusters (a jump of more than REF_COLUMN_GAP starts one); a
    cluster the previous column's rows reach over, as a rule, is no column of its own (author bios set beside a photo
    in the right column, Zhao 2025 p13). A row belongs to the last column whose boundary it starts at or right of:
    halfway between the previous column's usual right edge and the column's edge (a study's name set left of its
    entries, Young 2015 p31). Columns of unequal widths, one under 0.6 of the widest, are a table's (Young 2015 p39:
    a narrow column of labels beside their values): one column."""
    wide = [b for b in rows if b.word_count() >= 4]
    if not wide:
        return []
    xs = sorted(b.x0 for b in wide)
    starts = [xs[0]]
    for s in (x for p, x in zip(xs, xs[1:]) if x - p > REF_COLUMN_GAP):
        if _median([b.x1 for b in wide if starts[-1] - 1.0 <= b.x0 < s - 1.0]) <= s + 2.0:
            starts.append(s)
    if len(starts) < 2:
        return []
    rights = [_median([b.x1 for b in wide if a - 1.0 <= b.x0 < c - 1.0]) for a, c in zip(starts, starts[1:] + [float("inf")])]
    widths = [r - s for r, s in zip(rights, starts)]
    if min(widths) < 0.6 * max(widths):
        return []
    return list(zip(starts, [float("-inf")] + [min(s, (r + s) / 2) for r, s in zip(rights, starts[1:])]))


def _column_order(rows):
    """One page's rows of a reference list read column by column, left before right
    (Kollins 2023 p11 was read '12 …', '24 …', '13 …' by height). Each column's rows keep their order. A page number and
    a row reaching into the next column divide the page, as in `order_two_column`: the columns above one, then it,
    then the columns below. Rows in one column come back as they are."""
    folios = [b for b in rows if PAGE_NUM_RE.match(b.text().strip())]
    body = [b for b in rows if not any(b is f for f in folios)]
    if len(body) < 2:
        return rows
    cols = _columns(body)
    if not cols:
        return rows
    col = lambda b: max(k for k, (_s, bound) in enumerate(cols) if b.x0 >= bound)  # noqa: E731
    dividers = sorted(folios + [b for b in body if col(b) + 1 < len(cols) and b.x1 > cols[col(b) + 1][0] + 5.0],
                      key=lambda b: b.y0)
    out, top = [], float("-inf")
    for d in dividers + [None]:
        bot = d.y0 if d is not None else float("inf")
        seg = [b for b in rows if not any(b is x for x in dividers) and top <= b.y0 < bot]
        for k in range(len(cols)):
            out.extend(b for b in seg if col(b) == k)
        if d is not None:
            out.append(d)
            top = d.y0
    return out


def _list_in_columns(sec, stats, log):
    """A reference list's rows with each page's read column by column (`_column_order`)."""
    out, k = [], 0
    while k < len(sec):
        e = k
        while e < len(sec) and sec[e].page == sec[k].page:
            e += 1
        got = _column_order(sec[k:e])
        if [id(b) for b in got] != [id(b) for b in sec[k:e]]:
            stats["reference_pages_read_by_column"] += 1
            log.append({"page": sec[k].page + 1, "status": "the list's rows read column by column", "rows": e - k})
        out.extend(got)
        k = e
    return out


def mark_reference_lists(blocks, page_dims, font_styles=None, stats=None, log=None):
    """The reference lists, on the blocks in reading order. A list runs from a heading named References,
    Bibliography, … to the next heading, as Rust draws it: the `Heading<n>` blocks when the sidecar set any,
    else `SectionHeader` blocks and short blocks named like a reference heading.
    1. Where the sidecar set headings, a block that is only a reference heading's name, with an entry after it
       within three blocks, is a heading (at the paper's top level); a sub-heading straight under it that is the
       list's note ('References marked with an asterisk …') is text.
    2. A reference heading in the right column of its page that poppler reads before the left column's last
       blocks (Wu 2025 p11): the left-column blocks after it on the page move in front of it. The mirror: a heading
       in the left column over a list set across both columns below it (Frontiers, de Villers-Sidani 2023 p10):
       the right column's blocks above the heading move in front of it. Then `_list_beside_heading`: the list's rows
       in the column right of the heading, read before it, move after it.
    3. Each list through `_prepare_reference_section` (back matter, interleaved columns, entry numbers) and
       `_list_in_columns` (each page's rows column by column), then, with the document's numbering
       (`_reference_numbering`), `_split_reference_section`. Returns the blocks."""
    stats = stats if stats is not None else Counter()
    log = log if log is not None else []
    sidecar = any((b.kind or "").startswith(("Heading", "RunIn")) for b in blocks)

    def heading(b):
        if sidecar:
            return (b.kind or "").startswith("Heading")
        return b.kind == "SectionHeader" or (b.word_count() <= 3 and is_reference_heading(b.text()))

    blocks = list(blocks)
    if sidecar:
        # no block is a heading when all of them open a paragraph
        top = min((int(b.kind[7:]) for b in blocks if (b.kind or "").startswith("Heading") and b.kind[7:].isdigit()),
                  default=1)
        for i, b in enumerate(blocks):
            if b.kind in REF_KINDS + ("SectionHeader",) and b.word_count() <= 4 and is_reference_heading(b.text()):
                nxt = [x for x in blocks[i + 1:i + 8] if not _ref_skippable(x)][:3]
                if any(_entry_like(x) for x in nxt):
                    b.kind = f"Heading{top}"
                    stats["reference_heading_promoted"] += 1
                    log.append({"page": b.page + 1, "status": "reference heading promoted", "text": b.text()[:60]})
    i = 0
    while i < len(blocks):
        h = blocks[i]
        if heading(h) and is_reference_heading(h.text()):
            w = page_dims.get(h.page, (612.0, 792.0))[0]
            j = i + 1
            moved, rest = [], []
            while j < len(blocks) and blocks[j].page == h.page:
                # a left-column block starts in the left column: the right column's own '[1]', set apart left of a
                # heading centred over the column (IEEE: Suryadarma 2025 p13, Guglielmo, Silvan, Aljaafreh), stays;
                # the page number centred at the foot moves as before
                (moved if h.x0 >= 0.48 * w and blocks[j].x1 <= min(h.x0 - 5.0, 0.55 * w)
                 and (blocks[j].x0 < 0.45 * w or _ref_skippable(blocks[j])) else rest).append(blocks[j])
                j += 1
            n0 = stats["reference_heading_reordered"]
            if moved:
                blocks[i:j] = moved + [h] + rest
                stats["reference_heading_reordered"] += 1
                log.append({"page": h.page + 1, "status": "left column moved before the reference heading", "blocks": len(moved)})
                i += len(moved)
            elif h.x1 <= 0.55 * w:
                # the mirror (Frontiers): the heading in the left column opens a list set across both columns below
                # it, and poppler reads the right column's other sections (Conflict of interest, Supplementary
                # material) after it: the right-column blocks above the heading's top move in front of it
                after = blocks[i + 1:j]
                right = [x for x in after if x.x0 >= 0.45 * w]
                above = [x for x in right if x.y0 < h.y0 - 2.0]
                # only other sections move: a section heading ('Conflict of interest', 'Funding') or a supplementary
                # figure/table legend among them, and no entry. On Zeng 2023 p11 and Fan 2021 the list runs on
                # at the top of the right column, above the left column's heading (continuation pieces included),
                # and it stays in the list
                if (above and not any(_entry_like(x) for x in above)
                        and any((x.kind or "").startswith("Heading") or REF_SUPPLEMENT_RE.match(x.text().strip())
                                for x in above)
                        and any(x.y0 >= h.y0 - 2.0 and _entry_like(x) for x in right)):
                    keep = [x for x in after if not any(x is a for a in above)]
                    blocks[i:j] = above + [h] + keep
                    stats["reference_heading_reordered"] += 1
                    log.append({"page": h.page + 1, "status": "right column above the reference heading moved before it",
                                "blocks": len(above), "kinds": [x.kind for x in above], "texts": [x.text()[:50] for x in above]})
                    i += len(above)
            if stats["reference_heading_reordered"] == n0:
                # a page one of the moves above has read (a right-column heading, the Frontiers layout: Liu 2024
                # p19, Makovski 2008 p5) is not read again
                i = _list_beside_heading(blocks, i, w, stats, log)
            nxt = next((x for x in blocks[i + 1:] if not _ref_skippable(x)), None)
            if (sidecar and nxt is not None and (nxt.kind or "").startswith("Heading") and nxt.word_count() >= 5
                    and REF_NOTE_RE.search(nxt.text())):
                nxt.kind = "Text"
                stats["reference_note_unheaded"] += 1
                log.append({"page": nxt.page + 1, "status": "the list's note is text", "text": nxt.text()[:80]})
        i += 1
    running = _running_heads(blocks, page_dims)   # the document's running heads, all of its pages
    out, i = [], 0
    while i < len(blocks):
        h = blocks[i]
        out.append(h)
        i += 1
        if not (heading(h) and is_reference_heading(h.text())):
            continue
        j = i
        while j < len(blocks):
            if heading(blocks[j]):
                if not _continues_reference_list(blocks[i:j], blocks[j]):
                    break
                # an entry of one line read as a numbered heading (de Greeff 2018 p7: '14. Audiffren M. Acute
                # exercise …', once its column is no table) does not end the list
                blocks[j].kind = "Text"
                stats["reference_heading_entry"] += 1
                log.append({"page": blocks[j].page + 1, "status": "an entry read as a heading is text",
                            "text": blocks[j].text()[:60]})
            j += 1
        out.append(_list_in_columns(_prepare_reference_section(blocks[i:j], font_styles, stats, log), stats, log))
        stats["reference_lists"] += 1
        i = j
    numbering = _reference_numbering([x for x in out if isinstance(x, list)])
    blocks = []
    for x in out:
        blocks.extend(_split_reference_section(x, numbering, stats, running) if isinstance(x, list) else [x])
    return blocks
