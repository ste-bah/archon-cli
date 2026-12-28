"""PyMuPDF engine: characters, accents and the cells built from them."""

from __future__ import annotations

import re
import unicodedata
from collections import defaultdict

from .glyph_tables import font_characters


# Spacing accents that MuPDF emits as separate glyphs, with the combining mark poppler
# attaches to the letter underneath ("Lind´en" → "Lindén" = e + U+0301). In the
# corpus of research papers that this reader was measured on, 1,005 paragraph rows in 147 documents carry
# such marks (names, math hats).
ACCENT_COMBINING = {
    "\u00b4": "\u0301", "\u0060": "\u0300", "\u02c6": "\u0302", "\u02dc": "\u0303", "\u00af": "\u0304",
    "\u02d8": "\u0306", "\u02d9": "\u0307", "\u00a8": "\u0308", "\u02da": "\u030a", "\u02dd": "\u030b",
    "\u02c7": "\u030c", "\u00b8": "\u0327", "\u02db": "\u0328",
}
_CELL_ACCENT_RE = re.compile("([" + "".join(ACCENT_COMBINING) + "])([^\\W\\d_])")


def attach_accents(chars):
    """[(char, bbox)] of one MuPDF line → its text, with every spacing accent whose centre lies
    over a neighbouring letter (the next one first, as MuPDF emits the accent before its letter)
    attached to that letter as a combining mark, after it. An accent over no letter stays."""
    marks = defaultdict(list)
    drop = set()
    for i, (c, bb) in enumerate(chars):
        comb = ACCENT_COMBINING.get(c)
        if comb is None:
            continue
        cx = (bb[0] + bb[2]) / 2
        for j in (i + 1, i - 1):
            if 0 <= j < len(chars) and chars[j][0].isalpha() and chars[j][1][0] - 0.5 <= cx <= chars[j][1][2] + 0.5:
                marks[j].append(comb)
                drop.add(i)
                break
    return "".join(c + "".join(marks.get(i, ())) for i, (c, _) in enumerate(chars) if i not in drop)


LIGATURES = {"ﬀ": "ff", "ﬁ": "fi", "ﬂ": "fl", "ﬃ": "ffi", "ﬄ": "ffl", "ﬅ": "st", "ﬆ": "st"}
# the Latin ligatures and the Hebrew and Arabic presentation forms: the characters MuPDF reads as their letters
PRESENTATION_FORM_RE = re.compile("[\ufb00-\ufdff\ufe70-\ufefc]")


def text_blocks(page, flags, keep_ligatures):
    """The page's text blocks with their characters (`rawdict`), ligatures and presentation forms read as their letters.
    MuPDF does that itself, but PyMuPDF (1.28.2) raises on a page with such a form that has no letters, as U+FD3E and
    U+FD3F, the ornate parentheses of Arabic text. That page is read again with every form kept (`keep_ligatures`, the
    flag), and the forms are spelt out here, laid out as MuPDF does: the first letter has the glyph's box, and the
    others stand at its end without a width."""
    try:
        return [b for b in page.get_text("rawdict", flags=flags)["blocks"] if b.get("type") == 0]
    except SystemError:
        blocks = [b for b in page.get_text("rawdict", flags=flags | keep_ligatures)["blocks"] if b.get("type") == 0]
    for span in (span for b in blocks for line in b["lines"] for span in line["spans"]):
        chars = []
        for ch in span["chars"]:
            letters = unicodedata.normalize("NFKC", ch["c"]) if PRESENTATION_FORM_RE.match(ch["c"]) else ch["c"]
            _x0, y0, x1, y1 = ch["bbox"]
            chars.append({**ch, "c": letters[0]})
            chars += [{**ch, "c": c, "bbox": (x1, y0, x1, y1)} for c in letters[1:]]
        span["chars"] = chars
    return blocks


# MuPDF (PyMuPDF 1.28.2 / MuPDF 1.29) keeps only the low 16 bits of a character it reads from a glyph's name in a
# simple font: 𝜂 U+1D702, named 'u1D702', arrives as 휂 U+D702, a Korean letter. The font's own glyph names say which of
# the two the page has: the letter is restored where a name stands for a character beyond U+FFFF with these low 16 bits
# and none stands for the Korean letter. A font whose names say neither and whose own name contains "math" holds the
# Mathematical Alphanumeric Symbol (U+1D400–U+1D7FF); every other character of the range is real Hangul and stays.
HANGUL = range(0xAC00, 0xD800)
TRUNCATED_MATH = range(0xD400, 0xD800)


def restore_math_char(c, font, stats, named=lambda font: ()):
    """`c`, or the character it was cut from. `named`: font name → the characters its glyph names stand for."""
    if ord(c) not in HANGUL:
        return c
    names = named(font)
    if c not in names:
        whole = [w for w in (chr(ord(c) + 0x10000), chr(ord(c) + 0x20000)) if w in names]
        if not whole and ord(c) in TRUNCATED_MATH and "math" in (font or "").lower():
            whole = [chr(ord(c) + 0x10000)]
        if len(whole) == 1:
            stats["math_restored"] += 1
            return whole[0]
    stats["hangul_left"] += 1
    return c


def named_characters(doc, page, read):
    """A function: a font's name, as MuPDF prints it on this page → the characters the glyph names of the simple fonts
    of that name stand for. Fonts are read when first asked for and kept in `read` ({xref: characters}). Type 0 fonts
    are left out: MuPDF reads their characters from a map, whole."""
    by_font = {}

    def named(font):
        if font not in by_font:
            by_font[font] = set()
            for xref, _ext, kind, base, *_rest in page.get_fonts(full=False):
                # MuPDF keeps 31 bytes of a font's name, the subset's prefix among them
                if kind not in ("Type0", "Type3") and re.sub(r"^.{6}\+", "", base[:31]) == font:
                    if xref not in read:
                        read[xref] = font_characters(doc, xref)
                    by_font[font] |= read[xref]
        return by_font[font]
    return named


UNMAPPED = "\ufffd"     # MuPDF's character for a glyph its font maps to none
# Code points that no page shows: control codes (tab, line feed and carriage return are white space), which MuPDF gives
# for a Type 3 glyph without a map, its code being all it has; and Unicode's noncharacters, which a font's own map can
# name (LuaTeX writes U+FFFF for a missing character).
NO_CHARACTER_RE = re.compile("[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f\ufdd0-\ufdef" + "".join(
    chr(plane + last) for plane in range(0, 0x110000, 0x10000) for last in (0xFFFE, 0xFFFF)) + "]")


def without_no_characters(text, stats):
    """`text` with U+FFFD for every code point that is no character, counted."""
    text, n = NO_CHARACTER_RE.subn(UNMAPPED, text)
    stats["no_character"] += n
    return text


def cells_hold_cut_letters(stats):
    """Whether a Korean letter (U+D400–D7FF) in a table cell that kept pymupdf4llm's text, which names no font, is a
    letter cut to 16 bits: such letters were restored in this document's characters, and no Hangul was among them."""
    return stats["math_restored"] > 0 and stats["hangul_left"] == 0


def kept_cell(text, cut, stats):
    """A cell's text as the engine writes it; its own characters pass through unchanged. `cut`: see above."""
    if cut:
        text = "".join(chr(ord(c) + 0x10000) if ord(c) in TRUNCATED_MATH else c for c in text)
    return without_no_characters(text, stats)


SURROGATE_RE = re.compile("[\ud800-\udfff]")


def join_surrogates(chars, stats):
    """[(char, bbox)] with each high and low surrogate that follow each other joined into the one character they
    encode, in the first half's box. A half without its partner is no character, and UTF-8 cannot write it (a font's
    map can give one: Latin Modern's has U+D800 for a glyph): it is dropped and counted."""
    out = []
    for c, bb in chars:
        if "\udc00" <= c <= "\udfff" and out and "\ud800" <= out[-1][0] <= "\udbff":
            high, bb = out.pop()
            c = (high + c).encode("utf-16", "surrogatepass").decode("utf-16")
        out.append((c, bb))
    kept = [(c, bb) for c, bb in out if not SURROGATE_RE.match(c)]
    stats["lone_surrogates"] += len(out) - len(kept)
    return kept


def cells_from_chars(cells, fallback, line_chars, table_bbox, stats):
    """A table's grid filled from the engine's own characters: every character whose
    centre lies in a cell box of pymupdf4llm's cell matrix, line by line, accent-attached. The
    characters are already math-restored and ligature-expanded, so cells get what the prose
    gets, and an unmapped glyph that is not repaired is U+FFFD, as in pymupdf4llm's text. An empty
    cell box keeps pymupdf4llm's text for that cell (counted); a table without a cell matrix keeps
    pymupdf4llm's grid (counted)."""
    if not cells:
        stats["tables_without_cells"] += 1
        return fallback
    tx0, ty0, tx1, ty1 = table_bbox
    # the table's characters only, each with its line key, so a cell never reads outside the table
    chars = []
    for bi, blines in enumerate(line_chars):
        for li, lc in enumerate(blines):
            for c, bb in lc:
                cx, cy = (bb[0] + bb[2]) / 2, (bb[1] + bb[3]) / 2
                if tx0 - 1 <= cx <= tx1 + 1 and ty0 - 1 <= cy <= ty1 + 1:
                    chars.append(((bi, li), c, bb, cx, cy))
    grid = []
    for r, row in enumerate(cells):
        out = []
        for k, box in enumerate(row or []):
            if box is None:
                out.append("")
                continue
            x0, y0, x1, y1 = box
            lines = defaultdict(list)
            for key, c, bb, cx, cy in chars:
                if x0 <= cx < x1 and y0 <= cy < y1:  # half-open: a border character lands in one cell only
                    lines[key].append((c, bb))
            text = " ".join(" ".join(attach_accents(lines[key]) for key in sorted(lines)).split())
            if not text:
                fb = fallback[r][k] if r < len(fallback) and k < len(fallback[r]) else ""
                if fb:
                    stats["cells_from_extract"] += 1
                    text = fb
            out.append(text)
        grid.append(out)
    return grid


def attach_cell_accents(text):
    """Table cells carry no glyph boxes: a spacing accent directly followed by a letter is
    attached to that letter (MuPDF's order, as in the line stream). Ligature code points are
    expanded, as in the prose."""
    text = "".join(LIGATURES.get(c, c) for c in text)
    return _CELL_ACCENT_RE.sub(lambda m: m.group(2) + ACCENT_COMBINING[m.group(1)], text)


_WORD_RE = re.compile(r"[^\W_]+")
PROSE_CELL_WORDS = 40
# an entry number in a table's cell: a cell of its own ('153.', '[32]'), or at a cell's start or after an entry's
# end ('… BF01238028. [2] G. Chanel', '… 1510. 40. *Chen') followed by an author
_GRID_REF_LABEL_RE = re.compile(r"^\s*\[?(\d{1,3})[\].]?\s*$")
_GRID_REF_LEAD_RE = re.compile(r"(?:^|[.;]\s+)\[?(\d{1,3})(?:\]|\.)\s+\*?[A-ZÀ-Þ]")
_GRID_YEAR_RE = re.compile(r"\b(?:19|20)\d\d[a-z]?\b")


def _grid_ref_numbers(grid):
    """The entry numbers a grid's cells hold (0 left out)."""
    nums = set()
    for r in grid:
        for c in r:
            m = _GRID_REF_LABEL_RE.match(c)
            if m:
                nums.add(int(m.group(1)))
            nums.update(int(x) for x in _GRID_REF_LEAD_RE.findall(c))
    nums.discard(0)
    return nums


def reference_list_piece(grid):
    """A piece of a reference list cut into several tables (Kim 2018 p12: seven boxes, three holding one or two
    entries each): an entry number and a year. Asked only on a page where another table is a reference list."""
    return bool(_grid_ref_numbers(grid)) and bool(_GRID_YEAR_RE.search(" ".join(c for r in grid for c in r)))


def reference_list_grid(grid):
    """A reference list the layout model read as a table (Garrett 2024 p19, entries 153-190 as two
    number columns and two text columns; Kim 2018 p11-12, de Greeff 2018 p7, Elsevier columns): 3 or more
    entry numbers, most of them consecutive, about one year per entry, 10 or more words per entry, mostly
    words rather than figures, and nearly every cell an entry number alone or a line of text (6 or more
    words). A table of numbered questionnaire items has no years; a table of studies (Weinstein 2018's
    probe wordings, a review's ID, author, year and method columns) has short cells."""
    cells = [c.strip() for r in grid for c in r if c.strip()]
    if sum(1 for c in cells if _GRID_REF_LABEL_RE.match(c) or len(_WORD_RE.findall(c)) >= 6) < 0.8 * len(cells):
        return False
    nums = _grid_ref_numbers(grid)
    if len(nums) < 3:
        return False
    s = sorted(nums)
    if sum(1 for a, b in zip(s, s[1:]) if b - a == 1) < 0.7 * (len(s) - 1):
        return False
    text = " ".join(c for r in grid for c in r)
    words = _WORD_RE.findall(text)
    if len(_GRID_YEAR_RE.findall(text)) < 0.6 * len(s) or len(words) < 10 * len(s):
        return False
    return sum(1 for w in words if not w.isdigit()) >= 0.7 * len(words)


def prose_like(grid):
    """Why a layout 'table' is really prose, or None. The layout model labels whole
    pages of some Elsevier papers, and ARTICLE INFO boxes, as tables. A grid is rejected when
    fewer than 2 of its columns carry text, when at least half of its words sit in cells of
    40 words or more (paragraph-sized cells), when it reads as running text split into
    line-sized cells (a two-column page), or when it is a reference list."""
    if reference_list_grid(grid):
        return "reference-list"
    cols = max((len(r) for r in grid), default=0)
    if sum(1 for k in range(cols) if any(k < len(r) and r[k].strip() for r in grid)) < 2:
        return "one-column"
    words = [len(_WORD_RE.findall(c)) for r in grid for c in r]
    total = sum(words)
    if total and sum(n for n in words if n >= PROSE_CELL_WORDS) >= 0.5 * total:
        return "paragraph-cells"
    # a two-column page read as a 2-column table: at most 3 text columns, most cells line-sized
    # (6+ words), and most of those mid-sentence fragments (lower-case start or no final stop)
    ncols = sum(1 for k in range(cols) if any(k < len(r) and r[k].strip() for r in grid))
    cells = [c.strip() for r in grid for c in r if c.strip()]
    if ncols <= 3 and len(cells) >= 6:
        long_ = [c for c in cells if len(_WORD_RE.findall(c)) >= 6]
        if len(long_) >= 0.6 * len(cells):
            frag = [c for c in long_ if c[0].islower() or not re.search(r"[.!?:;)\]]$", c)]
            if len(frag) >= 0.5 * len(long_):
                return "prose-lines"
    # a definition list set with colon leaders ("Null hypothesis | : All means are equal")
    rows = [[c.strip() for c in r if c.strip()] for r in grid]
    rows = [r for r in rows if r]
    # (a label ending in a colon is a header style, as in Brousseau Table 1 "Hyperparameter: | Choice Set")
    if rows and all(len(r) == 2 for r in rows) and all(r[1].startswith(":") for r in rows):
        return "definition-list"
    return None


def prose_column(grid):
    """Index of a first or last grid column that is running prose: a layout box that
    runs over into the other text column carries its lines as one extra column of line-sized
    mid-sentence fragments. None when neither edge column reads so."""
    cols = max((len(r) for r in grid), default=0)
    if cols < 3:
        return None
    for k in (cols - 1, 0):
        cells = [r[k].strip() for r in grid if k < len(r) and r[k].strip()]
        if len(cells) < 6:
            continue
        long_ = [c for c in cells if len(_WORD_RE.findall(c)) >= 6]
        if len(long_) < 0.6 * len(cells):
            continue
        frag = [c for c in long_ if c[0].islower() or not re.search(r"[.!?:;)\]]$", c)]
        if len(frag) >= 0.5 * len(long_):
            return k
    return None


def across_gutter(col_boxes, rest_boxes, page_w):
    """The prose column lies in the other text column: the page's centre line falls
    in the gap between it and the rest of the table, so the table itself fits in one column.
    A description column of a full-width table (Ansari Table 1) touches the next column."""
    mid = page_w / 2
    cx0, cx1 = min(c[0] for c in col_boxes), max(c[2] for c in col_boxes)
    rx0, rx1 = min(c[0] for c in rest_boxes), max(c[2] for c in rest_boxes)
    if cx0 >= rx1:  # prose column on the right
        return max(rx1, max(c[2] for c in rest_boxes)) <= mid + 12 and cx0 >= mid - 12
    if cx1 <= rx0:  # on the left
        return cx1 <= mid + 12 and rx0 >= mid - 12
    return False
