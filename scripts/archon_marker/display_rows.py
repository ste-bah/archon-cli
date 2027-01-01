"""The display's layout: equation numbers as \\tag, rows as the paper sets them."""

import re


# ---- the display's layout: equation numbers as \tag, rows as the paper sets them

_REL_CMDS = {"le": "≤", "leq": "≤", "leqslant": "≤", "ge": "≥", "geq": "≥", "geqslant": "≥", "approx": "≈",
             "equiv": "≡", "ne": "≠", "neq": "≠", "to": "→", "rightarrow": "→", "propto": "∝", "simeq": "≃", "sim": "∼"}
_BIN_CMDS = {"pm": "±", "mp": "∓", "times": "×", "cdot": "·"}
_RELS = {"=", "<", ">", "≤", "≥", "≈", "≡", "≠", "→", "∝", "≃", "∼"}
_OP_GLYPH = {"=": "=", "<": "<", ">": ">", "≤": "≤", "≥": "≥", "≈": "≈", "≡": "≡", "≠": "≠", "→": "→", "∝": "∝",
             "≃": "≃", "∼": "∼", "−": "-", "-": "-", "+": "+", "±": "±", "∓": "∓", "×": "×", "·": "·", "⋅": "·"}


def _top_level(latex, inside_delims=False):
    """(position, token) for each token of the LaTeX outside braces, environments and sub/superscripts, and
    outside \\left…\\right unless `inside_delims`. Tokens: one character, a command ('\\leq'), a row break
    ('\\\\'), a newline."""
    out, i, depth, lr, env, n = [], 0, 0, 0, 0, len(latex)
    while i < n:
        c = latex[i]
        top = depth == 0 and env == 0 and (lr == 0 or inside_delims)
        if c == "\\":
            m = re.match(r"\\([A-Za-z]+)|\\(.)", latex[i:], re.S)
            # a lone backslash at the very end (Zhu 2025's recognizer output) is a token of its own
            tok = m.group(0) if m else c
            name = m.group(1) if m else None
            if name == "left":
                lr += 1
            elif name == "right":
                lr = max(0, lr - 1)
            elif name == "begin":
                env += 1
            elif name == "end":
                env = max(0, env - 1)
            elif top:
                out.append((i, tok))
            i += len(tok)
            continue
        if c == "{":
            depth += 1
        elif c == "}":
            depth = max(0, depth - 1)
        elif c in "^_":
            j = i + 1
            while j < n and latex[j] == " ":
                j += 1
            if j < n and latex[j] != "{":            # a one-token script: x^2, x^\top
                m = re.match(r"\\[A-Za-z]+|\\.|.", latex[j:], re.S)
                i = j + len(m.group(0))
                continue
        elif top:
            out.append((i, c))
        i += 1
    return out


def top_level_ops(latex, inside_delims=False):
    """[(position, sign, length)] of the relation signs and + − × · of the LaTeX at its top level
    ('\\leq' → '≤', '\\times' → '×'); `inside_delims` also takes those inside \\left…\\right."""
    out = []
    for pos, tok in _top_level(latex, inside_delims):
        if tok in ("=", "<", ">", "+", "-"):
            out.append((pos, tok, 1))
        elif tok.startswith("\\") and tok[1:] in _REL_CMDS:
            out.append((pos, _REL_CMDS[tok[1:]], len(tok)))
        elif tok.startswith("\\") and tok[1:] in _BIN_CMDS:
            out.append((pos, _BIN_CMDS[tok[1:]], len(tok)))
    return out


def split_rows(latex):
    """The display's top-level rows: split at newlines and at \\\\ outside braces, \\left…\\right and
    environments (a matrix keeps its own rows). Empty rows are dropped."""
    cuts = [(p, len(t)) for p, t in _top_level(latex) if t in ("\n", "\\\\")]
    rows, start = [], 0
    for p, ln in cuts:
        rows.append(latex[start:p])
        start = p + ln
    rows.append(latex[start:])
    return [r.strip() for r in rows if r.strip()]


_ROW_NUMBER = re.compile(r"(?P<sep>(?:\s|\\q?quad(?![A-Za-z])|\\[,;:! ]|~)*)\(\s*(?P<n>\d{1,3}[a-z]?)\s*\)(?P<after>[\s.,]*)$")
_ROW_TAG = re.compile(r"\s*\\tag\*?\s*\{\s*([^{}]*?)\s*\}\s*$")


def row_number(row, numbers=()):
    """(formula, number) for a row that ends with its equation number: '\\tag{n}', or '(n)' set apart
    from the formula (by \\quad, a tab, two spaces, after closing punctuation, or alone on its row), or
    any '(n)' that the paper prints as an equation number in the box. 'f(2)' is a formula."""
    m = _ROW_TAG.search(row)
    if m:
        return row[:m.start()].rstrip(), m.group(1)
    m = _ROW_NUMBER.search(row)
    if not m:
        return row, None
    formula, sep, n = row[:m.start()], m.group("sep"), m.group("n")
    apart = (not formula.strip() or re.search(r"\\q?quad|\t|\n|\s{2,}|\\[,;:! ]|~", sep) or formula.rstrip()[-1:] in ".,;"
             or (sep and n in numbers))
    return (formula.rstrip(), n) if apart else (row, None)


def _size(g):
    return g[6] if len(g) > 6 and g[6] else g[3] - g[1]


def _cy(g):
    return (g[1] + g[3]) / 2


def _numbers_in(glyphs, right=None):
    """[(number, glyphs of '(n)')] the paper prints as equation numbers in the box (`glyph_numbers`)."""
    out = []
    for g in glyphs:
        if g[4] != "(":
            continue
        h = _size(g)
        band = sorted((x for x in glyphs if abs(_cy(x) - _cy(g)) < 0.35 * h), key=lambda x: x[0])
        after = [x for x in band if x[0] >= g[0] and x is not g]
        text, run, end = "", [g], None
        for x in after:
            text += x[4]
            run.append(x)
            if x[4] == ")":
                end = x
                break
        m = re.fullmatch(r"(\d{1,3}[a-z]?)\)", text)
        if not m or end is None:
            continue
        if any(x[0] > end[2] - 0.5 for x in band if x is not end):
            continue                                       # something follows on the row: not a number
        left = [x for x in band if x[2] <= g[0] + 0.5 and x is not g]
        gap = g[0] - max(x[2] for x in left) if left else None
        flush = right is not None and right - end[2] < h and gap is not None and gap >= 0.5 * h
        if gap is not None and gap < 1.5 * h and not flush:
            continue                                       # set close to the formula: an argument, 'f(2)'
        out.append((m.group(1), run))
    return out


def glyph_numbers(glyphs, right=None):
    """The equation numbers the paper prints in the box, read from its glyphs: '(' digits [letter] ')' that
    ends its row (no glyph to its right) and stands at least 1.5 sizes clear of the glyph before it, or
    alone on its row, or (`right`: the box's right edge) ends flush at the box's right edge with at least
    half a size before it (a formula as wide as the column: Chen 2022 p13 (8), 8 pt after its brace).
    pdftext often joins the number to the formula's own line (Chen 2022 p13 (8): '…} (8)'), so the line
    test alone misses it."""
    return [n for n, _run in _numbers_in(glyphs, right)]


def _main_glyphs(glyphs, right=None):
    """The equation's own glyphs at its main size (the 75th percentile of its letters' and digits' sizes:
    scripts can outnumber main-size letters, Chen 2022 p19 (42): 32 glyphs at 7 pt, 25 at 10 pt), without
    the equation number; and that size."""
    skip = {id(x) for _n, run in _numbers_in(glyphs, right) for x in run}
    gs = [g for g in glyphs if id(g) not in skip]
    ss = sorted(_size(g) for g in gs if g[4].isalnum())
    if not ss:
        return [], 0.0
    med = max(ss[(3 * len(ss)) // 4], 0.1)
    return [g for g in gs if _size(g) >= 0.85 * med], med


def pdf_ops(glyphs, right=None):
    """The paper's relation signs and + − × · in the equation box, in reading order: (sign, starts_row,
    ends_row). Only glyphs at the equation's main size count; sizes are pdfium's (`page_glyphs`), a glyph
    without one is measured by its box (Chen 2022 draws ⊤ as a CMSY '>': at superscript size it drops out).
    A sign starts a row when no main-size glyph of its row lies to its left and its row sits more than 1.2
    main sizes below the first row of signs (Chen 2023 p3 '= 570 pixels', Chen 2022 p19 (42) '− W_c(…)');
    it ends a row when nothing of the equation lies to its right on its row and the next row begins to
    its left (Chen 2022 p18 (23), whose first row ends with '×'; a fraction after '=' is not a row). A fraction's numerator or denominator can
    look the same; the sequence match against the LaTeX (`row_breaks`) is what rules those out."""
    main, med = _main_glyphs(glyphs, right)
    if not main:
        return []
    ops = sorted((g for g in main if g[4] in _OP_GLYPH), key=_cy)
    rows = []
    for g in ops:
        if rows and _cy(g) - rows[-1][-1][0] < 0.5 * med:
            rows[-1].append((_cy(g), g))
        else:
            rows.append([(_cy(g), g)])
    seq, first = [], (rows[0][0][0] if rows else 0.0)
    for r in rows:
        for c, g in sorted(r, key=lambda t: t[1][0]):
            band = [h for h in main if abs(_cy(h) - c) < 0.35 * med and h is not g]
            leftmost = all(h[0] >= g[0] - 0.5 for h in band)
            rightmost = all(h[2] <= g[2] + 0.5 for h in band)
            # the next row begins to the left of the sign; a fraction after '=' only goes on beneath it
            below = any(_cy(h) - c > 1.2 * med and h[0] < g[0] - med for h in main)
            seq.append((_OP_GLYPH[g[4]], leftmost and c - first > 1.2 * med, rightmost and below))
    return seq


def row_breaks(row, glyphs, right=None):
    """Positions in a one-row LaTeX where the paper starts a new row: its signs (relations, + − × ·, also
    inside \\left…\\right) are matched one to one, in order, with the paper's (all of them, or else the
    relation signs alone); a break goes before a sign that opens a row and after one that ends a row.
    When neither sequence matches, no break is made and the reason is returned."""
    pdf = pdf_ops(glyphs or [], right)
    if not any(st or en for _k, st, en in pdf):
        return [], None
    lat = top_level_ops(row, inside_delims=True)
    if [k for _p, k, _n in lat] == [k for k, _st, _en in pdf]:
        pairs = list(zip(lat, pdf))
    else:
        lr = [x for x in lat if x[1] in _RELS]
        pr = [x for x in pdf if x[0] in _RELS]
        if not lr or [k for _p, k, _n in lr] != [k for k, _st, _en in pr]:
            return [], "the paper starts a new row, but its signs do not match the LaTeX's"
        pairs = list(zip(lr, pr))
    cuts = set()
    for (p, _k, ln), (_k2, st, en) in pairs:
        if st:
            cuts.add(p)
        if en:
            cuts.add(p + ln)
    return sorted(c for c in cuts if row[:c].strip() and row[c:].strip()), None
