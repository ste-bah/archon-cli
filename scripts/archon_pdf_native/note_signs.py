"""Footnotes: note marks, font lines and the signs of a note."""

from __future__ import annotations

import re
from collections import Counter, defaultdict

from .common import _block_from_lines, BOLD_FONT_RE, ITALIC_FONT_RE, _median


# A note mark opening a block: 1-2 digits before a word (or glued to a capital: '3The'), or *, ∗,
# †, ‡, §, ¶, ‖. '32nd Annu. Meet.' and '2019, pp.' do not open a note.
NOTE_MARK_RE = re.compile(r"^\s*(?:[1-9][0-9]?(?:\s+(?=[A-Za-z“\"(\[])|(?=[A-Z]))|[*∗†‡§¶‖]{1,3}\s*(?=[A-Za-z“\"(\[]))")
NOTE_REFERENCE_RE = re.compile(r"\[\d{1,3}\]|\bpp\.\s*\d|\bvol\.\s*\d|\bIn Proc|\bProceedings\b", re.I)
# a reference list set small at the foot of a page (Lootus 2023: '1 Catalin J, Silviana J, Claudia B. …'):
# two 'Surname AB,' authors, a 'volume(issue):pages', a 'Year;volume', or 'et al. (2007) Title'
NOTE_CITATION_RE = re.compile(
    r"^\s*(?:\d{1,3}\.?\s+)?(?:[A-Z][a-zA-Z'’-]+ [A-Z]{1,3}[,.]\s+){2,}|"               # opens with 'Surname AB, Surname CD,'
    r"^\s*(?:\d{1,3}\.?\s+|[*∗]\s*)?[A-Z][a-zA-Z'’-]+,\s(?:[A-Z]\.\s?)+(?:,|&|et al\.|\((?:19|20)\d\d)|"  # 'Surname, A. B., …', '*Gray, S. A. (2011)' (a meta-analysis's mark, Rapport 2013 p14)
    r"\b\d+\(\d+\):\s*\d+|\b(?:19|20)\d{2}\s*[A-Za-z]{0,4};\s*\d+")                    # '14(3):199', '2004 Aug;14'
NOTE_MATH_RE = re.compile("[\U0001D400-\U0001D7FF]")
NOTE_NUMBER_RE = re.compile(r"(?<![A-Za-z])[-−]?\d+(?:[.,]\d+)?")
NOTE_WORD_RE = re.compile(r"[A-Za-z]{2,}")
# first-page items: the publisher's boilerplate, and the authors' notes
BOILERPLATE_RE = re.compile(
    r"\bdoi\b\s*[:.]|doi\.org/|digital object identifier|©|\(c\)\s*\d{4}|^c\s+(?:the author|\d{4})|\bcopyright\b|all rights reserved|"
    r"creative\s*commons|open access article|\bissn\b|\b\d{4}-\d{3}[\dX]\s*/|"
    r"\b(?:received|accepted|revised|published)\b\s*:?\s*(?:in (?:final|revised) form\s*)?\d{1,2}\s+[a-z]{3}|"
    r"\b(?:received|accepted|revised|published)\b\s*:?\s*(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+\d|"
    r"available online|date of publication|published online|manuscript received|reprints|authorized licensed use|personal use is permitted|"
    r"permission to make digital|full terms|crossmark|^view (?:related|supplementary|citing)|citing articles|article views|"
    r"submit your article|academic editors?:|^vol[.:]|0123456789|^keywords\b|^citation:", re.I)
AUTHOR_NOTE_RE = re.compile(
    r"correspond|e-?mail|@|affiliat|universit|institut|department|school of|laborator|contributed equally|"
    r"is with|are with|present address|orcid|centre|center for", re.I)
# the publisher's lines that carry an address are still boilerplate ('reprints@<publisher>', 'permissions@<publisher>')
PUBLISHER_RE = re.compile(r"reprints|request permissions|permission to make|personal use|all rights reserved|creative\s*commons|"
                          r"\bcopyright\b|©|open access article|publisher['’]?s note|stays neutral|reviewed by|edited by|^editor:|"
                          r"academic editor|specialty section|this article was submitted to|\bfront\.\s+[a-z]+\.?\s+\d+:\s*\d+", re.I)
# a journal's editors and reviewers, listed with their affiliations (Frontiers, PLOS sidebars): their lines
# stay the publisher's until a correspondence line
EDITORIAL_RE = re.compile(r"reviewed by|edited by|^editor:|academic editor", re.I)
CORRESPONDENCE_RE = re.compile(r"correspond|e-?mail|@|✉", re.I)
# an author note beyond doubt: a block without one, and without a mark, directly under the publisher's
# lines continues them (a citation's title line that poppler set apart: Bánki 2022)
STRONG_AUTHOR_RE = re.compile(r"correspond|e-?mail|@|✉|is with|are with|contributed equally|affiliat", re.I)
NOTE_SIZE = 0.93           # a note is set at most 93 % of the body size (word heights)
NOTE_ZONE_TOP = 0.45       # and starts in the lower 55 % of its page
NOTE_TABLE_REACH = 24.0    # a block this close under a table is its note, left to the table-note rule


NOTE_BARE_MARK_RE = re.compile(r"^\s*(?:[1-9][0-9]?|[*∗†‡§¶‖]{1,3})\s*$")


def page_font_lines(pdf_path):
    """{page: [(x0, y0, x1, y1, font size, characters)]}: MuPDF's lines with the size of their
    longest span. The tsv and hybrid engines measure word boxes, whose heights follow a
    font's ascent and descent, not its size: Sala 2019's 8 pt notes are as tall as its 10 pt body.
    A rotated page is left out (its boxes are in another frame); its blocks fall back to heights."""
    import pymupdf  # noqa: PLC0415
    out = defaultdict(list)
    with pymupdf.open(pdf_path) as doc:
        for page in doc:
            if page.rotation:
                continue
            for blk in page.get_text("dict")["blocks"]:
                for line in blk.get("lines", []):
                    spans = [sp for sp in line["spans"] if sp["text"].strip()]
                    if spans:
                        size = max(spans, key=lambda sp: len(sp["text"].strip()))["size"]
                        out[page.number].append((*line["bbox"], round(size, 1), sum(len(sp["text"].strip()) for sp in spans)))
    return dict(out)


def page_font_styles(pdf_path):
    """{page: [(x0, y0, x1, y1, font, size, bold, italic, text, spans)]}: MuPDF's lines with the style that
    sets most of their characters, and every span as (font, size, bold, italic, text, x0) (a run-in heading is
    a styled span that opens a line). Bold and italic come from the font's name or MuPDF's span flags; the
    size is MuPDF's, not a word height (61 % of section titles are bold at the body's size). A rotated page
    is left out, as in `page_font_lines`."""
    import pymupdf  # noqa: PLC0415
    out = defaultdict(list)
    with pymupdf.open(pdf_path) as doc:
        for page in doc:
            if page.rotation:
                continue
            for blk in page.get_text("dict")["blocks"]:
                for line in blk.get("lines", []):
                    spans = [sp for sp in line["spans"] if sp["text"].strip()]
                    if not spans:
                        continue
                    styled = tuple((s["font"].split("+", 1)[-1], round(s["size"] * 2) / 2,
                                    bool(BOLD_FONT_RE.search(s["font"]) or s["flags"] & 16),
                                    bool(ITALIC_FONT_RE.search(s["font"]) or s["flags"] & 2), s["text"], round(s["bbox"][0], 1))
                                   for s in spans)
                    chars = Counter()
                    for s in styled:
                        chars[s[:4]] += len(s[4].strip())
                    top = chars.most_common(1)[0][0]
                    out[page.number].append((*line["bbox"], *top[:4], "".join(s[4] for s in styled).strip(), styled))
    return dict(out)


def pdf_outline(pdf_path):
    """The PDF's bookmark outline as [(level, title, page)] (PyMuPDF `get_toc`; page 0 when an entry has
    no destination). Empty when the PDF has none or cannot be read."""
    import pymupdf  # noqa: PLC0415
    try:
        with pymupdf.open(pdf_path) as doc:
            return [(lvl, title, page) for lvl, title, page in doc.get_toc(simple=True)]
    except Exception:  # noqa: BLE001 — no outline is the fallback, never a failure
        return []


def font_body_size(font_lines):
    """The document's body font size: the size set in the most characters."""
    c = Counter()
    for ls in font_lines.values():
        for *_box, size, n in ls:
            c[size] += n
    return c.most_common(1)[0][0] if c else 0.0


def _font_size_of(b, font_lines):
    """The character-weighted median font size of MuPDF's lines centred inside the block, or None."""
    ls = sorted((size, n) for x0, y0, x1, y1, size, n in font_lines.get(b.page, ())
                if b.x0 - 1 <= (x0 + x1) / 2 <= b.x1 + 1 and b.y0 - 1 <= (y0 + y1) / 2 <= b.y1 + 1)
    total = sum(n for _s, n in ls)
    acc = 0
    for size, n in ls:
        acc += n
        if acc * 2 >= total:
            return size
    return None


def _note_marked(b):
    """The block opens with a note mark: by the mark pattern, or by a first word of at most three
    characters set clearly smaller than the rest of its line (a raised '3', '∗')."""
    if NOTE_MARK_RE.match(b.text()):
        return True
    if not b.lines:
        return False
    key, words = b.lines[0]
    sizes = b.line_sizes.get(key, [])
    if not words or len(sizes) < 2 or len(words[0]) > 3:
        return False
    return sizes[0] < _median(sizes[1:]) * 0.85


def _tabular_text(t):
    """A table's row: three or more numbers and fewer words than numbers. A note that runs on with
    version numbers ('4.4.3; R Core Team, 2024) and brms (Version 2.22.0).') has as many words."""
    n = len(NOTE_NUMBER_RE.findall(t))
    return n >= 3 and len(NOTE_WORD_RE.findall(t)) < n


def _first_page_parts(b):
    """Split a first-page foot block into runs of lines of one class: 'author' (correspondence,
    e-mail, affiliations) or 'boiler' (DOI, dates, copyright, licence, the publisher's lines). A line
    that says neither continues the class of the line before it; lines that open a block before
    any class join the first class that follows. [(class or None, geoms)]"""
    parts = []
    editorial = False
    for g in b.line_geoms():
        t = " ".join(g[1])
        if EDITORIAL_RE.search(t):
            editorial = True
        elif CORRESPONDENCE_RE.search(t):
            editorial = False
        cls = ("boiler" if PUBLISHER_RE.search(t) or (BOILERPLATE_RE.search(t) and not AUTHOR_NOTE_RE.search(t)) else
               "boiler" if editorial and AUTHOR_NOTE_RE.search(t) else
               "author" if AUTHOR_NOTE_RE.search(t) else None)
        # a line that starts in lower case continues the publisher's sentence, address and all
        # (Sugano 2012: '… please send e-mail to:' / '<journal address>, and reference IEEECS Log Number')
        if cls == "author" and parts and parts[-1][0] == "boiler" and t[:1].islower():
            cls = "boiler"
        if cls is None:
            cls = parts[-1][0] if parts else None
        if parts and parts[-1][0] == cls:
            parts[-1][1].append(g)
        else:
            parts.append((cls, [g]))
    if len(parts) > 1 and parts[0][0] is None:
        parts[1] = (parts[1][0], parts[0][1] + parts[1][1])
        parts = parts[1:]
    return parts


def _notes_by_marks(geoms):
    """Lines of note-sized text regrouped by their bare-mark lines: each mark ('17') joins the text
    line beside it (overlapping it vertically, starting within 12 pt to its right), and that line
    opens a note that runs to the next one, in top-to-bottom order. Poppler may put a note's mark
    anywhere in the block's line order (Slim 2024 p37: '18' mid-block, '17' last). [[geoms]]"""
    ids = lambda g: id(g)  # noqa: E731
    marks = [g for g in geoms if NOTE_BARE_MARK_RE.match(" ".join(g[1]))]
    if not marks:
        return [geoms]
    mark_ids = {ids(m) for m in marks}
    text = sorted((g for g in geoms if ids(g) not in mark_ids), key=lambda g: (g[2][1], g[2][0]))
    if not text:                       # marks alone: nothing to regroup
        return [geoms]
    opens = {}
    for m in marks:
        beside = [g for g in text if min(m[2][3], g[2][3]) - max(m[2][1], g[2][1]) > 0
                  and m[2][0] <= g[2][0] + 2 and g[2][0] - m[2][2] <= 12]
        if beside:
            opens[ids(min(beside, key=lambda g: g[2][0]))] = m
    parts, cur = [], []
    for g in text:
        if ids(g) in opens:
            if cur:
                parts.append(cur)
            cur = [opens[ids(g)]]
        cur.append(g)
    if cur:
        parts.append(cur)
    placed = {ids(m) for m in opens.values()}
    loose = [m for m in marks if ids(m) not in placed]
    if loose:
        parts[0] = loose + parts[0]
    return parts


def _split_at_note_size(pb, H, rel_line, stats):
    """Cut a block that holds a paragraph and the notes under it (poppler joined them), and regroup
    note-sized lines by their marks (`_notes_by_marks`):
    - a block whose lines that lie wholly below the rest are all set at a note's size (or have no
      size MuPDF knows: a bare mark), in the lower part of the page, with body-size text above, is
      cut there;
    - the note-sized part, or a block that is note-sized throughout and holds a bare-mark line, is
      cut into one block per note.
    Returns {id(old block): [its parts]}."""
    replace = {}
    for b in pb:
        if b.kind not in ("Text", "ListItem") or b.y1 < H * NOTE_ZONE_TOP:
            continue
        geoms = b.line_geoms()
        rels = [rel_line(b.page, g[2]) for g in geoms]
        head, tail = [], None
        if all(r is None or r <= NOTE_SIZE for r in rels) and any(r is not None for r in rels) and b.y0 >= H * NOTE_ZONE_TOP:
            tail = geoms
        else:
            for k in range(1, len(geoms)):
                h, t = geoms[:k], geoms[k:]
                if (min(g[2][1] for g in t) >= H * NOTE_ZONE_TOP
                        and min(g[2][1] for g in t) >= max(g[2][3] for g in h) - 1
                        and all(r is None or r <= NOTE_SIZE for r in rels[k:])
                        and any(r is not None and r >= 0.97 for r in rels[:k])):
                    head, tail = h, t
                    break
        if tail is None:
            continue
        parts = ([head] if head else []) + _notes_by_marks(tail)
        if len(parts) < 2:
            continue
        new = []
        for part in parts:
            nb = _block_from_lines(b.page, part)
            nb.kind = b.kind
            new.append(nb)
        replace[id(b)] = new
        stats["blocks_split_at_note_size" if head else "note_blocks_split_at_marks"] += 1
    return replace


def _merge_bare_marks(pb, H, stats, joined):
    """A note mark set as a block of its own ('1', '‖') beside the first line of the note it opens,
    in the lower part of the page, joins that note: [mark, note] becomes one block reading
    '1 The data was provided …'. Returns {id(old block): [its replacement]}; the ids of the joined
    blocks go into `joined` (they open with a mark whatever follows it: '1 8 more participants …')."""
    replace = {}
    for m in pb:
        if m.kind not in ("Text", "ListItem") or m.y0 < H * NOTE_ZONE_TOP or not NOTE_BARE_MARK_RE.match(m.text()) or id(m) in replace:
            continue
        for n in pb:
            if n is m or n.kind not in ("Text", "ListItem") or id(n) in replace or NOTE_BARE_MARK_RE.match(n.text()):
                continue
            # beside the note's FIRST line: the lines that run on often start under the mark, and a
            # raised mark may overlap the first letters (Slim 2024 p37: '17' over 'The analysis …')
            first = n.line_geoms()[0][2] if n.lines else n.bbox
            if m.x0 <= first[0] + 2 and first[0] - m.x1 <= 12 and min(m.y1, first[3]) - max(m.y0, first[1]) > 0:
                merged = _block_from_lines(n.page, m.line_geoms() + n.line_geoms())
                merged.kind = n.kind
                replace[id(m)] = []
                replace[id(n)] = [merged]
                joined.add(id(merged))
                stats["bare_marks_joined"] += 1
                break
    return replace
