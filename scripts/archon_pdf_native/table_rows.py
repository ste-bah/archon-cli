"""PyMuPDF engine: table rows, wrapped headers and continuations."""

from __future__ import annotations

import re

from .table_columns import _CONT_WORDS, _is_number, SPLIT_GAP


def continuation_words(left, right):
    """Words at the start of `right` that continue a line of `left` across a column edge: on a
    line shared with a word of `left`, each within SPLIT_GAP word heights of the previous one.
    Empty when the edge is a real column gap."""
    out = []
    for wa in left:
        h = wa[4] - wa[2]
        was_open = False
        if h <= 0:
            continue
        line = sorted((w for w in right if min(wa[4], w[4]) - max(wa[2], w[2]) >= 0.5 * h and w[1] >= wa[3] - 0.5 * h),
                      key=lambda w: w[1])
        # the phrase ends where a bracket the left cell opened closes and a capitalised word follows
        # (Zhu 2025: "Non-symptomatic (CES-D | < 16) Symptomatic (CES-D ≥ 16)", one space apart)
        text = " ".join(w[5] for w in sorted(left, key=lambda w: w[1]) if abs(w[2] - wa[2]) < 0.5 * h)
        depth = text.count("(") - text.count(")")
        prev, chain = wa, []
        for w in line:
            if (w[1] - prev[3]) / h >= SPLIT_GAP:
                break
            if chain and depth == 0 and was_open and w[5][:1].isupper():
                break
            was_open = depth > 0
            chain.append(w)
            depth += w[5].count("(") - w[5].count(")")
            prev = w
        if len(chain) > len(out):
            out = chain
    return out


def continues(prev, cur, strong_only=False):
    """`cur` is the wrapped remainder of the cell text `prev`. Strong evidence: `prev`
    leaves a bracket open or ends mid-phrase (a hyphen, comma, ampersand or function word), or
    `cur` starts with a closing bracket. Weak evidence (not with `strong_only`): `cur` starts
    lower-case, or with an opening bracket after a `prev` that did not close one."""
    prev, cur = prev.strip(), cur.strip()
    if not prev or not cur:
        return False
    if prev.count("(") > prev.count(")") or prev.count("[") > prev.count("]"):
        return True
    if cur[0] in ")]" or prev[-1] in "-,&" or prev.split()[-1].lower() in _CONT_WORDS:
        return True
    if re.fullmatch(r"\((1[89]|20)\d\d[a-z]?\)[.,;]?", cur) and not re.search(r"(1[89]|20)\d\d", prev):
        return True  # 'Jung et al.' over '(2017)'
    if strong_only:
        return False
    if cur[0].islower():
        return True
    return cur[0] == "(" and not prev.endswith(")") and not re.match(r"^\(?[-−+]?\d", cur)


def _numeric(t):
    return bool(re.fullmatch(r"[-−+]?[\d.,]+%?", t.strip()))


def group_header(up, low):
    """`up` is a group header over repeated sub-headers (Angele 2025 T6 'FFD | GD | TVT'
    over 'b | CI' ×3): its filled cells are evenly spaced at least 2 columns apart, and the blocks
    of `low` that width wide around them read the same, block by block ('b CI', 'F p η²p' with the
    group header over the middle column, 'mav err or' in two cells or fused in one)."""
    f_up = [k for k, c in enumerate(up) if c.strip()]
    if len(f_up) < 2:
        return False
    step = f_up[1] - f_up[0]
    if step < 2 or any(b - a != step for a, b in zip(f_up, f_up[1:])):
        return False
    for off in range(min(step, f_up[0] + 1)):
        blocks = {" ".join(" ".join(low[p - off:p - off + step]).split()) for p in f_up}
        if len(blocks) == 1 and blocks != {""}:
            return True
    return False


def repeats_block(row):
    """`row`'s labels are one block of labels said again (Karbach 2009 p8 'Pretest | Posttest'
    three times over 'M | (SD)'): a group header row, set at whatever columns the layout gave it."""
    labels = [c.strip() for c in row if c.strip()]
    for p in range(1, len(labels) // 2 + 1):
        n = len(labels) // p
        if len(labels) == p * n and labels == labels[:p] * n and (p >= 2 or n >= 3):
            return True
    return False


def merge_header_wraps(grid, stats, spans=None):  # noqa: C901
    """In the header rows (before the first row with a number), a row merges into the row below
    when its filled cells are a subset of that row's, every pair continues, and it holds no
    spanning cell (Stevenson 2018 T15 'Cognitive task' over '(outcome measure)', 'Source
    of' over 'RP'). A group header over sub-headers ('Treatment' over 'Mean(SD)') does not continue,
    and one over sub-headers that repeat block by block never merges ('FFD' over 'b'), nor
    does a row that repeats a block of labels. A cell `cells_from_words` marked as a span
    of one is a header row set a clear gap above the next and stays apart too."""
    spans = spans if spans is not None else {}
    out = [list(r) for r in grid]
    # only above real data: a table without a numeric row has no header block to speak of
    # (Bulling 2011 'Group | Features' over lower-case row labels stays a header row)
    first_data = next((i for i, row in enumerate(out) if any(_is_number(c) for c in row if c.strip())), None)
    if first_data is None:
        return out
    r = 0
    while r < len(out) - 1:
        up, low = out[r], out[r + 1]
        if r + 1 >= first_data:
            break  # the data begins
        f_up = [k for k, c in enumerate(up) if c.strip()]
        f_low = {k for k, c in enumerate(low) if c.strip()}
        if (f_up and set(f_up) <= f_low and len(f_up) < len(f_low) + 1
                and not any(spans.get((r, k), 1) > 1 for k in f_up)
                and all(continues(up[k], low[k]) for k in f_up)):
            if any((r, k) in spans for k in f_up):
                stats["header_rows_kept_apart"] += 1
                r += 1
                continue
            if group_header(up, low) or repeats_block(up):
                stats["group_headers_kept"] += 1
                r += 1
                continue
            out[r + 1] = [(a + " " + b).strip() if a.strip() else b for a, b in zip(up + [""] * (len(low) - len(up)), low)]
            del out[r]
            first_data -= 1
            # spans below the deleted row move up one row
            moved = {((rr - 1) if rr > r else rr, kk): n for (rr, kk), n in spans.items()}
            spans.clear()
            spans.update(moved)
            stats["header_rows_merged"] += 1
            continue
        r += 1
    return out


def merge_wrapped_rows(grid, stats):
    """Rows that continue the row above merge into it: every filled cell sits under a
    filled cell and continues its text (a wrapped label or header), or the row has no label and
    only bracketed values under filled cells (SDs or percentages printed under the counts)."""
    out = []
    for row in grid:
        if out:
            above = out[-1]
            filled = [k for k, c in enumerate(row) if c.strip()]
            if filled and all(k < len(above) and above[k].strip() for k in filled):
                # a wrapped line fills fewer cells than the row it continues; a row as full as the
                # one above is a new row unless every cell shows strong evidence (Bulling 2011:
                # lower-case row labels "saccade (S-)", "fixation (F-)" are rows, not wraps)
                fewer = len(filled) < sum(1 for c in above if c.strip())
                wrapped = (all(continues(above[k], row[k], strong_only=not fewer) for k in filled)
                           and not any(_numeric(row[k]) for k in filled))
                bracketed = (not row[0].strip() and len(filled) >= 2
                             and all(re.match(r"^[(\[]", row[k].strip()) for k in filled))
                if wrapped or bracketed:
                    out[-1] = [(a + " " + b).strip() if b.strip() else a for a, b in zip(above, row + [""] * (len(above) - len(row)))]
                    stats["rows_merged_wrapped" if wrapped else "rows_merged_bracketed"] += 1
                    continue
        out.append(list(row))
    return out


def adopt_orphan_headers(grid, stats):
    """A header cell over a column with no data below it moves onto the neighbouring column whose
    header is empty and which has data (Suryadarma 2025 T-I puts 'Algorithms' one layout
    column right of the row labels). Left neighbour first, then right."""
    if len(grid) < 2:
        return grid
    ncol = max(len(r) for r in grid)
    rows = [r + [""] * (ncol - len(r)) for r in grid]
    # header cells in the first rows (a second header row after a fused first row is split)
    for h in range(min(2, len(rows) - 1)):
        _adopt_row(rows, h, ncol, stats)
    return rows


def _adopt_row(rows, h, ncol, stats):
    for k in range(ncol):
        if not rows[h][k].strip() or any(r[k].strip() for r in rows[h + 1:]):
            continue
        # the nearest column on each side that holds any text (entirely empty layout columns between)
        def nearest(step):
            n = k + step
            while 0 <= n < ncol and not any(r[n].strip() for r in rows):
                n += step
            return n
        for n in (nearest(-1), nearest(1)):
            if 0 <= n < ncol and not rows[h][n].strip() and any(r[n].strip() for r in rows[h + 1:]):
                rows[h][n], rows[h][k] = rows[h][k], ""
                stats["orphan_headers_adopted"] += 1
                break


def drop_empty(grid, spans):
    """Drop columns and rows with no text; spans are re-indexed."""
    ncol = max((len(r) for r in grid), default=0)
    keep = [k for k in range(ncol) if any(k < len(r) and r[k].strip() for r in grid)]
    remap = {k: i for i, k in enumerate(keep)}
    new_spans = {}
    for (r, k), n in spans.items():
        covered = [c for c in range(k, k + n) if c in remap]
        if k in remap and len(covered) > 1:
            new_spans[(r, remap[k])] = len(covered)
    rows = [[r[k] if k < len(r) else "" for k in keep] for r in grid]
    keep_r = [i for i, r in enumerate(rows) if any(c.strip() for c in r)]
    rmap = {i: j for j, i in enumerate(keep_r)}
    return [rows[i] for i in keep_r], {(rmap[r], k): n for (r, k), n in new_spans.items() if r in rmap}
