"""Section headings: the PDF's outline first, the paper's own heading styles where it is silent."""

from __future__ import annotations

import re
from collections import Counter, defaultdict

from .common import _block_from_lines, CAPTION_LABEL_RE, CAPTION_RE, figure_box_of, MATH_FONT_RE, _visual_lines
from .heading_styles import (
    AFFILIATION_RE, body_style, _despaced, DOTTED_HEADING_RE, _face, heading_key, HEADING_MARKS, HEADING_MAX_WORDS,
    is_section_name, _join_heading_numbers, MAX_HEADING_LEVEL, NUMBERED_HEADING_RE, _numbering_depth,
    outline_sections, REFERENCES_NAME_RE, ROMAN_LOWER_HEADING_RE, _runin_cut, RUNIN_ENTRY_RE, _runin_lead,
    RUNIN_NOT_SECTION_RE, RUNIN_STOPS, SMALL_CAPS, _small_caps_words, _span_style, _split_marked, _style_at,
    _style_key, WRAPPED_TITLE_MAX_OVER,
)


def mark_headings(blocks, outline=None, font_styles=None, stats=None, log=None, first=0, figures=None, page_dims=None):
    """Section headings, before `classify`. A heading block's kind is 'Heading<level>'; a
    paragraph that opens with a run-in heading is 'RunIn<level>' and keeps its text whole. The work is on
    visual lines (`_visual_lines`).

    1. The PDF's outline (`outline_sections`): each title is found on its page (or either side) as a line
       of a block, as two or three consecutive lines of one block (a wrapped title), or opening a block's
       first line and closing with '.' or ':' (a run-in heading). A title glued to the paragraph after it
       is cut from it; the pieces keep their words exactly.
    2. The paper's own heading styles (MuPDF font, size, bold, italic): learned from the lines the outline
       matched, and from numbered lines ('2.1 Participants') and section names ('Results') set apart from
       the body style, never smaller than it. Any line is a heading when it is set in such a style (not the body's) and the line
       before it is not, has at most HEADING_MAX_WORDS words and no closing period, is not a caption, and
       body text follows it; poppler often puts a heading in the middle of a block, after the last line
       of the paragraph before it (Chen 2022 p7 '4.2 The NISLGaze Dataset'). On the first page (`first`, the
       first content page after a cover or contents pages) only
       numbered lines and section names count (titles, authors and journal labels are set in heading
       faces there). Without an outline, a bold or italic lead-in that closes with '.' or ':' before
       body-style text is a run-in heading.
    3. Levels: the outline's; a numbered heading's depth; a style's outline level; otherwise the style's rank
       (larger, then bold, then upright first). A run-in heading without a level sits under the deepest heading.
    `figures` (the pages' figure boxes) and `page_dims`: a numbered line in the body's style inside a figure is a tick
    and its label, no heading.
    Returns the blocks with cut blocks in place. Nothing changes without an outline or styles."""
    stats = stats if stats is not None else Counter()
    log = log if log is not None else []
    font_styles = font_styles or {}
    body = body_style(font_styles)
    sections = outline_sections(outline, first)
    if not sections and not font_styles:
        return blocks
    blocks, joins = _join_heading_numbers(blocks, stats, font_styles, body)
    used = set()
    marks = defaultdict(list)                 # id(block) -> [(first line, last line, kind)]
    runin = {}                                # id(block) -> level
    style_levels = defaultdict(list)          # style -> [levels]
    prose = [b for b in blocks if b.kind is None]

    def style_of(page, box):
        return _style_key(_style_at(font_styles.get(page, ()), box))

    def words_of(page, g):
        line = _style_at(font_styles.get(page, ()), g[2])
        return _small_caps_words(g[1], g[3], line[8] if line else "")

    def purity(page, box, st):
        """The share of a line's characters set in its style's face (any size: small capitals)."""
        line = _style_at(font_styles.get(page, ()), box)
        spans = [sp for sp in (line[9] if line and len(line) > 9 else ()) if sp[4].strip()]
        if not spans or not st:
            return 0.0
        n = sum(len(sp[4].strip()) for sp in spans)
        return sum(len(sp[4].strip()) for sp in spans if _face(_span_style(sp)) == _face(st)) / n

    # visual lines per block: (first, last, text, key, style, purity)
    vis = {}
    for b in prose:
        geoms = b.line_geoms()
        rows = []
        for f, l in _visual_lines(geoms):
            text = " ".join(" ".join(words_of(b.page, g)) for g in geoms[f:l + 1])
            main = max(range(f, l + 1), key=lambda j: len(" ".join(geoms[j][1])))
            st = style_of(b.page, geoms[main][2])
            rows.append((f, l, text, heading_key(text), st, purity(b.page, geoms[main][2], st)))
        vis[id(b)] = rows

    # 1. the outline: each title on its own page first, then on the pages either side for the titles not
    # found (Al Zaidawi 2022: the title of section 2.1 'Datasets' is also the last line of the paper's title)
    for near in (False, True):
        for b in prose:
            rows = vis[id(b)]
            taken_rows = {x for s0, e0, _k in marks.get(id(b), []) for x in range(s0, e0 + 1)}
            i = 0
            while i < len(rows):
                if rows[i][0] in taken_rows or (i == 0 and id(b) in runin):
                    i += 1
                    continue
                hit = None
                for si, (lvl, title, page, key) in enumerate(sections):
                    if si in used or (page > 0 and (abs(page - (b.page + 1)) > 1 if near else page != b.page + 1)):
                        continue
                    k0 = rows[i][3]
                    if k0 == key:
                        hit = (si, i, i, "heading", 0)
                    elif len(k0) >= 4 and key.startswith(k0):
                        for j in (i + 1, i + 2):
                            if j < len(rows) and "".join(r[3] for r in rows[i:j + 1]) == key:
                                hit = (si, i, j, "heading", 0)
                                break
                    if not hit and i == 0 and len(key) >= 3 and (k0.startswith(key) or (len(k0) >= 4 and key.startswith(k0))):
                        # a run-in title, on one line or wrapped ('5. Contextualizing the current results: Potential
                        # adverse | effects of video game play. The …'): it closes with a stop, or is set in
                        # another face than the text after it ('Acknowledgements The authors …')
                        text = b.text()
                        cut = _runin_cut(text, key)
                        if cut and cut < len(text):
                            if text[:cut].rstrip()[-1:] in RUNIN_STOPS or rows[0][5] < 0.9:
                                hit = (si, 0, 0, "runin", cut)
                            else:
                                log.append({"page": b.page + 1, "status": "outline title opens a paragraph without a stop",
                                            "title": title, "text": text[:120]})
                    if hit:
                        break
                if not hit:
                    i += 1
                    continue
                si, s0, e0, how, cut = hit
                used.add(si)
                lvl = sections[si][0]
                if how == "runin":
                    runin[id(b)] = (lvl, cut)
                    stats["outline_runin"] += 1
                else:
                    marks[id(b)].append((rows[s0][0], rows[e0][1], f"Heading{lvl}"))
                    stats["outline_heading"] += 1
                    stats["outline_wrapped"] += e0 > s0
                    if rows[s0][4] and rows[s0][4] != body:
                        style_levels[rows[s0][4]].append(lvl)
                i = e0 + 1
    stats["outline_titles"] += len(sections)
    stats["outline_not_found"] += len(sections) - len(used)
    for si, (lvl, title, page, _k) in enumerate(sections):
        if si not in used:
            log.append({"page": page, "status": "outline title not found", "title": title, "level": lvl})

    # 2. the paper's heading styles
    def heading_like(t):
        """Short, no closing period, made of words, opening with a capital or a number, no sentence ending
        inside: not a caption, an equation, an algorithm's numbered line ('9: end for'), a link, an
        affiliation, or a lone short word (an axis label: 'Count'; 'Results' and 'Methods' pass as section
        names)."""
        t = _despaced(t.strip())
        words = t.split()
        chars = t.replace(" ", "")
        return (1 <= len(words) <= HEADING_MAX_WORDS and t[-1:] not in ".-,;" and re.search(r"[A-Za-z]{3}", t)
                and (not t[:1].islower() or ROMAN_LOWER_HEADING_RE.match(t))
                and not re.search(r"[a-z]{2}\.\s+[A-Z][a-z]", t)
                and not CAPTION_RE.match(t) and "=" not in t and t[:1] not in "[*•" and not re.match(r"\d{1,3}:\s", t)
                and not re.search(r"https?:|doi\.org|www\.|@", t, re.I)
                and sum(c.isalpha() for c in chars) >= 0.5 * len(chars)
                and not ("," in t and AFFILIATION_RE.search(t)) and t.count(",") < 3
                and (len(words) > 1 or len(re.sub(r"[^A-Za-z]", "", t)) >= 6 or is_section_name(t)))

    # a style that sets running text is not a heading style, whatever else it sets: most of its lines are
    # short and none of them runs on (Shehu 2021: the body's 10 pt when 9 pt references outnumber it)
    style_rows, style_long = Counter(), Counter()
    for b in prose:
        for r in vis[id(b)]:
            style_rows[r[4]] += 1
            style_long[r[4]] += len(r[2].split()) > HEADING_MAX_WORDS or r[2].rstrip()[-1:] in "-,;"

    def text_style(st):
        return style_long[st] > 0.3 * style_rows[st]

    def taken(b):
        return {x for s0, e0, _k in marks.get(id(b), []) for x in range(s0, e0 + 1)}

    def smaller_than_body(st):
        # table notes and footnotes ('1 The data was provided by …' reads as numbered) are set smaller
        # than the body in its own face (Angele 2025: Times-Roman 8.5 notes under a 10 pt body); a heading
        # set smaller is set in another face: bold, italic or another font (a 9 pt semibold sans over a
        # 10 pt serif body)
        return bool(body) and st[1] < body[1] - 0.25 and not st[2] and not st[3] and _face(st)[0] == body[0]

    seeds = defaultdict(list)
    for b in prose:
        if id(b) in runin:
            continue
        done, rows = taken(b), vis[id(b)]
        for i, (f, l, t, _k, st, pure) in enumerate(rows):
            if (f in done or not st or st == body or smaller_than_body(st) or not heading_like(t) or pure < 0.8
                    or (i and rows[i - 1][4] == st)):
                continue
            depth = _numbering_depth(t)
            if depth or is_section_name(t):
                seeds[st].append(depth)
    heading_styles = {}
    flat = [(k, i) for k, b in enumerate(prose) for i in range(len(vis[id(b)]))]
    at = {x: n for n, x in enumerate(flat)}
    # short lines that recur in one place on three pages or more: margin stamps ('Author Manuscript'), running
    # heads. A multi-study paper's repeated 'Results' sits elsewhere on each page.
    pages_of = defaultdict(set)
    for b in prose:
        geoms = b.line_geoms()
        for r in vis[id(b)]:
            if len(r[2].split()) <= 5:
                box = geoms[r[0]][2]
                pages_of[(r[3], round(box[0] / 6), round(box[1] / 6))].add(b.page)
    stamps = {k[0] for k, ps in pages_of.items() if len(ps) >= 3}

    def body_like(st):
        """The body style, or plain text in the body's font at another size (back matter, notes) or in
        another font at the body's size."""
        return st == body or (st is not None and not st[2] and not st[3] and not st[0].endswith(SMALL_CAPS)
                              and (st[0] == body[0] or abs(st[1] - body[1]) <= 0.6))

    def passable(r):
        """A line the walk to the body passes over: no MuPDF line under it, a stamp, a drop capital, math, a
        caption ('6.6 Benchmarking Gestatten', 'Fig. 14. The android application …', then the body)."""
        t = r[2].strip()
        return (r[4] is None or r[3] in stamps or (len(t) == 1 and t.isalpha())
                or bool(MATH_FONT_RE.search(r[4][0])) or bool(CAPTION_RE.match(t)))

    def follows_body(k, i):
        """Body text after visual line i of prose block k (the block's next line, or the next block's
        first), or after up to three heading-like lines in other styles ('3 METHODOLOGY', then '3.1 Spatial
        Resolution', then the body: Chen 2022 p4; '2.1. Experiment 1', then an italic '2.1.1. Participants').
        Lines with no style, stamps, a drop capital ('1 INTRODUCTION', 'E', 'YE gaze …'), math and captions
        are passed over."""
        own = vis[id(prose[k])][i][4]
        hops = 0
        for n in range(at[(k, i)] + 1, min(at[(k, i)] + 8, len(flat))):
            kk, ii = flat[n]
            r = vis[id(prose[kk])][ii]
            if r[4] == own:
                return False
            if body_like(r[4]):
                return True
            if passable(r):
                continue
            hops += 1
            if not (r[4] in heading_styles or heading_like(r[2])) or hops > 3:
                return False
        return False

    for st, lv in style_levels.items():
        if not text_style(st):
            heading_styles[st] = Counter(lv).most_common(1)[0][0]
    for st, depths in seeds.items():
        if st not in heading_styles and not text_style(st):
            known = [d for d in depths if d]
            heading_styles[st] = min(known) if known else None
    # a style no seed names ('Model overview' in Helvetica-Bold under 'Method' in a larger face): set apart
    # from the body (bold, italic, another font, or larger), set in at least two standalone lines that body
    # text follows, and in such lines (or titles wrapped onto two lines in it) for at least half of its
    # lines. Not on page 1, whatever opens the paper: a cover's blocks are front matter and out of `prose`, and the
    # paper's own first page after it is counted as it always was (leaving it out let Alharbi 2026's bold
    # captions pass as a heading style).
    cands, wrapped, lines_in = Counter(), Counter(), Counter()
    if body:
        for k, b in enumerate(prose):
            if b.page == 0 or id(b) in runin:
                continue
            rows = vis[id(b)]
            for i, (f, l, t, key, st, pure) in enumerate(rows):
                if not st or st == body or st in heading_styles or key in stamps:
                    continue
                lines_in[st] += 1
                if pure < 0.8 or (i and rows[i - 1][4] == st):
                    continue
                if not (i + 1 < len(rows) and rows[i + 1][4] == st):
                    if heading_like(t) and follows_body(k, i):
                        cands[st] += 1
                elif (not (i + 2 < len(rows) and rows[i + 2][4] == st)
                      and len((t + " " + rows[i + 1][2]).split()) <= HEADING_MAX_WORDS
                      and heading_like(t + " " + rows[i + 1][2]) and follows_body(k, i + 1)):
                    # a title wrapped onto a second line in its style counts with both lines (Simons 2016's
                    # 'Best practices in study documentation' / 'and reporting', 16 of its 27 titles in that face)
                    wrapped[st] += 2
    for st, n in cands.items():
        apart = st[2] or st[3] or st[0] != body[0] or st[1] >= body[1] + 1
        # wrapped titles count in a face of about the body's size (a section's title, not a figure's 6 pt label or a
        # 20 pt stamp across the page)
        n_wrapped = wrapped[st] if body[1] - 0.5 <= st[1] <= body[1] + WRAPPED_TITLE_MAX_OVER else 0
        if (apart and n >= 2 and n + n_wrapped >= 0.5 * lines_in[st] and not text_style(st)
                and not smaller_than_body(st) and not MATH_FONT_RE.search(st[0])):
            heading_styles[st] = None
            stats["unseeded_styles"] += 1
    # unlevelled styles by rank: larger, then bold, then upright
    ranked = sorted(heading_styles, key=lambda s: (-s[1], not s[2], s[3]))
    for st in [s for s in ranked if heading_styles[s] is None]:
        bigger = [heading_styles[o] for o in ranked[:ranked.index(st)] if heading_styles.get(o)]
        heading_styles[st] = min(MAX_HEADING_LEVEL, (max(bigger) + 1) if bigger else 1)
    deepest = max(heading_styles.values(), default=0)
    stats["heading_styles"] += len(heading_styles)
    if heading_styles:
        log.append({"status": "heading styles", "body": body,
                    "styles": [[*st, lvl, len(seeds.get(st, ()))] for st, lvl in heading_styles.items()]})

    in_refs = False                           # inside the reference list: its entries are no headings
    if heading_styles and body:
        for k, b in enumerate(prose):
            if id(b) in runin:
                continue
            done, rows = taken(b), vis[id(b)]
            i = 0
            while i < len(rows):
                f, l, t, key, st, pure = rows[i]
                if f in done or is_section_name(t):
                    in_refs = bool(REFERENCES_NAME_RE.match(_despaced(t))) if (f in done or st in heading_styles) else in_refs
                if f in done or st not in heading_styles or st == body or key in stamps:
                    i += 1
                    continue
                if in_refs and NUMBERED_HEADING_RE.match(t) and heading_styles[st] == 1 and heading_like(t):
                    in_refs = False               # a numbered top-level heading after the references: an appendix
                if in_refs and not is_section_name(t):
                    log.append({"page": b.page + 1, "status": "style line refused", "why": "in the references", "text": t[:120]})
                    i += 1
                    continue
                prev = vis[id(prose[flat[at[(k, i)] - 1][0]])][flat[at[(k, i)] - 1][1]][2] if at[(k, i)] else ""
                # a title broken at a hyphen ('Schmidt and Oh's (2013) Second-Order Meta-' / 'Analysis') is judged whole
                whole = t
                if (t.rstrip().endswith("-") and i + 1 < len(rows) and rows[i + 1][4] == st
                        and len((t + " " + rows[i + 1][2]).split()) <= HEADING_MAX_WORDS):
                    whole = t.rstrip() + rows[i + 1][2].lstrip()
                why = ("not heading-like" if not heading_like(whole) else
                       "after a caption label" if CAPTION_LABEL_RE.match(prev) else
                       "mixed styles (run-in)" if pure < 0.8 else
                       "after a line in its style" if i and rows[i - 1][4] == st else
                       "page 1" if b.page <= first and not (NUMBERED_HEADING_RE.match(t) or is_section_name(t.lstrip(HEADING_MARKS)))
                       else None)
                if why:
                    log.append({"page": b.page + 1, "status": "style line refused", "why": why, "text": t[:120]})
                    i += 1
                    continue
                end = i
                # a title wrapped onto a second line in the same style
                if (i + 1 < len(rows) and rows[i + 1][4] == st and rows[i + 1][0] not in done
                        and len((t + " " + rows[i + 1][2]).split()) <= HEADING_MAX_WORDS):
                    end = i + 1
                if end + 1 < len(rows) and rows[end + 1][4] == st:
                    # the opening of a paragraph set in this style, not a heading
                    log.append({"page": b.page + 1, "status": "style line refused", "why": "paragraph in its style", "text": t[:120]})
                    i = end + 1
                    continue
                if follows_body(k, end) or is_section_name(t):
                    # a numbered heading's level is its number's depth ('2 Method' and '2.1 Participants' may
                    # share one bold face); an unnumbered one takes its style's
                    lvl = min(MAX_HEADING_LEVEL, _numbering_depth(t) or heading_styles[st])
                    marks[id(b)].append((f, rows[end][1], f"Heading{lvl}"))
                    stats["style_heading"] += 1
                else:
                    n0 = at[(k, end)]
                    after = [vis[id(prose[kk])][ii] for kk, ii in flat[n0 + 1:n0 + 4]]
                    log.append({"page": b.page + 1, "status": "style line refused", "why": "no body after", "text": t[:120],
                                "after": [(r[2][:50], r[4]) for r in after], "body": body})
                i = end + 1
            # a run-in heading: a styled lead-in closing with '.' or ':' before body-style text (no outline)
            if not sections and b.page > first and rows and not marks.get(id(b)):
                g0 = b.line_geoms()[0]
                line = _style_at(font_styles.get(b.page, ()), g0[2])
                cut = _runin_lead(line, g0[1], body)
                lead = " ".join(g0[1])[:cut] if cut else ""
                if (cut and len(lead.split()) <= 10 and not RUNIN_NOT_SECTION_RE.match(lead) and not RUNIN_ENTRY_RE.search(lead)
                        and re.search(r"[A-Za-z]{3}", lead) and not in_refs and b.text().startswith(lead)):
                    runin[id(b)] = (min(MAX_HEADING_LEVEL, deepest + 1), cut)
                    stats["style_runin"] += 1

    # 2b. a numbered heading set in the body's own style ('2.2.3. Stimulus Size', MDPI): a line of its own,
    # opening with a dotted number whose parent or previous sibling is already a heading ('2.2', '2.2.2'),
    # after a line that ends a sentence (or opening its block), and before a line opening with a capital. A heading's
    # number puts its parents in use too, and a top-level heading's own ('3. Results' for '3.1. Characteristics …',
    # Xue 2019 p5; '5.6.3 Body Posture' for '5.7 Continuous Gaze Tracking …', Huang 2017 p15)
    if body:
        numbers = set()

        def in_use(num):
            parts = num.split(".")
            numbers.update(".".join(parts[:n]) for n in range(1, len(parts) + 1))

        def in_figure(page, geoms):
            box = [min(g[2][0] for g in geoms), min(g[2][1] for g in geoms), max(g[2][2] for g in geoms),
                   max(g[2][3] for g in geoms)]
            w, h = (page_dims or {}).get(page, (612.0, 792.0))
            return figure_box_of(box, (figures or {}).get(page, []), w * h) is not None

        for b in prose:
            for s0, _e0, _kd in marks.get(id(b), []):
                m = NUMBERED_HEADING_RE.match(next((r[2] for r in vis[id(b)] if r[0] == s0), ""))
                if m and m.group(1):
                    in_use(m.group(1))
        for k, b in enumerate(prose):
            if id(b) in runin and not marks.get(id(b)):
                continue
            rows = vis[id(b)]
            for i, (f, l, t, key, st, pure) in enumerate(rows):
                m = DOTTED_HEADING_RE.match(t)
                if not m or f in taken(b) or not heading_like(t) or len(t.split()) > 12 or key in stamps:
                    continue
                if in_figure(b.page, b.line_geoms()[f:l + 1]):
                    continue                  # an axis's tick and a legend's label ('5.5 VGG16+FA+KD', Kim 2022 p10)
                num = m.group(1)
                parts = num.split(".")
                parent = ".".join(parts[:-1])
                sibling = ".".join(parts[:-1] + [str(int(parts[-1]) - 1)])
                if parent not in numbers and sibling not in numbers:
                    continue
                if i and rows[i - 1][2].rstrip()[-1:] not in ".?!:":
                    continue
                n0 = at[(k, i)] + 1
                nxt = vis[id(prose[flat[n0][0]])][flat[n0][1]][2].lstrip() if n0 < len(flat) else ""
                if not nxt[:1].isupper() and not nxt[:1].isdigit():
                    continue
                marks[id(b)].append((f, l, f"Heading{min(MAX_HEADING_LEVEL, len(parts))}"))
                in_use(num)
                stats["numbered_heading"] += 1

    # 3. cut the blocks; a number joined to a line that is no heading goes back to a block of its own
    out = []
    for b in blocks:
        if id(b) in joins:
            ms = marks.get(id(b), [])
            if id(b) not in runin and not any(s0 == 0 for s0, _e0, _k in ms):
                num, title = joins[id(b)]
                out.append(num)
                if ms:
                    marks[id(title)] = [(s0 - 1, e0 - 1, k) for s0, e0, k in ms]
                b = title
            else:
                stats["heading_numbers_joined"] += 1
        if id(b) in runin:
            # 'RunIn<level>:<n>': the paragraph's first n characters are its heading (Rust reads the title)
            b.kind = "RunIn%d:%d" % runin[id(b)]
            log.append({"page": b.page + 1, "status": "run-in heading", "kind": b.kind, "text": b.text()[:120]})
        if id(b) not in marks:
            out.append(b)
            continue
        pieces = _split_marked(b, marks[id(b)])
        for n, (kind, geoms) in enumerate(pieces):
            if kind:
                geoms = [(g[0], words_of(b.page, g), g[2], g[3]) for g in geoms]
            nb = _block_from_lines(b.page, geoms)
            # the paragraph that opens with a run-in heading keeps it when a later line is cut off
            nb.kind = kind if kind or n or id(b) not in runin else b.kind
            out.append(nb)
            if kind:
                log.append({"page": b.page + 1, "status": "heading", "kind": kind, "text": nb.text()[:120],
                            "cut_from": b.text()[:200] if len(pieces) > 1 else None})
        stats["blocks_cut_at_headings"] += len(pieces) > 1
    return out
