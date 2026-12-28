"""Figure text, code blocks and tables set as text."""

from __future__ import annotations

import re
from collections import Counter, defaultdict

from .mupdf_layout import ROTATED_MIN_CHARS, TEXT_TABLES
from .table_cells import _AUTHOR_YEAR_ENTRY_RE
from .common import CAPTION_RE, FIGURE_ABSTRACT_LABEL_RE, figure_box_of, PAGE_NUM_RE, _visual_lines
from .reference_lines import REF_LEAD_RE
from .reference_entries import PAGE_LABEL_RE


FIGURE_PROSE_WORDS = 20        # prose in a figure's box (a false picture over a paragraph) stays text


def reads_as_prose(text):
    """Running text: FIGURE_PROSE_WORDS words or more and two sentence ends or more."""
    return len(text.split()) >= FIGURE_PROSE_WORDS and len(re.findall(r"[.!?][\"”’)]?(?=\s|$)", text)) >= 2


def mark_figure_text(blocks, figures, page_dims, stats=None):
    """A text block inside a figure's box (the layout model's picture or an image placement, `figures`) that does
    not read as prose is the figure's own text: `FigureText` (axis labels and ticks, legends, panel labels,
    flowchart and PRISMA boxes, Suryadarma 2025 p4). Captions, headings, notes, tables and reference rows are not
    touched; a paragraph inside a false picture box stays text (Benedetto 2015 p5). Words and order are kept."""
    stats = stats if stats is not None else Counter()
    if not figures:
        return blocks
    inside = []
    for b in blocks:
        if b.kind not in ("Text", "ListItem") or not b.lines:
            continue
        w, h = page_dims.get(b.page, (612.0, 792.0))
        box = figure_box_of(b.bbox, figures.get(b.page, []), w * h)
        if box is not None:
            inside.append((b, (b.page, tuple(box))))
    # a 'figure' holding the abstract is a false picture over the paper's text: its lines, short blocks each, stay
    # text (Kashevnik 2020 p1, the abstract under a picture box, 'Abstract —The paper presents …')
    not_figures = {key for b, key in inside if FIGURE_ABSTRACT_LABEL_RE.match(b.text())}
    for b, key in inside:
        if key in not_figures:
            stats["abstract_in_figure_kept"] += 1
            continue
        t = b.text().strip()
        if reads_as_prose(t):
            stats["prose_in_figure_kept"] += 1
            continue
        # a caption set in the box, its label letter-spaced or not ('F I G U R E 2 Mean (+SEM) score …', Zhao 2018 p7)
        lead = re.sub(r"^\s*((?:[A-Za-z] ){3,}[A-Za-z])\b", lambda m: m.group(1).replace(" ", ""), t)
        if CAPTION_RE.match(lead):
            stats["caption_in_figure_kept"] += 1
            continue
        b.kind = "FigureText"
        stats["figure_text"] += 1
    return blocks


# code listings and algorithms. A monospaced face (Courier, Consolas, Menlo, Inconsolata, Source Code,
# LaTeX's typewriter faces, '…Mono'; not Monotype's faces)
MONO_FONT_RE = re.compile(r"Courier|Consol|Menlo|Monaco|Mono(?!type)|Typewriter|CMTT|LMMono|SFTT|txtt|Inconsolata|"
                          r"SourceCode|FiraCode|LucidaConsole|Andale|NimbusMon|LetterGothic|Cousine|JetBrains", re.I)
# a code operator: R's assignment and pipe, an algorithm's arrow, comparison, compound assignment
CODE_OP_RE = re.compile(r"<-|%>%|←|==|!=|\+=|:=")
# a name of code: a snake_case or dotted name called or indexed ('find_location(', 'cv.line(',
# 'landmarks[dir_indices[0]]'), an empty call ('rowwise()'), a call opened at the line's end ('mutate('), a snake_case
# name assigned at the line's start ('right_Ratio = …'); a name of one letter is mathematics ('f(x)'), not code
CODE_NAME_RE = re.compile(r"\b[a-z][a-z0-9]*(?:[_.][A-Za-z0-9]+)+\s?[(\[]|\b[a-z][A-Za-z0-9]{2,}\(\)"
                          r"|\b[a-z][A-Za-z0-9]{2,}\($|^\s*[A-Za-z][A-Za-z0-9]*_\w*\s*=\s*\S")
# a line that only code opens: an algorithm's numbered line ('3: for all …'), a statement's keyword, a bracket closing
# a call, a comment
CODE_LEAD_RE = re.compile(r"^\s*(?:\d{1,2}:\s|(?:end\s+(?:if|for|while|procedure|function)|return|else|elif|repeat|"
                          r"until|procedure|def|import)\b|Require:|Ensure:|Input:|Output:|[)\]}]+[,;]?\s*$|#\s)")
# pseudo-code set in a monospaced face opens its lines with these too ('for each …', 'do 5 times:', Bixler 2015 p18)
MONO_LEAD_RE = re.compile(r"^\s*(?:for|do|if|while|end|then)\b")
CODE_NOT_RE = re.compile(r"@|https?:|www\.|doi\b|\b(?:19|20)\d\d[a-z]?\)", re.I)   # an address, a link, a reference
# a run of plain words: a name of code in a line of prose ('… clinicaltrial.gov(NCT07078552). Informed consent was
# obtained from subjects …', Li 2026 p16; 'where med() refers to the median operation.') does not make the line code
PLAIN_RUN_RE = re.compile(r"(?:\b[a-z]{2,}[,;:]?\s+){3}[a-z]{2,}\b")
CODE_LINE_SHARE = 0.6
MONO_SHARE = 0.6


def _mono_share(b, font_styles):
    """The share of a block's characters MuPDF sets in a monospaced face (its lines centred in the block)."""
    n = mono = 0
    for s in (font_styles or {}).get(b.page, ()):
        cx, cy = (s[0] + s[2]) / 2, (s[1] + s[3]) / 2
        if not (b.x0 - 1 <= cx <= b.x1 + 1 and b.y0 - 1 <= cy <= b.y1 + 1):
            continue
        for sp in (s[9] if len(s) > 9 else ()):
            k = len(sp[4].strip())
            n += k
            mono += k * bool(MONO_FONT_RE.search(sp[0]))
    return mono / n if n else 0.0


def code_signals(b, font_styles=None):
    """(code lines, lines, operators and names of code, lead-only lines, monospaced share) of a block, its visual lines
    read one by one."""
    geoms = b.line_geoms()
    lines = [" ".join(w for i in range(f, e + 1) for w in geoms[i][1]) for f, e in _visual_lines(geoms)]
    strong = lead = code = 0
    mono = _mono_share(b, font_styles)
    for t in lines:
        s = len(CODE_OP_RE.findall(t)) + (0 if PLAIN_RUN_RE.search(t) else len(CODE_NAME_RE.findall(t)))
        ld = bool(CODE_LEAD_RE.match(t)) or (mono >= MONO_SHARE and bool(MONO_LEAD_RE.match(t)))
        strong += s
        lead += bool(ld and not s)
        code += bool(s or ld)
    return code, len(lines), strong, lead, mono


def mark_code_blocks(blocks, font_styles=None, stats=None):
    """A text block that is a piece of a code listing or an algorithm is `FigureText`: text of a float that is not
    prose, out of the body (Geller 2025 p17's R, 'dat_colnames_L2 <- dat_L2 %>%'; Khaleel 2024 p9's Python,
    'hori_right = landmarks[dir_indices[0]]'; Kasprowski 2019 p12's '3: for all mapping ∈ oldMappings … do'). A block
    is code when most of its lines (CODE_LINE_SHARE) are code — an operator or a name of code in them, or opened by a
    numbered algorithm line, a statement's keyword or a closing bracket — with an operator or a name of code in it or
    two lead-only lines, and it does not read as prose; or when it is set in a monospaced face with one such line in it
    (Bixler 2015 p18's 'for each …', Guo 2023 p5's 'repeat'; an address set so is never code). A neighbour on its page
    (just before or after it in the reading order) made of such lines, or set in a monospaced face, is code too
    ('16: Update (θ, ϕ) via backprop on L' under Zhang 2026's '14: L ← L + λ …'), and so on along the run. Never an
    address, a link or a reference entry, a caption, heading, note or table; a snippet inside a sentence stays text.
    Words and order are kept."""
    stats = stats if stats is not None else Counter()
    cand = {}
    for i, b in enumerate(blocks):
        if b.kind not in ("Text", "ListItem") or not b.lines:
            continue
        t = b.text().strip()
        if not t or CODE_NOT_RE.search(t):
            continue
        code, n, strong, lead, mono = code_signals(b, font_styles)
        if mono >= MONO_SHARE:
            # set in a monospaced face: one line of code or pseudo-code makes it so (Guo 2023 p5's 'repeat' … 'until')
            cand[i] = bool(code)
        elif code and code >= CODE_LINE_SHARE * n and not reads_as_prose(t):
            cand[i] = strong >= 1 or lead >= 2
    marked = {i for i, sure in cand.items() if sure}
    grow = sorted(marked)
    while grow:
        i = grow.pop()
        for j in (i - 1, i + 1):
            if j in cand and j not in marked and blocks[j].page == blocks[i].page:
                marked.add(j)
                grow.append(j)
    for i in sorted(marked):
        blocks[i].kind = "FigureText"
        stats["code_blocks"] += 1
    return blocks


# text of tables the extraction did not take
TURNED_LINE_RATIO = 1.5     # a line set turned: its box this many times taller than wide
TURNED_PAGE_SHARE = 0.5     # a page of turned text: this share of its characters in turned lines (`layout_tables`)
TURNED_BLOCK_WORDS = 12     # a turned block of this many words or fewer is the margin's in Rust (`is_margin`)
TEXT_TABLE_INSIDE = 0.8     # a block lies in a table's box when this share of its area does
TEXT_TABLE_SHORT = 6        # a cell's words ('Methods', 'Unclear risk', 'Digit span forward')
TEXT_TABLE_LONG = 40        # a paragraph's
REF_YEAR_RE = re.compile(r"\b(?:19|20)\d\d[a-z]?\b")


def _turned_chars(b):
    """(characters in turned lines, characters) of a block."""
    turned = total = 0
    for _k, words, box, _s in b.line_geoms():
        n = sum(len(w) for w in words)
        total += n
        turned += n * ((box[3] - box[1]) > TURNED_LINE_RATIO * (box[2] - box[0]) and n >= 2)
    return turned, total


def mark_table_text(blocks, figures=None, first=0, stats=None):
    """Text of a table the extraction did not take is `TableText`, out of the body (a kind of its own:
    Rust's role `table-text`, which the annotation and study-card passes read; figure labels and code lines
    stay `FigureText`, `figure-text`, which they do not):
    - a text block inside the box of a table the layout model found and the prose guard refused because its cells hold
      paragraphs (`figures[TEXT_TABLES]`: Young 2015 p48's 'Methods' | 'Parallel-group RCT: 2 intervention groups …',
      a Cochrane review's characteristics of studies; Shehu 2021 p26; Kim 2017 p4), after the paper's first page
      (`first`: an article-information box there is front matter), when the box holds short cells (two at least, and
      no fewer than its paragraphs);
    - on a page of turned text (a landscape table on a portrait page, Ohly 2016 p9), a block of more than
      TURNED_BLOCK_WORDS words set turned (shorter ones are the margin's in Rust).
    Never a caption, heading, note, a reference entry (the model boxes pieces of a reference list too: Chaves 2020
    p11) or a page number. Words and order are kept."""
    stats = stats if stats is not None else Counter()

    def inside(b, x):
        area = max(1e-6, (b.x1 - b.x0) * (b.y1 - b.y0))
        return (max(0.0, min(b.x1, x[2]) - max(b.x0, x[0])) * max(0.0, min(b.y1, x[3]) - max(b.y0, x[1]))
                >= TEXT_TABLE_INSIDE * area)

    # a box over running text is no table (Lancry-Dayan 2018 p4: two columns of paragraphs under one box): a table set
    # as text has short cells, two at least and as many as paragraphs of TEXT_TABLE_LONG words. The cells counted are
    # the box's text blocks, a figure's or code's (`FigureText`, marked before) and the table's own (`TableText`: none
    # yet on the pipeline's one pass; counted so that a second pass over the same blocks decides the same boxes)
    tables = {}
    for p0, boxes in ((figures or {}).get(TEXT_TABLES) or {}).items():
        for x in boxes:
            words = [b.word_count() for b in blocks
                     if b.page == p0 and b.kind in ("Text", "ListItem", "FigureText", "TableText") and b.lines
                     and inside(b, x)]
            short = sum(1 for n in words if n <= TEXT_TABLE_SHORT)
            if short >= 2 and short >= sum(1 for n in words if n >= TEXT_TABLE_LONG):
                tables.setdefault(p0, []).append(x)
            else:
                stats["text_table_box_over_prose"] += 1
    per_page = defaultdict(lambda: [0, 0])
    for b in blocks:
        if b.kind in ("Text", "ListItem", "Caption") and b.lines:
            t, n = _turned_chars(b)
            per_page[b.page][0] += t
            per_page[b.page][1] += n
    turned_pages = {p for p, (t, n) in per_page.items() if n >= ROTATED_MIN_CHARS and t >= TURNED_PAGE_SHARE * n}
    for b in blocks:
        if b.kind not in ("Text", "ListItem") or not b.lines:
            continue
        t = b.text().strip()
        if (not t or PAGE_NUM_RE.match(t) or PAGE_LABEL_RE.match(t) or CAPTION_RE.match(t)
                or _AUTHOR_YEAR_ENTRY_RE.search(t) or (REF_LEAD_RE.match(t) and REF_YEAR_RE.search(t))):
            continue
        if b.page > first and any(inside(b, x) for x in tables.get(b.page, ())):
            b.kind = "TableText"
            stats["text_table_blocks"] += 1
            continue
        if b.page in turned_pages and b.word_count() > TURNED_BLOCK_WORDS:
            tc, n = _turned_chars(b)
            if n and tc >= TURNED_PAGE_SHARE * n:
                b.kind = "TableText"
                stats["turned_table_blocks"] += 1
    return blocks
