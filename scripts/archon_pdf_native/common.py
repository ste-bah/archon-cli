"""What several stages share: block helpers, and the page-number, caption and font-face patterns."""

from __future__ import annotations

import html as html_mod
import re

from .model import RawBlock


PAGE_NUM_RE = re.compile(r"^\d{1,4}$")
# A caption opens with its label: the word, its number, then the caption's own start (the code once read 'Fig.'
# and 'Supplementary …' so, while 'Figure', 'Table', 'Exhibit' and 'Chart' were a label by the word alone: 364 rows of
# running text in 166 PDFs of a corpus of research papers stored as captions then, 'Figure 7 shows …', 'Table 3 summarizes …').
# - the number: digits with a capital before ('S2', 'A1', 'A.1'), a dotted or dashed number read whole ('3.2', '1–3'),
#   or an upper-case Roman numeral ('TABLE IV', IEEE); a panel's letter set against it is part of it ('2B', '7a');
# - then anything but the running text's: a lower-case word ('Figure 7 shows …', 'Figure 2B shows …'), a comma or a
#   semicolon ('Figure 13, 14, and 15 show …', 'Figure 7a,b show …'), or either after a parenthesis ('Figure 3(b)
#   reports …', 'Fig. 13(a), the iris plane …', 'Fig. 2 (A) and Fig. 2 (B) present …'). The end ('Table 8'), a stop,
#   colon, bar or dash ('Fig. 3.', 'FIGURE 2 |'), a capitalised word ('TABLE 1 Overview') or a parenthesis before one
#   ('Figure 1 (color online).', 'Table 1 (continued)') are the caption's. Rust's `is_caption_text` reads a Text block
#   the same way; Rust takes a `Caption` block as set, so this decides for the blocks it marks.
# - a label without a number is one only before a stop or colon and a capital ('TABLE. Demographics of …', JAMA).
_LABEL_NUM = (r"(?:(?:(?-i:[A-Z])[.-]?)?\d+(?:[.\-–]\d+)*(?![.\-–]?\d)"
              r"(?:[A-Za-z](?![A-Za-z])|(?![A-Za-z](?![A-Za-z])))|(?-i:[IVXL]+)(?![A-Za-z]))")
_RUNNING_TEXT_NEXT = r"\s*(?:(?-i:[a-z])|[,;])"
_LABEL_END = _LABEL_NUM + r"(?!" + _RUNNING_TEXT_NEXT + r"|\s*\([^)]*\)" + _RUNNING_TEXT_NEXT + r")"
CAPTION_RE = re.compile(r"^(?:(?:(?:Figure|Table|Exhibit|Chart)\.?|Fig\.?)\s*" + _LABEL_END + r"|"
                        r"(?:Figure|Table|Exhibit|Chart)\s*[.:]\s*(?-i:[A-Z])|"
                        r"(?:Supplementary|Supplemental|Suppl\.)\s+(?:Figure|Fig\.?|Table)\s*" + _LABEL_END + ")", re.IGNORECASE)
LIST_RE = re.compile(r"^([•◦⁃\-\*]|\d{1,2}[.)]|[a-z][.)])\s")
TERMINAL_PUNCT = (".", "!", "?", ";", ":", ",")


def cluster(sorted_vals, tol):
    """1-D clustering: representative value per group of near-equal coordinates."""
    reps = []
    for v in sorted_vals:
        if not reps or v - reps[-1] > tol:
            reps.append(v)
    return reps


def nearest(reps, v):
    return min(reps, key=lambda r: abs(r - v))


def _block_from_lines(page, geoms):
    """Build a RawBlock from [(key, words, box, sizes)] — used when a poppler block is
    cut into paragraphs or several single-line blocks are joined into one."""
    nb = RawBlock(page)
    # Fresh sequential keys: lines joined from several poppler blocks all carry
    # line_num 0 and would overwrite each other's geometry.
    for k, (_old, words, box, sizes) in enumerate(geoms):
        nb.lines.append((k, list(words)))
        nb.line_boxes[k] = list(box)
        nb.line_sizes[k] = list(sizes)
        nb.sizes.extend(sizes)
        nb.x0 = min(nb.x0, box[0])
        nb.y0 = min(nb.y0, box[1])
        nb.x1 = max(nb.x1, box[2])
        nb.y1 = max(nb.y1, box[3])
    return nb


def _median(vals, default=0.0):
    if not vals:
        return default
    s = sorted(vals)
    return s[len(s) // 2]
MATH_FONT_RE = re.compile(r"Math|CMMI|CMSY|CMEX|MSBM|MSAM|Symbol|rsfs|esint|wasy|Euclid|MTSY|MTEX|MT-Extra", re.I)


def _visual_lines(geoms):
    """A block's lines as they read on the page: poppler splits a line at a wide gap ('4.2' | 'The NISLGaze
    Dataset', Chen 2022 p7), so consecutive lines on the same baseline are one. [(first, last) indices]."""
    out = []
    for i, (_k, _w, box, _s) in enumerate(geoms):
        if out:
            a, b_ = geoms[out[-1][0]][2], box
            ov = min(a[3], b_[3]) - max(a[1], b_[1])
            if ov >= 0.6 * max(0.1, min(a[3] - a[1], b_[3] - b_[1])) and b_[0] >= geoms[out[-1][1]][2][2] - 1:
                out[-1] = (out[-1][0], i)
                continue
        out.append((i, i))
    return out


# a caption's label on a line of its own; the caption's title follows ('TABLE II' / 'COMPARISON OF …', IEEE)
CAPTION_LABEL_RE = re.compile(r"^\s*(table|fig\.?|figure)\s+([IVXL]+|[A-Z]?\d+)[.:]?\s*$", re.I)


BOLD_FONT_RE = re.compile(r"Bold|Semibold|Demi|-Medi|Black|Heavy|CMBX|-Bd|Bol\b|TimBol|-Hv|-SB$|-Md|Md(?:Cn|It)?$"
                          r"|(?-i:[.-]BI?$|[a-z]B$)", re.I)
# Adobe's renamed fonts carry the face as a suffix: 'AdvOT3b30f6db.B', 'AdvTT50a2f13e.I', 'AdvCAECI-BI', 'AdvPTimesI'
ITALIC_FONT_RE = re.compile(r"Italic|Oblique|-It|Ital|Ita$|BdIt|MdIt|CMTI|CMMI|CMSL|(?-i:[.-]B?I$|[a-z]I$)", re.I)


def table_html(cells, spans=None):
    """HTML of a grid. A spanning cell carries colspan="n" and the cells it covers stay
    as empty <td>s, so a reader that ignores colspan keeps the grid's shape."""
    esc = html_mod.escape
    spans = spans or {}
    rows = "".join(
        "<tr>" + "".join(
            (f'<td colspan="{spans[(r, k)]}">' if (r, k) in spans else "<td>") + f"{esc(c)}</td>"
            for k, c in enumerate(row)) + "</tr>" for r, row in enumerate(cells)
    )
    return f"<table>{rows}</table>"


FIGURE_MAX_PAGE_SHARE = 0.6    # a 'figure' over most of the page is a scanned page or a background
FIGURE_INSIDE_SHARE = 0.8      # a block lies in a figure when this share of its area does
# the abstract's label, as a label: 'Abstract —The paper …', 'ABSTRACT', 'Abstract:' (not '(title and abstract)')
FIGURE_ABSTRACT_LABEL_RE = re.compile(r"^\W*abstract\s*(?:[:—–.-]|$)", re.I)


def figure_box_of(bbox, boxes, page_area):
    """The figure box `bbox` lies in (most of its area), or None; boxes over most of the page are no figures."""
    area = lambda b: max(0.0, b[2] - b[0]) * max(0.0, b[3] - b[1])  # noqa: E731
    if not area(bbox):
        return None
    for box in boxes:
        ix = max(0.0, min(bbox[2], box[2]) - max(bbox[0], box[0])) * max(0.0, min(bbox[3], box[3]) - max(bbox[1], box[1]))
        if area(box) <= FIGURE_MAX_PAGE_SHARE * page_area and ix >= FIGURE_INSIDE_SHARE * area(bbox):
            return box
    return None
