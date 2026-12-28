"""Equation boxes: trimmed of prose before recognition; the fonts and glyph slants they are read with."""

import re


# Bumped whenever the trim or the rewrites change: an equation cache built with another recipe is stale.
# v8: a '<' in the LaTeX is kept (`html_text`); a closing bracket the paper does not print is dropped
# (`unprinted_closers`); Libertine's and Biolinum's italic faces count as italic (`ITALIC_FONT`).
EQUATION_RECIPE = "eta126-v8"
# The equations of the last conversion, keyed by block id: layout box, trimmed box, the lines cut away,
# the LaTeX before and after the rewrites, and every rewrite.
EQUATIONS = {}

_WORD = re.compile(r"[^\W\d_]{2,}")
_LETTER_RUN = re.compile(r"[A-Za-z]{2,}")
_NUMBER_LINE = re.compile(r"^\s*\((\d{1,3}[a-z]?)\)[,.]?\s*$")
# Linux Libertine and Biolinum name their italics with a final I (Huang 2018 p8: newtxmath's maths italic
# LinLibertineI, I7, I5, bold italic LinLibertineZI, text italic LinLibertineTI; LinLibertineT is the roman)
ITALIC_FONT = re.compile(r"Italic|Oblique|-It\b|Ital|CMMI|CMBXTI|CMTI|MTMI|RMTMI|Lin(?:Libertine|Biolinum)[A-Z]*I\d*$", re.I)
SYMBOL_FONT = re.compile(r"CMSY|CMEX|MSAM|MSBM|MTSY|MTEX|Symbol|Math", re.I)
BLACKBOARD_FONT = re.compile(r"MSBM|BBold|DSRom|Blackboard|DoubleStruck|bbm", re.I)
DOUBLE_STRUCK = re.compile("[\U0001D538-\U0001D56B\u2102\u210D\u2115\u2119\u211A\u211D\u2124]")
UPRIGHT_CMDS = {"text", "mathrm", "operatorname", "rm", "textrm", "mbox", "mathbf", "textbf", "mathsf", "textsf",
                "mathtt", "texttt", "bf", "boldsymbol", "bm"}
# letters in these groups are styled already (not bare maths italic): a calligraphic K is never wrapped
STYLED_CMDS = UPRIGHT_CMDS | {"mathcal", "mathscr", "mathfrak", "mathbb", "mathit", "pmb"}
OPERATORS = {"arctan", "arcsin", "arccos", "sin", "cos", "tan", "log", "ln", "exp", "max", "min", "arg", "lim", "sup",
             "inf", "det", "Pr"}
# arguments that are names, not maths: \begin{bmatrix}, \tag{3}, \label{eq:1}
_NAME_ARG = re.compile(r"\\(?:begin|end|tag|label|ref|eqref)\s*\{[^{}]*\}")


def base_font(name):
    """A font name without its subset prefix: 'ABCDEF+URWPalladioL-Roma' → 'URWPalladioL-Roma'."""
    name = name or ""
    return name.split("+", 1)[1] if len(name) > 7 and name[6] == "+" else name


def body_font(spans):
    """(font, size) that sets the most characters: the document's body text."""
    from collections import Counter  # noqa: PLC0415
    c = Counter()
    for s in spans:
        c[(base_font(s["font"]), round(s["size"], 1))] += len(s["text"].strip())
    return c.most_common(1)[0][0] if c else ("", 0.0)


def prose_words(line, body):
    """Words (2+ letters) a line sets in the body font: font name and size within 6 %."""
    font, size = body
    return sum(len(_WORD.findall(s["text"])) for s in line["spans"]
               if base_font(s["font"]) == font and abs(s["size"] - size) <= max(0.6, 0.06 * size))


def _overlap(a0, a1, b0, b1):
    return max(0.0, min(a1, b1) - max(a0, b0))


KEEP_EQ_LINE = 0.75  # a cut may take at most a quarter of an equation line's height
# big delimiters and radicals: pdftext boxes their glyphs at the height of the whole display
EXTENSION_FONT = re.compile(r"CMEX|Extension|MTEX|Euclid.?Extra|esint", re.I)


def ink_box(line):
    """A line's vertical extent from its text spans, leaving out big-delimiter glyphs (CMEX10 braces
    are boxed 35 pt tall in Chen 2022, the height of the whole display) and empty spans (pdftext's
    newline marks). Sizes are not used: pdftext reports 1.0 for every span of Zhu 2025 and Sala 2019.
    None when nothing is left (a line of delimiters only). Spans without a box fall back to the line's."""
    ys = [(sp["bbox"][1], sp["bbox"][3]) for sp in line["spans"]
          if sp.get("bbox") and sp["text"].strip() and not EXTENSION_FONT.search(base_font(sp["font"]))]
    if not ys:
        return None if any(sp.get("bbox") for sp in line["spans"]) else (line["bbox"][1], line["bbox"][3])
    return min(y for y, _ in ys), max(y for _, y in ys)


def trim_equation_box(box, lines, body, others=()):
    """The equation box cut back from the prose lines it touches, and from the lines of a
    neighbouring equation (`others`: the page's other equation boxes). A prose line has 3 or more
    words in the body font. A line belongs to a neighbouring equation when that equation's box holds
    more of it than this box does, or as much with its centre nearer: Chen 2022 p18's box of (27) took in two thirds of the line of (28),
    and the recognizer read that line into (27) with its first letter cut off. A prose line whose centre lies above the centres of all the equation's own
    lines (the non-prose lines mostly inside the box) moves the box's top down to its bottom; one below
    them moves the box's bottom up to its top. Equation lines are measured by `ink_box`, not by
    pdftext's line box: a big delimiter's box (Chen 2022 p17 (4): CMEX10 braces, 570–606) runs into the
    prose line below (598.6). The cut keeps at least KEEP_EQ_LINE of every equation line's height; an
    equation line mostly past the cut (Sala 2019 p15) moves the cut to that line's edge. Returns the
    new box, the lines cut away (kind 'prose' or 'equation'), and a note when the box holds no
    equation line or a line to cut sits beside the equation."""
    x0, y0, x1, y1 = box

    def share(ln, b):
        lx0, ly0, lx1, ly1 = ln["bbox"]
        return (_overlap(ly0, ly1, b[1], b[3]) / max(ly1 - ly0, 0.1)) * (_overlap(lx0, lx1, b[0], b[2]) / max(lx1 - lx0, 0.1))

    touched, eq = [], []
    for ln in lines:
        lx0, ly0, lx1, ly1 = ln["bbox"]
        oy, ox = _overlap(ly0, ly1, y0, y1), _overlap(lx0, lx1, x0, x1)
        if oy <= 0 or ox <= 0:
            continue
        iy, ix = oy / max(ly1 - ly0, 0.1), ox / max(lx1 - lx0, 0.1)
        if iy * ix < 0.02:
            continue
        mine, cy = iy * ix, (ly0 + ly1) / 2

        def closer(o):
            return abs(cy - (o[1] + o[3]) / 2) < abs(cy - (y0 + y1) / 2)
        # a neighbour's line: its box holds more of the line, or as much and its centre is nearer
        # (Chen 2022 p18: '… ]) ⊤ ] (28)' lies wholly inside the boxes of (27) and (28))
        theirs = any(share(ln, o) >= 0.5 and (share(ln, o) > mine + 0.05 or (share(ln, o) >= mine - 0.05 and closer(o)))
                     for o in others)
        if prose_words(ln, body) >= 3:
            touched.append((ln, "prose"))
        elif theirs:
            touched.append((ln, "equation"))
        elif iy >= 0.5 and ix >= 0.5:
            eq.append(ln)
    if not touched:
        return list(box), [], None
    if not eq:
        return list(box), [], "no equation line in the box"
    inks = [b for b in (ink_box(ln) for ln in eq) if b]
    if not inks:
        return list(box), [], "no equation text line in the box"
    centres = [(a + b) / 2 for a, b in inks]
    lo, hi = min(centres), max(centres)
    ny0, ny1, cut, note = y0, y1, [], None
    for ln, kind in touched:
        ib = ink_box(ln) if kind == "equation" else None
        ly0, ly1 = ib if ib else (ln["bbox"][1], ln["bbox"][3])
        cy = (ly0 + ly1) / 2
        text = " ".join(s["text"] for s in ln["spans"]).strip()
        if cy < lo:
            ny0, side = max(ny0, ly1), "top"
        elif cy > hi:
            ny1, side = min(ny1, ly0), "bottom"
        else:
            note, side = f"a {'prose' if kind == 'prose' else 'neighbouring equation'} line beside the equation", "beside"
        cut.append({"text": text[:120], "bbox": [round(v, 2) for v in ln["bbox"]], "side": side, "kind": kind})
    # never take more than a quarter of an equation line: move the cut back to that line's edge
    for _ in range(len(inks)):
        moved = False
        for ly0, ly1 in inks:
            h = max(ly1 - ly0, 0.1)
            if ny1 < ly1 and (ny1 - ly0) / h < KEEP_EQ_LINE and ny1 > y0:
                ny1, moved = min(y1, ly1), True
            if ny0 > ly0 and (ly1 - ny0) / h < KEEP_EQ_LINE and ny0 < y1:
                ny0, moved = max(y0, ly0), True
        if not moved:
            break
    if ny1 - ny0 < 2.0:
        return list(box), cut, "trim would leave no box"
    return [x0, ny0, x1, ny1], cut, note


def upright_mask(latex):
    """For each character of the LaTeX, whether it sits in a styled group rather than bare maths
    italic: \\text{..}, \\mathrm{..}, \\operatorname{..}, bold, \\rm{..} or the rest of a group opened by
    {\\rm .., \\mathcal{..} and the other alphabets; and the arguments of \\begin, \\end, \\tag and
    \\label, which are names."""
    mask, stack, pending, i = [False] * len(latex), [], False, 0
    for m in _NAME_ARG.finditer(latex):
        for k in range(m.start(), m.end()):
            mask[k] = True
    names = mask[:]
    while i < len(latex):
        m = re.match(r"\\([A-Za-z]+)", latex[i:]) if latex[i] == "\\" else None
        if m:
            cmd, j = m.group(1), i + len(m.group(0))
            nxt = latex[j:].lstrip(" ")
            if cmd in ("rm", "bf") and not nxt.startswith("{") and stack:
                stack[-1] = True
            elif cmd in STYLED_CMDS:
                pending = True
            for k in range(i, j):
                mask[k] = names[k] or bool(stack and stack[-1])
            i = j
            continue
        if latex[i] == "{":
            stack.append(pending or bool(stack and stack[-1]))
            pending = False
        elif latex[i] == "}" and stack:
            stack.pop()
        mask[i] = names[i] or bool(stack and stack[-1])
        i += 1
    return mask


def bare_spots(word, latex, mask=None):
    """Where the LaTeX sets a letter run as bare maths letters (italic): not part of a command name,
    not inside an upright group."""
    mask = upright_mask(latex) if mask is None else mask
    return [m.start() for m in re.finditer(r"(?<![A-Za-z\\])" + re.escape(word) + r"(?![A-Za-z])", latex)
            if not mask[m.start()]]


def latex_style(word, latex):
    """How the LaTeX sets a letter run: 'upright', 'italic' (bare letters in maths), or 'absent'."""
    if word in OPERATORS and re.search(r"\\" + word + r"(?![A-Za-z])", latex):
        return "upright"
    spots = [m.start() for m in re.finditer(r"(?<![A-Za-z\\])" + re.escape(word) + r"(?![A-Za-z])", latex)]
    if not spots:
        return "absent"
    mask = upright_mask(latex)
    return "upright" if any(mask[s] for s in spots) else "italic"


def prose_runs(latex):
    """Three or more plain words in a row outside \\text{}: prose read into the equation."""
    t = re.sub(r"\\(text|mathrm|textrm|mbox|operatorname)\s*\{[^{}]*\}", " ", latex)
    return [m.group(0) for m in re.finditer(r"(?<![\\A-Za-z])(?:[A-Za-z]{2,}\s+){2,}[A-Za-z]{2,}", t)]


def _italic_span(s):
    """Italic by the font (name or flags), or drawn slanted: Sala 2019 skews a regular font (Memento,
    skew 0.34 in pdfium's text matrix), which reads as italic on the page."""
    return ("italic" in (s.get("formats") or ()) or bool(ITALIC_FONT.search(base_font(s["font"])))
            or bool(s.get("slanted")))


SLANT = 0.1  # tan of a glyph's skew above which a letter reads as italic


def page_glyphs(filepath, page_ids):
    """{page id: [(x0, y0, x1, y1, char, skew, size)]} for the glyphs of those pages, in pdftext's
    coordinates (the ones Marker's spans carry), with pdftext's loose boxes. From pdfium's text matrix:
    the skew (c/d) and the size: the font size times d, the matrix's vertical scale (Chen 2022 sets
    10 pt and 7 pt with d = 1, Zhu 2025 sets size 1 with d ≈ 10). Box heights do not follow the size:
    Chen 2022's CMSY7 superscript minus is boxed taller than its main-size '='. A turned glyph
    (b ≠ 0) is left out. pdftext reads the same characters with the same boxes; it drops the matrix."""
    import pypdfium2 as pdfium  # noqa: PLC0415
    import pypdfium2.raw as pdfium_c  # noqa: PLC0415
    from pdftext.pdf.chars import get_chars  # noqa: PLC0415
    from pdftext.pdf.utils import flatten  # noqa: PLC0415
    out = {}
    doc = pdfium.PdfDocument(filepath)
    try:
        for pid in page_ids:
            page = doc.get_page(pid)
            try:
                flatten(page)
                page = doc.get_page(pid)
            except Exception:  # noqa: BLE001 — as pdftext: a page that cannot be flattened is read as it is
                pass
            tp = page.get_textpage()
            rot = 0
            try:
                rot = page.get_rotation()
            except Exception:  # noqa: BLE001
                pass
            res = []
            for c in get_chars(tp, page.get_bbox(), rot):
                if not c["char"].strip():
                    continue
                m = pdfium_c.FS_MATRIX()
                pdfium_c.FPDFText_GetMatrix(tp, c["char_idx"], m)
                # pdfium's char angle is no guide: it reports Sala's skewed but unturned glyphs as 0.33 rad
                if not m.d or abs(m.b) > 0.01 * max(abs(m.a), 1e-6):
                    continue
                bb = c["bbox"].bbox if hasattr(c["bbox"], "bbox") else c["bbox"]
                res.append((*bb, c["char"], abs(m.c / m.d), abs(m.d) * float((c.get("font") or {}).get("size") or 1.0)))
            out[pid] = res
    finally:
        doc.close()
    return out


def glyph_slants(filepath, page_ids):
    """{page id: [(x0, y0, x1, y1, skew)]} for the letters of those pages (`page_glyphs`)."""
    return {pid: [(g[0], g[1], g[2], g[3], g[5]) for g in gs if g[4].isalpha()]
            for pid, gs in page_glyphs(filepath, page_ids).items()}


def mark_slanted(spans, letters):
    """Set span['slanted'] from the skew of the letters whose centres fall in the span's box (median)."""
    for s in spans:
        b = s.get("bbox")
        if not b:
            continue
        sk = sorted(k for x0, y0, x1, y1, k in letters
                    if b[0] - 0.5 <= (x0 + x1) / 2 <= b[2] + 0.5 and b[1] - 0.5 <= (y0 + y1) / 2 <= b[3] + 0.5)
        s["slanted"] = bool(sk) and sk[len(sk) // 2] >= SLANT
