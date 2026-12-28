"""Section headings: the outline, font styles and heading text."""

from __future__ import annotations

import functools
import re
from collections import Counter

from .common import _block_from_lines, BOLD_FONT_RE, ITALIC_FONT_RE


HEADING_MAX_WORDS = 15
# a heading style's titles wrapped onto two lines count for it when it is set at most this much larger than the body
WRAPPED_TITLE_MAX_OVER = 4.0
# a title numbered in lower-case roman numerals ('ii Latency of ERPs', Park 2022 p8)
ROMAN_LOWER_HEADING_RE = re.compile(r"^(?:i|ii|iii|iv|v|vi|vii|viii|ix|x)\.?\s+[A-Z]")
# an affiliation line ('4 Helium Foot Software, Inc, Chicago, IL, USA') is numbered like a heading; with a comma
AFFILIATION_RE = re.compile(r"\b(Universit|Department|Dept\b|Institut(e|o|es)?\b|School\b|Faculty|Hospital|Laborator|"
                            r"Foundation\b|Cent(er|re)\b|Inc\b|Ltd\b|GmbH|LLC\b|Ministry|Corresponding|E-?mail|USA\b|"
                            r"United States|United Kingdom)", re.I)
MAX_HEADING_LEVEL = 6
# an outline entry for a figure or table ('Table 2', 'Fig. 3') is a caption's, not a section title
OUTLINE_CAPTION_RE = re.compile(r"(?i)^\W*(fig(ure)?s?\.?|tables?|tab\.)\s*[A-Z]?\d")
# the number may be set off by a bar ('3.3.3 | WM updating task', Wiley)
NUMBERED_HEADING_RE = re.compile(r"^\s*(?:(\d{1,2}(?:\.\d{1,2}){0,3})\.?|([IVX]{1,5})\.|([A-H])\.)\s*(?:\|\s*)?(?=[A-Z])")
SECTION_NAME_RE = re.compile(
    r"^\s*(?:(?:\d{1,2}(?:\.\d{1,2})*\.?|[IVX]{1,5}\.)\s*)?(?:abstract|introduction|background|related work|method|methods|"
    r"methodology|materials and methods|participants|procedure|materials|apparatus|design|measures|data analysis|"
    r"statistical analysis|results|discussion|general discussion|conclusions?|limitations|future work|references|"
    r"acknowledge?ments?|funding|funding information|funding sources?|appendix|supplementary materials?|"
    r"supplementary information|supporting information|declarations?|author contributions|contributions|"
    r"contributors|conflicts? of interest|competing interests?|declaration of competing interests?|"
    r"disclosure statement|data availability( statement)?|code availability|availability of data and materials|"
    r"data and code availability|ethics statement|ethics approval( and consent to participate)?|"
    r"consent for publication|consent to participate|publisher.s note|generative ai statement|additional information|"
    r"abbreviations|orcid|notes on contributors|open practices statement|author note|"
    r"trial registration|credit authorship contribution statement)\s*:?\s*$", re.I)
# what closes a run-in heading: 'Participants.', 'Procedure:', 'Inhibitory control—', 'Missing screens.—'
RUNIN_STOPS = ".:—–"
# bold paragraph labels that are not sections
RUNIN_NOT_SECTION_RE = re.compile(r"(?i)^(note|notes|hypothesis|h\d|step|example|theorem|proof|lemma|definition|remark|"
                                  r"corollary|proposition|assumption|case|question|q\d|table|figure|fig|"
                                  # CRediT roles in an author-contributions list ('Investigation: Yi-Rong Chen.')
                                  r"conceptuali[sz]ation|investigation|supervision|visuali[sz]ation|software|resources|"
                                  r"data curation|formal analysis|writing|project administration|funding acquisition)\b")
# a lead-in that is an entry of a list, not a heading: a reference's number or author and year ('[3].',
# 'Rakshita R. 2018.'), an abbreviation ('ICC:', 'DFI:')
RUNIN_ENTRY_RE = re.compile(r"^\s*(\[\d+\]|\d+\.?\s*$)|\b(19|20)\d\d[a-z]?\b|^\s*[A-Z0-9][A-Z0-9\-/&]{0,5}\s*[.:]?\s*$")


def _despaced(t):
    """Letter-spaced capitals read as one word: 'A B S T R A C T' → 'ABSTRACT' (Elsevier)."""
    return t.replace(" ", "") if re.fullmatch(r"\s*(?:[A-Za-z]\s+){3,}[A-Za-z]\s*", t or "") else t


# marks some journals set before a heading ('❚ INTRODUCTION', einstein; '■ Methods')
HEADING_MARKS = "❚■□●•▪◆◼►▶|· \t"


def is_section_name(t):
    return bool(SECTION_NAME_RE.match(t) or SECTION_NAME_RE.match(_despaced(t)))


def heading_key(t):
    """A title compared without its numbering ('2.1', 'IV.', 'B.', '1)', '(a)'), case, spacing, punctuation or
    format characters (outlines carry BOMs: '\\ufeff3\\ufeff Methodology')."""
    import unicodedata  # noqa: PLC0415
    t = unicodedata.normalize("NFKC", t or "").lower()
    t = "".join(c for c in t if unicodedata.category(c) != "Cf")
    t = re.sub(r"^\s*(\(?\d+(\.\d+)*[.)]?|\(?[ivx]+[.)]|\(?[a-z][.)])\s+", "", t)
    return re.sub(r"[\W_]+", "", t)


def is_heading_kind(kind):
    return kind == "SectionHeader" or bool(kind and kind.startswith("Heading"))


def outline_sections(outline, first=0):
    """The outline's section titles as [(level, title, page, key)]: figure and table entries dropped, the
    paper's own title dropped (it stays front-matter), levels renumbered from 1 and
    capped at MAX_HEADING_LEVEL. The paper's title is the first entry when it sits on the paper's first page
    (`first`, 0-indexed: after a cover; Bastani 2024 p2) or before it, or has no page, has four words or
    more and is not a section name; when it was the outline's only top entry, everything under it moves up a
    level."""
    es = [(lvl, t, p, heading_key(t)) for lvl, t, p in outline or []
          if len(heading_key(t)) >= 3 and not OUTLINE_CAPTION_RE.match(t)]
    if not es:
        return []
    first_page, first = first, es[0]
    if first[2] <= first_page + 1 and len(first[1].split()) >= 4 and not SECTION_NAME_RE.match(first[1]):
        es = es[1:]
    if not es:
        return []
    top = min(e[0] for e in es)
    return [(min(MAX_HEADING_LEVEL, lvl - top + 1), t, p, k) for lvl, t, p, k in es]


def _style_at(page_styles, box):
    """The MuPDF line under a poppler line: the one holding the line's centre with the widest overlap."""
    cx, cy = (box[0] + box[2]) / 2, (box[1] + box[3]) / 2
    best, width = None, 0.0
    for s in page_styles:
        if s[0] - 1 <= cx <= s[2] + 1 and s[1] - 1 <= cy <= s[3] + 1:
            w = min(s[2], box[2]) - max(s[0], box[0])
            if w > width:
                best, width = s, w
    return best


@functools.lru_cache(maxsize=4096)
def _font_face(font):
    return bool(BOLD_FONT_RE.search(font)), bool(ITALIC_FONT_RE.search(font))


SMALL_CAPS = "+SC"


def _face(st):
    """(font, bold, italic) of a style, small capitals or not."""
    return (st[0].removesuffix(SMALL_CAPS), st[2], st[3])


def _span_style(sp):
    """(font, size, bold, italic) of a span; the face read again from the font's name, so that a stage cached
    before a name pattern was added reads the same as a fresh one."""
    bold, italic = _font_face(sp[0])
    return (sp[0], sp[1], sp[2] or bold, sp[3] or italic)


def _style_key(s):
    """(font, size, bold, italic) of a MuPDF line: the style that sets most of its characters (some PDFs make
    every word a span: Chen 2022's 'MPIIGaze' in bold opens a line of roman text). A line in small capitals
    ('I' 11 pt + 'NTRODUCTION' 9 pt, Chen 2022) takes the size of its capitals, so that it has the same
    style as a heading of the same level set in full capitals ('METHODOLOGY' 11 pt); the capitals may carry
    a number ('IV. E' + 'XPERIMENTS AND' + 'R' + 'ESULTS', IEEE)."""
    if not s:
        return None
    spans = [(sp, _span_style(sp)) for sp in (s[9] if len(s) > 9 else ()) if sp[4].strip()]
    if not spans:
        return tuple(s[4:8])
    c = Counter()
    for sp, st in spans:
        c[st] += len(sp[4].strip())
    font, size, bold, italic = c.most_common(1)[0][0]
    same = [(sp, st) for sp, st in spans if (st[0], st[2], st[3]) == (font, bold, italic)]
    big = [sp for sp, st in same if st[1] > size]
    if (big and all(not any(ch.islower() for ch in sp[4]) and any(ch.isupper() for ch in sp[4]) for sp in big)
            and all(re.sub(r"[^A-Za-z]", "", sp[4]).isupper() for sp, st in same if st[1] == size)):
        size = max(sp[1] for sp in big)
        if not bold and not italic:
            # small capitals of the body's own face set the heading apart (IEEE: 'I. I NTRODUCTION' in
            # Times-Roman 10/8 under a Times-Roman 10 body): a style of its own
            font += SMALL_CAPS
    return (font, size, bold, italic)


def _small_caps_words(words, sizes, mu_text):
    """A line's words with small capitals rejoined: poppler reads 'I NTRODUCTION' where the PDF sets a
    larger 'I' before a smaller 'NTRODUCTION' (Chen 2022; 'MPIIG' + 'AZE', Zhang 2019). A word of capitals
    and the all-capital word after it join when the first is set at least 10 % taller and MuPDF reads the
    two with no space between them."""
    if len(sizes) != len(words) or not mu_text:
        return list(words)
    out, sz = [], []
    for w, z in zip(words, sizes):
        prev = out[-1] if out else ""
        if (re.fullmatch(r"[A-Z][A-Z\-]*", prev) and re.fullmatch(r"[A-Z]{2,}\W*", w) and sz[-1] > 1.1 * z
                and prev + re.sub(r"\W+$", "", w) in mu_text):
            out[-1] = prev + w
            continue
        out.append(w)
        sz.append(z)
    return out


def body_style(font_styles):
    """(font, size, bold, italic) set in the most characters."""
    c = Counter()
    for ls in (font_styles or {}).values():
        for s in ls:
            c[_style_key(s)] += len(s[8])
    return c.most_common(1)[0][0] if c else None


def _numbering_depth(text):
    m = NUMBERED_HEADING_RE.match(text)
    if not m:
        return None
    if m.group(1):
        return m.group(1).count(".") + 1
    return 1 if m.group(2) else 2


def _split_marked(b, marks):
    """The block cut at its marked lines: [(kind or None, geoms)], each heading its own piece."""
    geoms = b.line_geoms()
    out, i = [], 0
    for start, end, kind in sorted(marks):
        if start > i:
            out.append((None, geoms[i:start]))
        out.append((kind, geoms[start:end + 1]))
        i = end + 1
    if i < len(geoms):
        out.append((None, geoms[i:]))
    return out
REFERENCES_NAME_RE = re.compile(r"^\s*(?:\d{1,2}\.?\s+|[IVX]{1,5}\.\s+)?(references|bibliography|literature cited|"
                                r"reference list|works cited)\s*$", re.I)
DOTTED_HEADING_RE = re.compile(r"^\s*(\d{1,2}(?:\.\d{1,2}){1,3})\.?\s+(?:\|\s*)?(?=[A-Z])")
HEADING_NUMBER_ONLY_RE = re.compile(r"^\s*(\d{1,2}(\.\d{1,2}){0,3}\.?|[IVX]{1,5}\.|[A-H]\.)\s*$")


def _join_heading_numbers(blocks, stats, font_styles, body):
    """A heading's number that poppler set as a block of its own ('4.2', then 'The NISLGaze Dataset …' on
    the same baseline, Chen 2022 p7) joins the block it heads: one line of one block, the two on one
    baseline, the number to the left within 60 pt, both in the same style and not the body's, and the
    title short, opening with a capital and made of words (not a tick label '100', not an affiliation). The
    heading's block may come later on the page (poppler reads the other column, or a figure's labels, in
    between: Chen 2022 p11 '5.3.2'); the joined block takes its place. A page number beside a footer, or a
    list number beside body text, stays apart. Returns the blocks and {id(joined): (number, title)}:
    `mark_headings` parts a join whose line is no heading (a reference's number beside its entry)."""
    blocks, out, joins = list(blocks), [], {}
    for i, b in enumerate(blocks):
        if b.kind is None and len(b.lines) == 1 and HEADING_NUMBER_ONLY_RE.match(b.text()):
            nxt = next((j for j in range(i + 1, len(blocks))
                        if blocks[j].kind is None and blocks[j].page == b.page
                        and _beside(b.bbox, blocks[j].line_geoms()[0][2])), None)
        else:
            nxt = None
        if nxt is not None:
            nb = blocks[nxt]
            first = nb.line_geoms()[0][2]
            st_num = _style_key(_style_at(font_styles.get(b.page, ()), b.bbox))
            st_title = _style_key(_style_at(font_styles.get(b.page, ()), first))
            title = " ".join(nb.line_geoms()[0][1])
            # the same face and size; a title in small capitals beside its number counts ('4' | 'M ETHOD')
            same = st_num and st_title and _face(st_num) == _face(st_title) and st_num[1] == st_title[1]
            if (same and st_num != body and len(title.split()) <= HEADING_MAX_WORDS
                    and title.rstrip()[-1:] != "." and re.match(r"[^\w]*[A-Z]", title) and re.search(r"[A-Za-z]{3}", title)
                    and not ("," in title and AFFILIATION_RE.search(title))):
                # the joined block takes the title's place; the blocks between keep theirs
                blocks[nxt] = _block_from_lines(b.page, b.line_geoms() + nb.line_geoms())
                joins[id(blocks[nxt])] = (b, nb)
                continue
        out.append(b)
    return out, joins


def _runin_lead(line, words, body):
    """The number of characters of a styled lead-in that opens a line (`words` joined by spaces) and closes
    with a stop (RUNIN_STOPS) before body-style text ('Participants. Twenty students …'), or None. The lead is
    the line's first spans in one bold or italic style other than the body's; its closing stop may be set in
    the body face ('MPIIGaze' bold + '.' roman, Chen 2022). At least 80 % of the characters after it are in
    the body style."""
    spans = sorted((sp for sp in (line[9] if line and len(line) > 9 else ()) if sp[4].strip()), key=lambda sp: sp[5])
    if len(spans) < 2 or _span_style(spans[0]) == body or not (spans[0][2] or spans[0][3]):
        return None
    n = next((i for i, sp in enumerate(spans) if _span_style(sp) != _span_style(spans[0])), len(spans))
    lead, rest = "".join(sp[4] for sp in spans[:n]).replace(" ", ""), spans[n:]
    if not rest:
        return None
    if lead[-1:] not in RUNIN_STOPS and rest[0][4].lstrip()[:1] in RUNIN_STOPS:
        lead += rest[0][4].lstrip()[0]
    if lead[-1:] not in RUNIN_STOPS:
        return None
    body_chars = sum(len(sp[4].strip()) for sp in rest if _span_style(sp) == body)
    if body_chars < 0.8 * sum(len(sp[4].strip()) for sp in rest):
        return None
    text, acc = " ".join(words), 0
    for i, ch in enumerate(text):
        if ch == " ":
            continue
        if acc >= len(lead) or ch != lead[acc]:
            return None
        acc += 1
        if acc == len(lead):
            return i + 1
    return None


def _runin_cut(text, key):
    """The number of characters of `text` that open it with the title whose key is `key`, with the stop that
    closes the title ('Inhibitory control—', 'Missing screens.—', 'Participants.'), or None. The title ends
    at a word's end or after a dash."""
    head = text[:400]
    ends = sorted({m.end() for m in re.finditer(r"\S+", head)} | {m.end() for m in re.finditer(r"[—–]", head)})
    for e in ends:
        k = heading_key(head[:e])
        if k == key:
            while e < len(head) and head[e] in RUNIN_STOPS:
                e += 1
            return e
        if len(k) > len(key):
            return None
    return None


def _beside(a, b):
    """Box b starts to the right of box a within 60 pt, on the same baseline."""
    ov = min(a[3], b[3]) - max(a[1], b[1])
    return ov >= 0.6 * max(0.1, min(a[3] - a[1], b[3] - b[1])) and 0 <= b[0] - a[2] <= 60


def headings_found(stats):
    """`mark_headings` found the paper's headings: the size rule is off, and Rust takes the levels as set. One heading
    found by its style alone is not all of them ('References' in bold over sections set larger): the size rule stays
    on, and Rust looks for the others in the text (`heading_levels`)."""
    if stats["outline_heading"] + stats["outline_runin"] + stats["style_runin"]:
        return True
    return stats["style_heading"] + stats["numbered_heading"] > 1
