"""One glyph read as its character twice."""

from __future__ import annotations

import re
import sys
from collections import defaultdict

from .glyph_tables import glyph_char, MEANINGLESS_GLYPH, _pair_word


# A font's ToUnicode map can give one glyph a Mathematical Alphanumeric Symbol twice: Adobe PDF Library (15.0 in
# InDesign, 21.7 in Word's PDFMaker) writes each such entry's UTF-16 surrogate pair twice ('<1D> <D835DC5DD835DC5D>',
# 𝑝𝑝), and in each font one entry also carries another glyph's letter (Erel 2022: the glyph its font names u1D702, 𝜂,
# mapped to 𝐴𝐴 like the glyph u1D434; Yang 2022: the 𝐶 of the label 'SCS' mapped to 𝑆𝑆 like the S). No two glyphs
# print a math letter twice; a real double letter ('𝑒𝑟𝑟𝑜𝑟') is two glyphs and is never touched.
MATH_ALNUM = range(0x1D400, 0x1D800)
DOUBLED_MATH_RE = re.compile(r"([\U0001D400-\U0001D7FF])\1")
_CMAP_HEX_RE = re.compile(r"<([0-9A-Fa-f\s]*)>")


def _utf16(hexstr):
    """The text of a CMap destination '<D835DC5D…>', or None when it is not UTF-16BE."""
    h = re.sub(r"\s", "", hexstr)
    try:
        return bytes.fromhex(h).decode("utf-16-be") if h and len(h) % 4 == 0 else None
    except (ValueError, UnicodeDecodeError):
        return None


def tounicode_map(cmap):
    """code -> text of a ToUnicode CMap's `bfchar` and `bfrange` entries (PDF 32000-1 9.10.3); a destination that is no
    UTF-16BE text is left out. A range's single destination counts up in its last UTF-16 unit."""
    out = {}
    for blk in re.findall(r"beginbfchar(.*?)endbfchar", cmap, re.S):
        toks = _CMAP_HEX_RE.findall(blk)
        for src, dst in zip(toks[0::2], toks[1::2]):
            t = _utf16(dst)
            if t is not None and re.sub(r"\s", "", src):
                out[int(re.sub(r"\s", "", src), 16)] = t
    for blk in re.findall(r"beginbfrange(.*?)endbfrange", cmap, re.S):
        for m in re.finditer(r"<([0-9A-Fa-f\s]+)>\s*<([0-9A-Fa-f\s]+)>\s*(\[[^\]]*\]|<[0-9A-Fa-f\s]*>)", blk):
            lo, hi, dst = int(re.sub(r"\s", "", m.group(1)), 16), int(re.sub(r"\s", "", m.group(2)), 16), m.group(3)
            if dst.startswith("["):
                for k, h in enumerate(_CMAP_HEX_RE.findall(dst)):
                    t = _utf16(h)
                    if t is not None:
                        out[lo + k] = t
                continue
            t = _utf16(dst[1:-1])
            if t is None or hi - lo > 0xFFFF:
                continue
            for k in range(hi - lo + 1):
                last = ord(t[-1]) + k
                if last <= 0xFFFF:
                    out[lo + k] = t[:-1] + chr(last)
    return out


def repair_doubled_glyphs(pdf_path, lines, stats, log=None):  # noqa: C901
    """poppler's TSV words with each glyph that the font's ToUnicode map reads as one Mathematical Alphanumeric Symbol
    twice ('𝐴𝐴𝑝𝑝2' for η²p, Erel 2022 p10) read as one character (hybrid engine, after `repair_glyph_maps`).

    Only a page where a poppler word holds a doubled math letter is read. The word's characters are paired with
    MuPDF's trace of the glyphs in its box (`_pair_word`). MuPDF reads the same map, and the copy it makes of a glyph's
    character carries no glyph id, so a glyph whose characters are one math letter repeated is the defect, and two
    glyphs that print the same letter are not. Such a glyph becomes one character, in this order: the font program's
    own name for it through the Adobe Glyph List ('u1D702' → 𝜂, route `name`); the font program's cmap (`cmap`); the
    map's letter, when the map gives it to this glyph alone in every font of the name on the page (the doubling is then
    the only defect, `map`). A glyph whose letter the map gives to another glyph too, and that the program does not
    name, cannot be known from the font: its characters stay as poppler printed them, counted (`doubled_glyphs_kept`)
    and said on stderr, as is a word whose characters do not pair with MuPDF's (`doubled_words_unpaired`). `log` (a
    list) gets one record per word touched or kept."""
    rows = [ln.rstrip("\n").split("\t") for ln in lines]
    words = [i for i, p in enumerate(rows) if len(p) == 12 and p[0] == "5" and DOUBLED_MATH_RE.search(p[11])]
    if not words:
        return lines
    import bisect  # noqa: PLC0415

    import pymupdf  # noqa: PLC0415
    doc = pymupdf.open(pdf_path)
    saved = pymupdf.TOOLS.unset_quad_corrections()   # character boxes with MuPDF's corrections, as `repair_glyph_maps`
    pymupdf.TOOLS.unset_quad_corrections(False)
    try:
        maps, programs, cmaps = {}, {}, {}

        def font_map(xref):
            if xref not in maps:
                kind, val = doc.xref_get_key(xref, "ToUnicode")
                maps[xref] = (tounicode_map(doc.xref_stream(int(val.split()[0])).decode("latin-1"))
                              if kind == "xref" else {})
            return maps[xref]

        def program(xref):
            if xref not in programs:
                buf = doc.extract_font(xref)[3]
                programs[xref] = pymupdf.Font(fontbuffer=buf) if buf else None
            return programs[xref]

        def program_cmap(xref):
            """glyph id -> the code points the program's cmap gives it (math letters only)."""
            if xref not in cmaps:
                f, rev = program(xref), defaultdict(set)
                for cp in (f.valid_codepoints() if f is not None else ()):
                    if cp in MATH_ALNUM:
                        rev[f.has_glyph(cp)].add(cp)
                cmaps[xref] = rev
            return cmaps[xref]

        def character(xrefs, gid, value):
            """(the glyph's character, route) or (None, why not)."""
            holders = [x for x in xrefs if value in font_map(x).values()]
            if not holders:
                return None, "no font of the name maps a glyph to it"
            names = set()
            for x in holders:
                f = program(x)
                names.add(pymupdf.mupdf.fz_get_glyph_name2(f.this, gid) if f is not None and gid >= 0 else None)
            name = names.pop() if len(names) == 1 else None
            ch = glyph_char(name) if name and not MEANINGLESS_GLYPH.fullmatch(name) else None
            if ch is not None and len(ch) == 1:
                return ch, "name"
            cps = {cp for x in holders for cp in program_cmap(x).get(gid, ())}
            if len(cps) == 1:
                return chr(cps.pop()), "cmap"
            if all(sum(1 for t in font_map(x).values() if t == value) == 1 for x in holders):
                return value[0], "map"
            return None, "the map gives the letter to another glyph too, and the font names neither"

        by_page = defaultdict(list)
        for i in words:
            by_page[int(rows[i][1]) - 1].append(i)
        for p0, todo in sorted(by_page.items()):
            page = doc[p0]
            by_name = defaultdict(list)
            for xref, _ext, _ftype, base, _n, _enc in page.get_fonts(full=False):
                by_name[re.sub(r"-Identity-[HV]$", "", base.split("+")[-1])].append(xref)
            rot = page.rotation_matrix if page.rotation else None
            chars, glyphs = [], []   # (font, unicode, glyph id, cx, cy, along, glyph); [font, glyph id, [unicode]]
            for span in page.get_texttrace():
                dx, dy = span["dir"]
                head, at = None, None
                for u, gid, _origin, bb in span["chars"]:
                    if gid >= 0 or head is None:   # a glyph id of -1: another character of the glyph before it
                        glyphs.append([span["font"], gid, []])
                        head = len(glyphs) - 1
                        r = pymupdf.Rect(bb) * rot if rot is not None else pymupdf.Rect(bb)
                        at = ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2)
                    glyphs[head][2].append(u)
                    # the glyph's other characters stand where it does (MuPDF gives them an empty box at its left edge,
                    # which is the right edge of the glyph before: Erel 2022 p10's 𝑝 after 𝜂)
                    cx, cy = at
                    chars.append((span["font"], u, gid, cx, cy, cx * dx + cy * dy + 1e-6 * len(glyphs[head][2]), head))
            chars.sort(key=lambda c: c[3])
            xs = [c[3] for c in chars]
            doubled = {g for g, (_f, _gid, us) in enumerate(glyphs)
                       if len(us) > 1 and len(set(us)) == 1 and us[0] in MATH_ALNUM}
            for i in todo:
                text = rows[i][11]
                x0, y0, w, h = map(float, rows[i][6:10])
                box = [x0, y0, x0 + w, y0 + h]

                def near(tol):
                    got = [c for c in chars[bisect.bisect_left(xs, x0 - tol):bisect.bisect_right(xs, x0 + w + tol)]
                           if y0 - 2 * tol <= c[4] <= y0 + h + 2 * tol]
                    return sorted(got, key=lambda c: c[5])
                # the glyphs centred in the word box, then with slack (a math font's tall box reaches the next line's
                # glyphs within a point: Yang 2022 p4's figure labels)
                pairs, whole = None, False
                for tol in (0.0, 0.3, 1.0):
                    pairs, whole = _pair_word(text, near(tol))
                    if pairs is not None and whole:
                        break
                if pairs is None or not whole:
                    stats["doubled_words_unpaired"] += 1
                    print(f"pdf-native: doubled glyphs p{p0 + 1}: the word {text!r} does not pair with MuPDF's glyphs; "
                          f"it is kept as poppler printed it", file=sys.stderr)
                    if log is not None:
                        log.append({"page": p0 + 1, "box": box, "before": text, "unpaired": True})
                    continue
                at = defaultdict(list)   # doubled glyph -> the word's positions that read it
                for k, c in pairs:
                    if c[6] in doubled:
                        at[c[6]].append(k)
                if not at:
                    continue   # every doubled letter of the word is two glyphs
                out, marks, kept = list(text), [], []
                for g, ks in sorted(at.items(), key=lambda kv: min(kv[1])):
                    font, gid, us = glyphs[g]
                    ks = sorted(ks)
                    value = chr(us[0]) * len(us)
                    if len(ks) != len(us) or "".join(text[k] for k in ks) != value:
                        ch, route = None, "its characters are not all in the word"
                    else:
                        ch, route = character(by_name.get(font, []), gid, value)
                    marks.append([value, font, gid, route if ch is not None else None, ch if ch is not None else route])
                    if ch is None:
                        stats["doubled_glyphs_kept"] += 1
                        kept.append((route, f"{value} ({font} glyph {gid})"))
                        continue
                    stats[f"doubled_glyphs_{route}"] += 1
                    out[ks[0]] = ch
                    for k in ks[1:]:
                        out[k] = ""
                for why in dict.fromkeys(w for w, _g in kept):
                    print(f"pdf-native: doubled glyphs p{p0 + 1}: in {text!r} kept as poppler printed them: "
                          f"{', '.join(g for w, g in kept if w == why)}: {why}", file=sys.stderr)
                new = "".join(out)
                rows[i][11] = new
                if log is not None:
                    log.append({"page": p0 + 1, "box": box, "before": text, "after": new, "glyphs": marks})
        return ["\t".join(p) + "\n" for p in rows]
    finally:
        pymupdf.TOOLS.unset_quad_corrections(saved)
        doc.close()
