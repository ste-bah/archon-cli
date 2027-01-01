"""The display's layout: rows split, styled and aligned, and the equation's html."""

import re

from .equation_boxes import prose_runs
from .latex_style import rewrite_latex
from .brackets import unprinted_closers
from .display_rows import (
    _cy, _main_glyphs, _OP_GLYPH, _RELS, row_breaks, row_number, split_rows, _top_level, top_level_ops,
)


def _open_lefts(latex, pos):
    """How many \\left are still open at `pos`."""
    return max(0, len(re.findall(r"\\left(?![A-Za-z])", latex[:pos])) - len(re.findall(r"\\right(?![A-Za-z])", latex[:pos])))


def split_at(latex, cuts):
    """The row cut into rows at `cuts`; a \\left…\\right pair a cut falls inside is closed with \\right.
    before it and reopened with \\left. after it, so each row stays valid LaTeX."""
    parts, prev, prefix = [], 0, ""
    for c in cuts:
        k = _open_lefts(latex, c)
        parts.append((prefix + latex[prev:c].strip() + " \\right." * k).strip())
        prefix, prev = "\\left. " * k, c
    parts.append((prefix + latex[prev:].strip()).strip())
    return [x for x in parts if x]


def row_style(glyphs, n, right=None):
    """How the paper sets a display of `n` rows: 'relation' (the rows' first relation signs line up),
    'centre' (the rows' middles line up), 'left' (their left edges line up), or None when the paper's rows
    cannot be told apart or none of these holds. The rows are the paper's glyphs split at the n − 1
    widest vertical gaps."""
    main, med = _main_glyphs(glyphs, right)
    if not main or n < 2:
        return None
    spans = sorted((g[1], g[3]) for g in main)
    merged = [list(spans[0])]
    for y0, y1 in spans[1:]:
        if y0 <= merged[-1][1]:
            merged[-1][1] = max(merged[-1][1], y1)
        else:
            merged.append([y0, y1])
    gaps = sorted(((merged[i + 1][0] - merged[i][1], (merged[i][1] + merged[i + 1][0]) / 2) for i in range(len(merged) - 1)),
                  reverse=True)
    if len(gaps) < n - 1:
        return None
    cuts = sorted(y for _w, y in gaps[:n - 1])
    bands = [[g for g in main if (i == 0 or _cy(g) > cuts[i - 1]) and (i == n - 1 or _cy(g) <= cuts[i])] for i in range(n)]
    if any(not b for b in bands):
        return None
    rels = [min((g[0] for g in b if _OP_GLYPH.get(g[4]) in _RELS), default=None) for b in bands]
    if all(r is not None for r in rels) and max(rels) - min(rels) <= 2.0:
        return "relation"
    lefts = [min(g[0] for g in b) for b in bands]
    mids = [(min(g[0] for g in b) + max(g[2] for g in b)) / 2 for b in bands]
    if max(mids) - min(mids) <= max(3.0, 0.3 * med):
        return "centre"
    if max(lefts) - min(lefts) <= 2.0:
        return "left"
    return None


def align_rows(rows, style=None):
    """Several rows as one display. `style` 'centre': \\begin{gathered}; 'left': \\begin{aligned} with every
    row flush left. Otherwise \\begin{aligned}, each row aligned at its first relation sign ('&='), a row
    that opens with + − × or has no relation sign (a continuation) indented under it ('&\\quad −'), a left
    side alone on the first row ending at the '&' the rows below open with ('(Σ⁻¹ + UᵀU)⁻¹ &' over '&= …');
    rows none of which has a relation sign are centred. Rows that already carry '&' keep their alignment."""
    if any(t == "&" for r in rows for _p, t in _top_level(r)):
        return "\\begin{aligned} " + " \\\\ ".join(rows) + " \\end{aligned}"
    gathered = "\\begin{gathered} " + " \\\\ ".join(rows) + " \\end{gathered}"
    if style == "centre":
        return gathered
    if style == "left":
        return "\\begin{aligned} " + " \\\\ ".join("&" + r for r in rows) + " \\end{aligned}"
    ops = [top_level_ops(r) for r in rows]
    if not any(sign in _RELS for o in ops for _p, sign, _n in o):
        return gathered
    out = []
    for k, (r, o) in enumerate(zip(rows, ops)):
        rels = [p for p, sign, _n in o if sign in _RELS]
        opens = bool(o) and not r[:o[0][0]].strip()
        if opens and o[0][1] in _RELS:                   # the row opens with a relation
            out.append("&" + r)
        elif rels and not opens:
            out.append(r[:rels[0]].rstrip() + " &" + r[rels[0]:])
        elif k == 0:                                     # a left side alone on its row, '= …' below it
            out.append(r + " &")
        else:                                            # a continuation: '− W_c(…)', '(g − …)⊤]}'
            out.append("&\\quad " + r)
    return "\\begin{aligned} " + " \\\\ ".join(out) + " \\end{aligned}"


def layout_latex(latex, numbers=(), glyphs=None, right=None):
    """The display laid out as the paper sets it: its equation number as
    \\tag{n} after the formula, never '(n)' inside it, which reads as a factor ('…).(32)'); its rows kept
    (the recognizer's newlines, and the rows the paper starts that the recognizer ran together:
    `row_breaks`) and set as the paper sets them (`row_style`, `align_rows`), the number beside them.
    A box holding several numbered equations keeps its numbers where they are and is noted.
    Returns (latex, rewrites, notes)."""
    rows = split_rows(latex)
    if not rows:
        return latex, [], []
    items = []
    for r in rows:
        formula, n = row_number(r, numbers)
        if n is not None and not formula and items:        # '(11)' on a row of its own
            items[-1] = (items[-1][0], n)
        else:
            items.append((formula, n))
    nums = [n for _f, n in items if n is not None]
    notes, rewrites = [], []
    if len(nums) > 1:
        return latex, [], [{"kind": "several-numbers-in-one-box", "numbers": nums}]
    body = [f for f, _n in items if f]
    if len(body) == 1:
        cuts, why = row_breaks(body[0], glyphs, right)
        if why:
            notes.append({"kind": "row-break-not-matched", "why": why})
        if cuts:
            body = split_at(body[0], cuts)
            rewrites.append({"kind": "rows", "rows": len(body)})
    style = row_style(glyphs or [], len(body), right) if len(body) > 1 else None
    out = body[0] if len(body) == 1 else align_rows(body, style)
    if nums:
        out = out.rstrip() + " \\tag{" + nums[0] + "}"
    if out != latex:
        if nums and not re.search(r"\\tag", latex):
            rewrites.append({"kind": "tag", "number": nums[0]})
        if len(body) > 1:
            rewrites.append({"kind": "gathered" if out.startswith("\\begin{gathered}") else "aligned", "rows": len(body),
                             "style": style})
    return out, rewrites, notes


# The markup an Equation block's html can carry: surya's recognizer emits only its formatting and maths tags
# (special tokens; text_recognition 2025_09_23 specials_dict.json: b del mark sub br sup i small u code, math),
# and Marker's block html adds <p>/<span>. A tag is one of these, with well-formed attributes.
_TAG = re.compile(r"</?(?:math|b|i|u|sub|sup|del|mark|small|code|br|p|span)"
                  r"(?:\s+[A-Za-z_:][-\w:.]*(?:\s*=\s*(?:\"[^\"]*\"|'[^']*'|[^\s\"'=<>`]+))?)*\s*/?>", re.I)
_ENTITY = re.compile(r"&(?:(amp|lt|gt|quot|apos|nbsp)|#x([0-9A-Fa-f]{1,6})|#([0-9]{1,7}));")
_NAMED = {"amp": "&", "lt": "<", "gt": ">", "quot": '"', "apos": "'", "nbsp": "\u00a0"}


def html_text(html):
    """An Equation block's text from Marker's html: its tags removed (`_TAG`), trimmed, then the named and
    numeric character references decoded. Marker's recognizer can return several <math> elements with plain
    text between them ('… </math> (1)'); all of it is the equation's text, not only the first element.
    A '<' that starts no tag is the LaTeX's own: Marker's `fix_latex` un-escapes the recognizer's
    `&lt;` (ftfy, unescape_html=True), so Huang 2018 p8 (4) arrives as '<math>\\theta_1 < \\left| …
    < \\theta_2, </math> (4)', and stripping every '<[^>]+>' (as archon's `marker.rs` `strip_html` does
    with the html `equation_html` writes, escaped) kept only '\\theta_1  (4)'."""
    def dec(m):
        if m.group(1):
            return _NAMED[m.group(1)]
        try:
            cp = int(m.group(2), 16) if m.group(2) else int(m.group(3))
            return chr(cp) if cp else m.group(0)
        except (ValueError, OverflowError):
            return m.group(0)
    return _ENTITY.sub(dec, _TAG.sub("", html or "").strip())


def equation_html(latex):
    """The block html for a LaTeX text: one display <math> element, the text HTML-escaped, so the
    reader's strip-and-decode gives the LaTeX back exactly ('a < b > c' survives the tag strip)."""
    import html as html_mod  # noqa: PLC0415
    return '<math display="block">' + html_mod.escape(latex, quote=False) + "</math>"


def finish_equation(html, spans, numbers=(), italic_face=None, glyphs=None, right=None, stream=None):
    """After recognition: the block's text as the store reads it, prose the recognizer read into it
    (judged before any rewrite, which would hide it inside \\mathrm{}), and, when there is none, the
    LaTeX set in the PDF's style (`rewrite_latex`), without closing brackets the paper does not print
    (`unprinted_closers`, with the paper's glyphs in the box and `stream`, the page's) and laid out as the
    paper sets it (`layout_latex`). {latex_raw, latex_prelayout, latex, rewrites, notes, prose_raw}."""
    raw = html_text(html)
    prose = prose_runs(raw)
    if raw and not prose:
        styled, rewrites, notes = rewrite_latex(raw, spans, numbers, italic_face)
        styled, rw1, notes1 = unprinted_closers(styled, glyphs, stream, numbers)
        latex, rw2, notes2 = layout_latex(styled, numbers, glyphs, right)
        rewrites, notes = rewrites + rw1 + rw2, notes + notes1 + notes2
    else:
        styled, latex, rewrites, notes = raw, raw, [], []
    return {"latex_raw": raw, "latex_prelayout": styled, "latex": latex, "rewrites": rewrites, "notes": notes,
            "prose_raw": prose}


def _line_record(document, line):
    from marker.schema import BlockTypes  # noqa: PLC0415
    spans = [{"text": s.text, "font": s.font or "", "size": float(s.font_size or 0), "formats": list(s.formats or []),
              "weight": float(s.font_weight or 0), "bbox": list(s.polygon.bbox)}
             for s in line.contained_blocks(document, (BlockTypes.Span,))]
    return {"bbox": list(line.polygon.bbox), "spans": spans}
