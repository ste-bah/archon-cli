"""Cover and contents pages: what a publisher or repository puts before the paper's first page."""

from __future__ import annotations

import re
import unicodedata
from collections import Counter, defaultdict

from .common import FIGURE_ABSTRACT_LABEL_RE, PAGE_NUM_RE


# a phrase each source prints on its cover sheet and nowhere in a paper, with the most words such a sheet
# has (the 28 PDFs of the 499 that open with sheets, each read by eye: 2026-10-01); the first that matches names it
COVER_SIGNS = (
    ("Pure portals (Tilburg, King's College London)", re.compile(r"Take down policy"), 600),
    ("CentAUR (Reading)", re.compile(r"All outputs in CentAUR"), 600),
    ("OUKA (Osaka)", re.compile(r"Institutional Knowledge Archive"), 600),
    ("eScholarship (University of California)", re.compile(r"Previously Published Works"), 600),
    ("Digital Library of the Faculty of Arts (Masaryk)", re.compile(r"Digital Library of the Faculty of Arts"), 600),
    ("LSE Research Online", re.compile(r"LSE Research Online is the repository"), 600),
    ("Enlighten (Glasgow)", re.compile(r"Enlighten\s*[–-]\s*Research publications"), 600),
    # after the repositories, whose sheets may quote it (CentAUR: 'To link to this article DOI: …')
    ("Taylor & Francis", re.compile(r"To link to this article|Submit your article to this journal|"
                                    r"Full Terms & Conditions of access and use"), 600),
    ("Cochrane Library", re.compile(r"www\.cochranelibrary\.com"), 300),
    ("Springer Nature (Article in Press)",
     re.compile(r"We are providing an unedited version of this manuscript to give early access"), 600),
    # an author's notice before an arXiv copy (Chen (Zhaokang) 2022): a page of the notice alone
    ("an author's notice", re.compile(r"This is the accepted version of an article accepted by"), 150),
)
# a sheet without a known phrase: a short page whose title the next page opens with
COVER_MAX_WORDS = 300
COVER_MAX_SHEETS = 3            # sheets in a row (Greenaway 2023: CentAUR's two, then Taylor & Francis's)
COVER_BETWEEN_WORDS = 30        # a page this short between two sheets is one too (CentAUR's logo page)
COVER_TITLE_MIN_CHARS = 25
COVER_TITLE_BLOCKS = 6          # the next page's opening blocks searched for the title
# a contents row: a dot leader ('Introduction . . . . . 2', 'ABSTRACT.......')
CONTENTS_LEADER_RE = re.compile(r"\.(?:\s?\.){4,}")
CONTENTS_TITLE_RE = re.compile(r"(?i)^\s*(table\s+of\s+)?contents\s*$")
CONTENTS_PAGE_ROWS = 5          # a page of contents: this many rows, and little else
CONTENTS_OTHER_WORDS = 40
CONTENTS_SCAN_PAGES = 6         # contents rows are looked for this far from the start, until the paper begins
RUNNING_TEXT_WORDS = 40         # a block this long that is not contents: the paper has begun
# a publisher's sheet labels its own blocks: its summary, its highlights, its citation line (Nascimento 2025, einstein
# (São Paulo) p1: '❚ In Brief' over a 61-word summary, '❚ Highlights', '❚ How to cite this article:'); a paragraph
# under one is the sheet's, not the paper begun. Not 'Summary': it labels the paper's own abstract (8 page 1s
# of the 499: Dux 2009, Simons 2016 …). Not 'How to cite' as a sign of the page: the paper's own first page prints it
# too (Nascimento p2, Jung 2015).
SHEET_LABEL = r"(?:in\s+brief|(?:research\s+)?highlights|how\s+to\s+cite(?:\s+this\s+(?:article|paper))?)"
SHEET_LABEL_RE = re.compile(rf"(?i)^\W*{SHEET_LABEL}\s*(?:[:—–.•■▪-]|$)")   # at a block's start, or its first line
SHEET_LABEL_ALONE_RE = re.compile(rf"(?i)^\W*{SHEET_LABEL}\W*$")            # a block that is the label and nothing else


def _words_key(t):
    return re.sub(r"[\W_]+", "", unicodedata.normalize("NFKC", t or "").lower())


def cover_sign(blocks, page=0):
    """(source, phrase) when the page (0-indexed: page 1) carries a cover sheet's phrase, else None. Read on the
    blocks as extracted, before the running heads go: Cochrane prints its name on every page."""
    first = [b for b in blocks if b.page == page]
    words = sum(b.word_count() for b in first)
    text = " ".join(" ".join(b.text().split()) for b in sorted(first, key=lambda b: (b.y0, b.x0)))
    for source, pat, most in COVER_SIGNS:
        m = pat.search(text)
        if m and words <= most:
            return source, m.group(0)
    return None


def cover_sheets(blocks):
    """The sheets before the paper, as [(page, source, phrase)] (0-indexed pages), from page 1 on: a page carrying a
    sheet's phrase, or a page of fewer than COVER_BETWEEN_WORDS words between two such pages; at most
    COVER_MAX_SHEETS. Read on the blocks as extracted (`cover_sign`)."""
    sheets = []
    for p in range(COVER_MAX_SHEETS):
        sign = cover_sign(blocks, p)
        if sign is None and sheets and sum(b.word_count() for b in blocks if b.page == p) < COVER_BETWEEN_WORDS:
            nxt = cover_sign(blocks, p + 1)
            sign = (nxt[0], "a short page between sheets") if nxt else None
        if sign is None:
            break
        sheets.append((p, *sign))
    return sheets


def under_sheet_label(b, page):
    """True when block `b` sits under a publisher's sheet label (SHEET_LABEL_RE): the label opens the block
    or its first line ('In Brief: …', '❚ In Brief' then the text), or the nearest block above it in its column (`page`:
    the blocks of its page) is the label alone. Nascimento 2025 p1: '❚ In Brief' is a block of its own whose box
    reaches 2 pt into the summary's, so 'above' is read by the tops and bottoms of both boxes."""
    if SHEET_LABEL_RE.match(b.text()) or SHEET_LABEL_RE.match(" ".join(b.lines[0][1])):
        return True
    above = [x for x in page if x is not b and x.y0 < b.y0 and x.y1 < b.y1 and min(x.x1, b.x1) > max(x.x0, b.x0)]
    return bool(above) and bool(SHEET_LABEL_ALONE_RE.match(max(above, key=lambda x: x.y0).text()))


def begins_paper(b, page):
    """A block that shows the paper has begun on its page (`page`: the blocks of that page): the abstract's
    label at its start or on its first line ('Abstract', 'ABSTRACT', 'Abstract:', 'Abstract —The …':
    FIGURE_ABSTRACT_LABEL_RE), or a paragraph of RUNNING_TEXT_WORDS words or more that is not contents and not under a
    publisher's sheet label (`under_sheet_label`, Nascimento 2025's 61-word 'In Brief' summary is the sheet's,
    not the paper's). Pictures and tables never do."""
    if b.kind in ("Picture", "Table") or not b.lines:
        return False
    if FIGURE_ABSTRACT_LABEL_RE.match(b.text()) or FIGURE_ABSTRACT_LABEL_RE.match(" ".join(b.lines[0][1])):
        return True
    return b.word_count() >= RUNNING_TEXT_WORDS and not is_contents_block(b) and not under_sheet_label(b, page)


def title_cover(blocks, stats=None):
    """('title repeated on page 2', title) when page 1 is a short page whose title the next page opens with, else
    None. Read after the running heads go, which repeat a manuscript's title on every page. A page 1 on which the
    paper has begun (`begins_paper`: its abstract's label, or a paragraph) is no cover, whatever page 2 repeats: a
    manuscript's title-and-abstract page would lose its abstract to front matter; such a page is counted
    in `stats` ('title_cover_declined') so a run's log shows the decision. A paragraph under a publisher's sheet
    label ('In Brief', 'Highlights', 'How to cite') is the sheet's and leaves it a cover (Nascimento 2025).
    The phrase rules (`cover_sheets`) are not this rule and still take a sheet that quotes the abstract."""
    first = [b for b in blocks if b.page == 0]
    if not first or sum(b.word_count() for b in first) >= COVER_MAX_WORDS:
        return None
    key = _words_key(" ".join(b.text() for b in first))
    # a line printed at the same place on both pages heads them (Taeger 2022, a web page printed on two pages)
    heads = {(_words_key(b.text()), round(b.y0 / 4)) for b in first}
    nxt = sorted((b for b in blocks if b.page == 1 and b.kind is None
                  and not any((_words_key(b.text()), round(b.y0 / 4) + d) in heads for d in (-1, 0, 1))),
                 key=lambda b: (b.y0, b.x0))
    for b in nxt[:COVER_TITLE_BLOCKS]:
        t = " ".join(b.text().split())
        k = _words_key(t)
        if len(k) >= COVER_TITLE_MIN_CHARS and len(t.split()) >= 4 and k in key:
            if any(begins_paper(x, first) for x in first):
                if stats is not None:
                    stats["title_cover_declined"] += 1
                return None
            return "title repeated on page 2", t[:80]
    return None


def contents_rows(b):
    """(contents rows, rows) of a block: lines, or a table's cells (the layout model reads a page of contents as a
    table: Young 2015 pp. 2–4). A contents row has a dot leader and a word (not a rule of dots: Green 2003)."""
    if b.kind == "Table":
        rows = re.findall(r"<t[dh][^>]*>(.*?)</t[dh]>", b.html or "", re.S)
    else:
        rows = [" ".join(w) for _k, w in b.lines]
    return sum(bool(CONTENTS_LEADER_RE.search(r) and re.search(r"[^\W\d_]{2}", r)) for r in rows), len(rows)


def is_contents_block(b):
    """A block of contents rows: at least half its lines, or CONTENTS_PAGE_ROWS of a table's cells."""
    if b.kind not in (None, "Text", "ListItem", "Table") or not b.lines:
        return False
    n, of = contents_rows(b)
    return n >= CONTENTS_PAGE_ROWS if b.kind == "Table" else n > 0 and 2 * n >= of


def front_pages(blocks, covers):
    """The pages before the paper and the contents rows near its start, as (first content page, set of
    front pages, contents blocks). `covers` are the sheets before the paper. From the page after them, each page is
    read until one holds running text that is not contents (a block of RUNNING_TEXT_WORDS words), at most
    CONTENTS_SCAN_PAGES pages: its contents rows, and the 'Contents' title over them, are front matter (Donker 2014
    p1, under the abstract), and a page of contents rows and little else is a front page (Young 2015 pp. 2–4,
    after its cover; Schneegans pp. 2–4, after a title page). The first content page is the first that is not a
    front page."""
    by_page = defaultdict(list)
    for b in blocks:
        by_page[b.page].append(b)
    front = {p for p, *_ in covers}
    start = max(front) + 1 if front else 0
    rows_of = []
    for p in range(start, start + CONTENTS_SCAN_PAGES):
        pb = by_page.get(p, [])
        rows = [b for b in pb if is_contents_block(b)]
        if rows:
            ids = {id(b) for b in rows}
            titles = [b for b in pb if id(b) not in ids and CONTENTS_TITLE_RE.match(b.text())]
            rows += titles
            ids |= {id(b) for b in titles}
            rest = [b for b in pb if id(b) not in ids]
            n_rows = sum(contents_rows(b)[0] for b in rows)
            other = sum(b.word_count() for b in rest if not PAGE_NUM_RE.match(b.text().strip()))
            if n_rows >= CONTENTS_PAGE_ROWS and other < CONTENTS_OTHER_WORDS:
                front.add(p)
                rows = pb
            rows_of.extend(rows)
        else:
            rest = pb
        if any(b.word_count() >= RUNNING_TEXT_WORDS and b.kind != "Table" for b in rest):
            break
    pages = sorted(by_page)
    first = next((p for p in pages if p not in front), 0)
    return first, front, rows_of


def mark_front_pages(blocks, covers, stats=None, log=None):
    """Every block of the sheets before the paper (`covers`, from `cover_sheets`; else `title_cover`) and of the
    contents pages, and the contents rows near the start, are 'FrontMatter', before `mark_headings`, which
    reads only blocks without a kind. Pictures and tables keep theirs. Returns the first content page (0-indexed),
    which the first-page passes read in place of page 1."""
    stats = stats if stats is not None else Counter()
    log = log if log is not None else []
    if not covers:
        sign = title_cover(blocks, stats)
        covers = [(0, *sign)] if sign else []
    first, front, rows = front_pages(blocks, covers)
    marked = 0
    for b in rows:
        if b.kind not in ("Picture", "Table"):  # a table of contents stays a table: it never reaches the paragraphs
            b.kind = "FrontMatter"
            marked += 1
    for p, source, why in covers:
        stats["cover_pages"] += 1
        log.append({"page": p + 1, "status": "cover", "source": source, "why": why})
    for b in blocks:
        if b.page in front and b.kind not in ("Picture", "Table", "FrontMatter"):
            b.kind = "FrontMatter"
            marked += 1
    contents = sorted(front - {p for p, *_ in covers})
    if contents:
        stats["contents_pages"] += len(contents)
        log.append({"pages": [p + 1 for p in contents], "status": "contents pages"})
    if rows:
        stats["contents_blocks"] += sum(1 for b in rows if b.page not in front)
    stats["front_matter_blocks"] += marked
    if first:
        stats["first_content_page"] = first + 1
    return first
