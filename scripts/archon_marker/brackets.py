"""Brackets the paper leaves open."""

import re

from .text_patches import _high, _low
from .equation_boxes import _NAME_ARG, _overlap


# ---- brackets the paper leaves open

_CLOSERS = {")": "(", "]": "["}
_BRACKET_CONTEXT = 6   # letters before the opening bracket that, with what it encloses, locate a closer in the paper
# delimiters set by a sizing command: the paper draws them as big glyphs, which a PDF often maps to other characters
# (Chen 2022's CMEX10 '[' reads as '[', its ']' does not), so they are never compared, counted or removed
_SIZED = {"left", "right", "middle", "big", "Big", "bigg", "Bigg", "bigl", "bigr", "Bigl", "Bigr", "biggl", "biggr",
          "Biggl", "Biggr", "bigm", "Bigm", "biggm", "Biggm"}
# what may follow an unclosed bracket's content on the paper and still be read as text, not as a closing delimiter
_READABLE = set("=+-,.;:/<>|*") | {"\u2212", "\u00b7", "\u00d7"}


def _plain_char(ch):
    return ch.isascii() and (ch.isalnum() or ch in "()[]")


def paper_plain(glyphs):
    """[(char, glyph index)] of the ASCII letters, digits and round and square brackets the glyphs print, in their
    order (pdftext's, the page's content stream), each folded by NFKC first: Cambria Math's 𝑚 is m, ℎ is h.
    `page_glyphs` gives a character above U+FFFF as its two UTF-16 halves (pdftext's own `get_chars`, which
    the patch does not reach): they are joined here, and the index is the second half's."""
    import unicodedata  # noqa: PLC0415
    out, k = [], 0
    while k < len(glyphs):
        c, last = glyphs[k][4], k
        if len(c) == 1 and _high(c) and k + 1 < len(glyphs) and len(glyphs[k + 1][4]) == 1 and _low(glyphs[k + 1][4]):
            c, last = chr(0x10000 + ((ord(c) - 0xD800) << 10) + (ord(glyphs[k + 1][4]) - 0xDC00)), k + 1
        out.extend((ch, last) for ch in unicodedata.normalize("NFKC", c) if _plain_char(ch))
        k = last + 1
    return out


def latex_plain(latex):
    """[(char, position)] of the ASCII letters, digits and round and square brackets the LaTeX prints: command
    names, escaped characters (\\{, \\,), the arguments of \\tag, \\label, \\begin and \\end, and the delimiter after
    a sizing command (\\left( … \\right], \\big)) are left out."""
    names = [False] * len(latex)
    for m in _NAME_ARG.finditer(latex):
        for k in range(m.start(), m.end()):
            names[k] = True
    out, i = [], 0
    while i < len(latex):
        if latex[i] == "\\":
            m = re.match(r"\\(?:([A-Za-z]+)|.)", latex[i:], re.S)
            i += len(m.group(0)) if m else 1
            if m and m.group(1) in _SIZED:
                d = re.match(r"\s*(\\[A-Za-z]+|\\.|.)", latex[i:], re.S)
                i += len(d.group(0)) if d else 0
            continue
        if not names[i] and _plain_char(latex[i]):
            out.append((latex[i], i))
        i += 1
    return out


def _drop_last(seq, s):
    """`seq` ([(char, key)]) without the last run whose characters spell `s`."""
    text = "".join(c for c, _ in seq)
    k = text.rfind(s)
    return seq if k < 0 else seq[:k] + seq[k + len(s):]


def _after(last, pool):
    """The glyphs of `pool` that follow `last` on its line: starting within 1.5 of its heights after its right
    edge, and sharing at least half of the smaller one's height with it."""
    h = max(last[3] - last[1], 0.1)
    return [g for g in pool if g is not last and last[2] - 0.5 <= g[0] <= last[2] + 1.5 * h
            and _overlap(g[1], g[3], last[1], last[3]) >= 0.5 * min(h, max(g[3] - g[1], 0.1))]


def _readable(ch):
    import unicodedata  # noqa: PLC0415
    if len(ch) == 1 and (_high(ch) or _low(ch)):          # half of a maths letter above U+FFFF (Cambria Math, STIX)
        return True
    c = unicodedata.normalize("NFKC", ch)
    return bool(c) and all((x.isascii() and x.isalnum()) or x in _READABLE for x in c)


def unprinted_closers(latex, glyphs, stream=None, numbers=()):
    """The LaTeX without the closing brackets the paper does not print: Juantorena 2023 p7 (1) prints
    'PhysicalDistance(mm' and the recognizer wrote 'PhysicalDistance(mm)'. Plain brackets only: one set by a
    sizing command (\\left, \\right, \\big…) is never counted or touched (`latex_plain`). Only where the paper's
    own text in the box leaves brackets open: it has as many opening brackets of the kind as the LaTeX, fewer
    closing ones than opening ones, and fewer than the LaTeX (the equation number '(n)' left out of both). A
    LaTeX closer is the paper's missing one when what leads up to it (up to `_BRACKET_CONTEXT` letters before
    its opening bracket, and everything it encloses) occurs exactly once in the paper and once in the LaTeX,
    and the paper does not follow it with that closer: not in the box, not as the next glyph of the page's
    content stream (`stream`; the box may end before a printed closer), and nothing on its line right after it
    but readable text (letters, digits, + − = , and the like: `_after`, `_readable`); any other glyph there
    may be a big closer the PDF maps to another character, and the closer is then kept and noted. One that
    follows another command is kept and noted. At most as many as the paper lacks. Returns (latex, rewrites,
    notes)."""
    glyphs = list(glyphs or [])
    paper, lat = paper_plain(glyphs), latex_plain(latex)
    for n in dict.fromkeys(numbers):
        paper, lat = _drop_last(paper, "(" + n + ")"), _drop_last(lat, "(" + n + ")")
    ptext, ltext = "".join(c for c, _ in paper), "".join(c for c, _ in lat)
    pool = list(stream) if stream is not None else glyphs
    cuts, rewrites, notes = [], [], []
    for close, open_ in _CLOSERS.items():
        pc, po, lc, lo = ptext.count(close), ptext.count(open_), ltext.count(close), ltext.count(open_)
        if not (po == lo and pc < po and pc < lc):
            continue
        budget, found, stack, n_notes, printed = min(lc - pc, po - pc), 0, [], len(notes), 0
        for k, ch in enumerate(ltext):
            if ch == open_:
                stack.append(k)
                continue
            if ch != close or not stack or found == budget:
                continue
            j = stack.pop()
            ctx = ltext[max(0, j - _BRACKET_CONTEXT):k]
            if k - j < 2:                                  # '()' encloses nothing to find it by
                continue
            hits = [m.start() for m in re.finditer("(?=" + re.escape(ctx) + ")", ptext)]
            if len(hits) != 1 or len(re.findall("(?=" + re.escape(ctx) + ")", ltext)) != 1:
                continue
            end = hits[0] + len(ctx)
            if end < len(ptext) and ptext[end] == close:
                printed += 1
                continue                                   # printed in the box
            last = glyphs[paper[end - 1][1]]
            if stream is not None:
                at = next((i for i, g in enumerate(stream) if g is last or g == last), None)
                if at is not None and at + 1 < len(stream) and stream[at + 1][4] == close:
                    printed += 1
                    continue                               # printed just past the box
            follows = _after(last, pool)
            if any(g[4] == close for g in follows):
                printed += 1
                continue                                   # printed on its line, out of stream order
            odd = sorted({g[4] for g in follows if not _readable(g[4])})
            if odd:
                notes.append({"kind": "bracket-not-printed-unsure", "bracket": close, "after": ctx, "follows": odd})
                continue
            pos = lat[k][1]
            before = re.search(r"\\([A-Za-z]+)\s*$", latex[:pos])
            if before:
                notes.append({"kind": "bracket-not-printed-left", "bracket": close, "after": ctx, "command": before.group(1)})
                continue
            cuts.append((pos, close, ctx))
            found += 1
        if not found and not printed and len(notes) == n_notes:
            notes.append({"kind": "bracket-not-printed-unlocated", "bracket": close, "paper": [po, pc], "latex": [lo, lc]})
    for pos, close, ctx in sorted(cuts, reverse=True):
        latex = latex[:pos] + latex[pos + 1:]
        rewrites.append({"kind": "bracket-not-printed", "bracket": close, "after": ctx})
    rewrites.reverse()
    return latex, rewrites, notes
