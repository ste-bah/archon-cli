"""Broken glyph maps: rewriting a font's broken map before the text is read."""

from __future__ import annotations

import re
import sys
from collections import Counter, defaultdict

from .glyph_tables import (
    ADOBE_PUA, BAD_GLYPH, _decode_standard_order, glyph_char, GLYPH_TABLE, map_adobe_pieces, MEANINGLESS_GLYPH,
    _pair_word, _pdf_differences, _plain_char, SYMBOL_ENCODING,
)
from .mupdf_chars import ACCENT_COMBINING


def repair_glyph_maps(pdf_path, lines, stats, log=None):  # noqa: C901
    """Repair broken glyph maps in poppler's TSV words (hybrid engine). On pages where
    poppler printed a bad character, each word is paired with MuPDF's characters in its box, and a
    bad character becomes, in order: MuPDF's own character for that glyph; the Adobe Symbol
    encoding (U+F020-F0FF in a Symbol font); Adobe's extension pieces (U+F8E6-F8FE); the glyph's
    /Differences name; GLYPH_TABLE. The key is always the font and glyph, never the code alone (MTSYN
    \\x02 is ∥ in one subset and ′ in another). A font MuPDF cannot map either (every glyph U+FFFD)
    is read through the standard glyph order when at least two of its decoded words, and at least
    half, occur in the document's own text (Cheng 2024's figure labels in TrueType, Liebling 2014's
    copyright block in a CID Verdana); its bad characters in mixed words follow ('17\\x0f' → '17,').
    Anything else stays as poppler printed it. Each repair is counted by route; `log` (a list) gets
    one record per word touched."""
    rows = [ln.rstrip("\n").split("\t") for ln in lines]
    words = [i for i, p in enumerate(rows) if len(p) == 12 and p[0] == "5"]
    bad_pages = {int(rows[i][1]) - 1 for i in words if BAD_GLYPH.search(rows[i][11])}
    if not bad_pages:
        return lines
    saved = None
    try:
        import bisect  # noqa: PLC0415
        import unicodedata  # noqa: PLC0415

        import pymupdf  # noqa: PLC0415
        doc = pymupdf.open(pdf_path)
        # character boxes with MuPDF's ascender/descender corrections, whatever an earlier import
        # set (pymupdf4llm turns them off globally: a tall glyph's box then leaves the word box
        # it belongs to, and fewer words pair)
        saved = pymupdf.TOOLS.unset_quad_corrections()
        pymupdf.TOOLS.unset_quad_corrections(False)
        table = defaultdict(list)
        for (fam, key), ch in GLYPH_TABLE.items():
            table[key].append((fam, ch))
        font_info = {}  # xref -> (font type, /Differences)
        programs = {}  # xref -> the embedded font program, loaded once

        def program_name(xref, gid):
            """The font program's own name for a glyph (FreeType through MuPDF), or None."""
            if xref not in programs:
                try:
                    buf = doc.extract_font(xref)[3]
                    programs[xref] = pymupdf.Font(fontbuffer=buf) if buf else None
                except Exception:  # noqa: BLE001
                    programs[xref] = None
            if programs[xref] is None or gid < 0:
                return None
            try:
                return pymupdf.mupdf.fz_get_glyph_name2(programs[xref].this, gid) or None
            except Exception:  # noqa: BLE001
                return None

        found = []  # (row, page, pairs, whole_word, font name -> page font xrefs)
        for p0 in sorted(bad_pages):
            page = doc[p0]
            by_name = defaultdict(list)
            for xref, _ext, ftype, base, _n, _enc in page.get_fonts(full=False):
                if xref not in font_info:
                    font_info[xref] = (ftype, _pdf_differences(doc, xref))
                by_name[re.sub(r"-Identity-[HV]$", "", base.split("+")[-1])].append(xref)
            rot = page.rotation_matrix if page.rotation else None
            chars = []  # (font, unicode, gid, cx, cy, along)
            for span in page.get_texttrace():
                dx, dy = span["dir"]
                for u, gid, _origin, bb in span["chars"]:
                    r = pymupdf.Rect(bb) * rot if rot is not None else pymupdf.Rect(bb)
                    cx, cy = (r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2
                    chars.append((span["font"], u, gid, cx, cy, cx * dx + cy * dy))
            chars.sort(key=lambda c: c[3])
            xs = [c[3] for c in chars]
            for i in (w for w in words if int(rows[w][1]) - 1 == p0):
                text = rows[i][11]
                x0, y0, w, h = map(float, rows[i][6:10])
                has_bad = BAD_GLYPH.search(text)
                # MuPDF's characters centred in the word box: tight first (the next word's first
                # glyph can sit within a point of the box: Liebling 2014 'UbiComp' + ''14'), then
                # a point of slack
                def near(tol):
                    got = [c for c in chars[bisect.bisect_left(xs, x0 - tol):bisect.bisect_right(xs, x0 + w + tol)]
                           if y0 - 2 * tol <= c[4] <= y0 + h + 2 * tol]
                    return sorted(got, key=lambda c: c[5])
                wide = near(1.0)
                if not has_bad and not (wide and all(c[1] == 0xFFFD for c in wide)):
                    continue
                pairs, whole = _pair_word(text, near(0.3))
                if pairs is None:
                    pairs, whole = _pair_word(text, wide)
                if pairs is None:
                    if has_bad:
                        # Adobe's extension pieces are the same glyph in every font, so they need no
                        # pairing (tall bracket and brace pieces set apart from poppler's words)
                        fixed, adobe = map_adobe_pieces(text)
                        if adobe:
                            rows[i][11] = fixed
                            stats["glyphs_repaired_adobe"] += len(adobe)
                            stats["glyphs_repaired_adobe_unpaired"] += len(adobe)
                            if log is not None:
                                log.append({"page": p0 + 1, "box": [x0, y0, x0 + w, y0 + h], "before": text, "after": fixed,
                                            "chars": [[o, "", "", "adobe", chr(ADOBE_PUA[o])] for o in adobe]})
                            text = fixed
                        left = len(BAD_GLYPH.findall(text))
                        stats["glyphs_unpaired"] += left
                        if log is not None and left:
                            log.append({"page": p0 + 1, "box": [x0, y0, x0 + w, y0 + h], "before": text, "unpaired": True})
                    continue
                found.append((i, p0, pairs, whole, by_name))
        # fonts MuPDF cannot map either: accept the standard glyph order where the decoded words
        # are the document's own words
        # a word paired glyph for glyph whose unmapped glyphs (U+FFFD in MuPDF) decode: the fonts of
        # those glyphs are judged by the words they appear in (Liebling's 'UbiComp' in a CID
        # Verdana Italic, "'14 Adjunct" mixing it with the regular face)
        cand = {}  # row -> (decoded word, fonts of its unmapped glyphs)
        for i, _p0, pairs, whole, _bn in found:
            ff = {k: c[0] for k, c in pairs if c[1] == 0xFFFD}
            if not whole or not ff:
                continue
            out = list(rows[i][11])
            for k in ff:
                out[k] = _decode_standard_order(out[k]) or ""
            if all(out[k] for k in ff):
                cand[i] = ("".join(out), set(ff.values()))
        vocab = {t.lower() for i in words if i not in cand for t in re.findall(r"[A-Za-z]{3,}", rows[i][11])}
        font_toks, font_hits, all_hits = Counter(), Counter(), 0
        for i, (dec, fonts) in cand.items():
            toks = [t.lower() for t in re.findall(r"[A-Za-z]{3,}", dec)]
            hits = sum(t in vocab for t in toks)
            all_hits += hits
            for f in fonts:
                font_toks[f] += len(toks)
                font_hits[f] += hits
        accepted = {f for f in font_toks if font_hits[f] >= 1 and font_hits[f] >= 0.5 * font_toks[f]} if all_hits >= 2 else set()
        decoded = {i: dec for i, (dec, fonts) in cand.items() if fonts <= accepted}
        results = {}  # row -> [pieces (one per character of poppler's word), marks, page]
        accents = []  # (row, index, centre x, centre y, page) of repaired spacing accents
        for i, p0, pairs, _whole, by_name in found:
            text = rows[i][11]
            if i not in decoded and not BAD_GLYPH.search(text):
                continue
            if i in decoded:
                results[i] = [[decoded[i]], [[ord(ch), "standard-order"] for ch in text], p0]
                stats["words_decoded_standard_order"] += 1
            else:
                out, marks = list(text), []
                for k, (font, u, gid, cx, cy, _along) in pairs:
                    p = text[k]
                    if not BAD_GLYPH.match(p):
                        continue
                    o = ord(p)
                    xrefs = by_name.get(re.sub(r"-Identity-[HV]$", "", font), [])
                    ftypes = {font_info[x][0] for x in xrefs}
                    # the glyph's name: the font program's own for the glyph drawn (Elsevier's
                    # AdvP fonts re-encode per document: 'C6' is ± at code 6 in one paper and at
                    # another code in the next), else the font dictionary's /Differences for the
                    # code (poppler may print a 'C22' glyph as \x16 instead of its code, so the
                    # program name comes first when it says something); unused when fonts disagree
                    pnames = {program_name(x, gid) for x in xrefs}
                    dnames = {font_info[x][1].get(o) for x in xrefs} if o < 256 else set()
                    pname = pnames.pop() if len(pnames) == 1 else None
                    dname = dnames.pop() if len(dnames) == 1 else None
                    name = pname if pname and not MEANINGLESS_GLYPH.fullmatch(pname) else (dname or pname)
                    if o >= 0xE000:
                        key = f"u{o:04X}"
                    elif name and not re.fullmatch(r"cid\d+", name):
                        key = name
                    else:
                        key = f"cid{o}" if ftypes == {"Type0"} else f"code{o}"
                    ch, route = None, None
                    if _plain_char(u) and u != o:
                        ch, route = chr(u), "mupdf"
                    elif 0xF020 <= o <= 0xF0FF and "symbol" in font.lower() and o - 0xF000 in SYMBOL_ENCODING:
                        ch, route = chr(SYMBOL_ENCODING[o - 0xF000]), "symbol"
                    elif o in ADOBE_PUA:
                        ch, route = chr(ADOBE_PUA[o]), "adobe"
                    elif glyph_char(name):
                        ch, route = glyph_char(name), "name"
                    elif font in accepted and _decode_standard_order(p):
                        ch, route = _decode_standard_order(p), "standard_order"
                    else:
                        ch = next((c for fam, c in table.get(key, []) if font.endswith(fam)), None)
                        route = "table" if ch is not None else None
                    marks.append([o, font, key, route, ch])
                    if ch is None:
                        stats["glyphs_unknown"] += 1
                        continue
                    stats[f"glyphs_repaired_{route}"] += 1
                    out[k] = ch
                    if (ch in ACCENT_COMBINING or ch == "°") and route in ("mupdf", "table"):
                        # a text accent; TeX's wide accents (tildewide over an expression) stay put.
                        # Advent's ° is also the ring of å (Melby-Lervåg): it joins a letter only
                        # when it sits over one, and stays a degree sign after a number
                        accents.append((i, k, cx, cy, p0))
                # a combining mark (MuPDF's vector arrow ⃗ drawn before its letter) follows its base
                def mark(s):
                    return len(s) == 1 and unicodedata.combining(s) > 0
                for k in range(len(out) - 1):
                    if out[k] != text[k] and mark(out[k]) and not mark(out[k + 1]):
                        out[k], out[k + 1] = out[k + 1], out[k]
                results[i] = [out, marks, p0]
        # a repaired spacing accent joins the letter under it as a combining mark, and the words
        # poppler split at the accent join again ('Jau\x02' + 'sovec' → 'Jaušovec'; Scheffé's
        # acute is a word of its own over the 'e' of 'Scheff' + 'e')
        page_rows = defaultdict(list)
        for j in words:
            page_rows[int(rows[j][1]) - 1].append(j)
        targets = set()
        for i, k, cx, cy, p0 in accents:
            ring = results[i][0][k] == "°"
            best = None
            for j in page_rows[p0]:
                x0, y0, w, h = map(float, rows[j][6:10])
                if j != i and w > 0 and x0 <= cx <= x0 + w and y0 - 0.6 * h <= cy <= y0 + (0.45 if ring else 1) * h:
                    if best is None or abs(cy - y0 - h / 2) < best[0]:
                        best = (abs(cy - y0 - h / 2), j, x0, w)
            if best is None:
                continue
            _d, j, x0, w = best
            pieces = results.setdefault(j, [list(rows[j][11]), [], p0])[0]
            if len(pieces) != len(rows[j][11]):
                continue  # a word decoded whole
            pos = min(len(pieces) - 1, int((cx - x0) / w * len(pieces)))
            if not pieces[pos][-1:].isalpha():
                continue
            mark = "̊" if ring else ACCENT_COMBINING[results[i][0][k]]
            pieces[pos] += mark
            results[j][1].append([ord(results[i][0][k]), "", "accent", "accent", mark])
            results[i][0][k] = ""
            targets.add(j)
            stats["accents_attached"] += 1
        final = {i: "".join(r[0]) for i, r in results.items()}

        def box(n):
            x0, y0, w, h = map(float, rows[n][6:10])
            return x0, y0, x0 + w, y0 + h

        def neighbour(j, step):  # the next word on the page in poppler's order, past emptied rows
            n = j + step        # and the paragraph, block and line rows between two lines
            while 0 <= n < len(rows) and len(rows[n]) == 12 and rows[n][0] != "1" and rows[n][1] == rows[j][1]:
                if rows[n][0] == "5" and final.get(n, rows[n][11]):
                    return n
                n += step
            return None

        for j in sorted(targets):
            final[j] = unicodedata.normalize("NFC", final[j])
            holder = j  # the row that holds the target's text after a join to its left
            for step in (-1, 1):  # a touching word on the same line (poppler may number it apart) joins
                n = neighbour(holder if step < 0 else j, step)
                if n is None:
                    continue
                a, b = (n, holder) if step < 0 else (holder, n)
                (ax0, ay0, ax1, ay1), (bx0, by0, bx1, by1) = box(a), box(b)
                h = min(ay1 - ay0, by1 - by0)
                # side by side: the right word starts where the left one ends, overlapping it at
                # most by the accent's width (Castrill|ón 4.2 pt), never a line start poppler
                # listed after the end of the line (Romeas p3 'd’Éthique' … 'evaluated')
                if min(ay1, by1) - max(ay0, by0) < 0.5 * h or not (bx0 > ax0 and -0.8 * h <= bx0 - ax1 <= 0.1 * h):
                    continue
                ta, tb = final.get(a, rows[a][11]), final.get(b, rows[b][11])
                final[a], final[b] = ta + tb, ""
                rows[a][8] = f"{max(ax1, bx1) - ax0:.2f}"
                results.setdefault(a, [[ta], [], results[j][2]])
                results.setdefault(b, [[tb], [], results[j][2]])
                holder = a
                stats["words_joined_at_accent"] += 1
        for i, (_pieces, marks, p0) in sorted(results.items()):
            text, new = rows[i][11], final.get(i, rows[i][11]).strip(" ")
            if new != text:
                rows[i][11] = new
            if log is not None:
                x0, y0, w, h = map(float, rows[i][6:10])
                log.append({"page": p0 + 1, "box": [x0, y0, x0 + w, y0 + h], "before": text, "after": new, "chars": marks})
        return ["\t".join(p) + "\n" for p in rows]
    except Exception as e:  # noqa: BLE001 — a repair never costs the document its text
        stats["glyph_repair_failed"] += 1
        print(f"pdf-native: glyph repair failed: {type(e).__name__}: {e}", file=sys.stderr)
        return lines
    finally:
        if saved is not None:  # the layout step keeps its own setting
            import pymupdf  # noqa: PLC0415
            pymupdf.TOOLS.unset_quad_corrections(saved)
