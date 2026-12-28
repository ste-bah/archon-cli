"""Reference lists: labels, interleaved columns and numbering."""

from __future__ import annotations

import re
from collections import Counter, defaultdict

from .common import _block_from_lines, _median, _visual_lines


# Rust `is_reference_heading`: a heading whose letters, lower-cased, are one of these opens the reference list
REFERENCE_HEADINGS = {"references", "bibliography", "workscited", "literaturecited", "referencesandnotes", "literatur"}
_REF_LABEL = r"(?:\[\d{1,3}\]|\(\d{1,3}\)|\d{1,3}\.?)"
# a block that is only entry numbers: '[12]', '12.', '12', or a column of them ('2.' / '3.', MDPI)
REF_LABEL_ONLY_RE = re.compile(rf"^\s*{_REF_LABEL}(?:\s+{_REF_LABEL})*\s*$")
# a line that opens with an entry number, in one of three forms: '[12] K. Youssef', '12. Smith J', '12 Smith J'
REF_LEAD_RE = re.compile(r"^\s*(?:\[(\d{1,3})\]|(\d{1,3})\.(?=\s|[A-Z])|(\d{1,3})\s+(?=[A-Z]|(?:van|von|de|der|den|di|da|du|le|la|dos|del|ten|ter)\s))")
# the entry's first author opening a line: 'Sala, G.', 'Sala G,', 'Neice AE,', 'van der Berg, J.', 'F. Biondi', 'Au J, …'
REF_AUTHOR_RE = re.compile(
    r"^(?:(?i:van|von|de|der|den|di|da|du|le|la|dos|del|ten|ter|al|el)\s+){0,3}"
    r"[A-ZÀ-ÖØ-Þ][\w'’\-]+(?:[ -][A-ZÀ-ÖØ-Þ][\w'’\-]+)?"
    r"(?:,\s+(?:[A-ZÀ-ÖØ-Þ]\.|[A-ZÀ-ÖØ-Þ][a-z]+|[A-Z]{1,3}[.,])|\s+[A-Z]{1,3}[,.]|\s+[A-Z]{1,3}\s+\((?:19|20)\d\d|,?\s+&\s)"
    r"|^[A-Z]\.(?:\s?[A-Z]\.)*\s+[A-ZÀ-ÖØ-Þ][\w'’\-]+"
    r"|^[A-Z][^.()]{2,80}\.\s+\((?:19|20)\d\d"             # a group as author: 'International Telecommunication Union. (2021).'
    r"|^[“\"][^”\"]{3,160}[”\"]\s*\((?:19|20)\d\d"            # a title first: '“Drivesharp online training.” (2015, May 2).'
    r"|^\[[A-Z][^\]]{1,40}(?:19|20)?\d\d[a-z]?\]\s")
# a line that ended an entry: a full stop, a page range, a DOI or URL, a closing bracket, an index's name
REF_END_RE = re.compile(r"(?:\.|\d{1,6}[–-]\d{1,6}\.?|https?://\S+|doi\.org/\S+|10\.\d{4,9}/\S+|\)\.?|\]"
                        r"|\b(?:CrossRef|Medline|PubMed|Google Scholar|Scopus|Web of Science|PMID:?\s*\d+|PMCID:?\s*\w+))$", re.I)
# the note under a reference heading, which the heading pass can take for a sub-heading ('References marked with an asterisk
# indicate studies included in the meta-analysis', Soveri 2017; '* indicates an article included …', Weinstein 2018)
REF_NOTE_RE = re.compile(r"(?i)asterisk|\bmarked\b|\bindicat|\bincluded in\b|^\W*[*∗]")
# the journal's back matter after the list, with no heading of its own (Collabra, Sala 2019 p22; ACM 'Received August
# 2017; accepted October 2017'): not entries
BACK_MATTER_RE = re.compile(r"(?i)^\W*(?:how to cite this article|(?:senior |academic |handling |action )?editors?\s*:|"
                            r"(?:submitted|received|accepted|revised|published)(?: online)?\s*:|copyright\s*:|"
                            r"(?:received|accepted)\s+(?:\d{1,2}\s+)?(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+"
                            r"(?:\d{1,2},?\s+)?(?:19|20)\d\d\b|"
                            r"©\s*(?:19|20)\d\d|open access\s*$)")
REF_MARKS = "*∗†‡"
REF_KINDS = ("Text", "ListItem")
REFERENCE_CONT = "ReferenceCont"       # a row that continues the entry before it (a column or page break)


def is_reference_heading(t):
    return "".join(c for c in t.lower() if c.isalpha()) in REFERENCE_HEADINGS


def _ref_lead(text):
    """(number, form) of an entry number opening the text: form 'bracket' '[12]', 'dot' '12.', 'bare' '12'."""
    m = REF_LEAD_RE.match(text)
    if not m:
        return None, None
    k = next(i for i, g in enumerate(m.groups()) if g)
    return int(m.group(k + 1)), ("bracket", "dot", "bare")[k]


def _ref_vlines(b):
    """A block's visual lines (`_visual_lines`): [(first geom, last geom, text, x0, top)]."""
    geoms = b.line_geoms()
    out = []
    for f, l in _visual_lines(geoms):
        out.append((f, l, " ".join(" ".join(geoms[i][1]) for i in range(f, l + 1)), geoms[f][2][0],
                    min(geoms[i][2][1] for i in range(f, l + 1))))
    return geoms, out


# an author-year label set before its entry ('[Hu24]', '[PNV25]', '[SFL24]': Duong-Trung 2026 p5, LNI)
AUTHOR_YEAR_LABEL_RE = re.compile(r"^\s*\[[A-ZÀ-Þ][A-Za-zÀ-ÿ+]{0,7}\d{2}[a-z]?\]")


def _unmarked(t):
    """The text after a mark ('*Alloway') or an author-year label ('[Hu24] Hutt, S.'): where the author opens."""
    t = t.lstrip(REF_MARKS + " ")
    m = AUTHOR_YEAR_LABEL_RE.match(t)
    return t[m.end():].lstrip() if m else t


def _entry_like(b):
    t = b.text().strip()
    return bool(REF_LABEL_ONLY_RE.match(t) or REF_LEAD_RE.match(t) or REF_AUTHOR_RE.match(_unmarked(t)))


def _interleave(geoms):
    """The gutter x when a block's lines lie in two columns side by side (Sala 2019 p20): two or more wide lines
    wholly left of it and two or more wholly right, over the same stretch of the page (more than two line
    heights). A wide line holds 30 % of the block's width: the pieces poppler cuts from a justified line and a
    column of entry numbers are not a column. None otherwise."""
    if len(geoms) < 4:
        return None
    hs = sorted(g[2][3] - g[2][1] for g in geoms)
    h = max(hs[len(hs) // 2], 1.0)
    wide = 0.3 * (max(g[2][2] for g in geoms) - min(g[2][0] for g in geoms))
    for s in sorted({round(g[2][0], 1) for g in geoms}):
        left = [g[2] for g in geoms if g[2][2] <= s - 2.0 and g[2][2] - g[2][0] >= wide]
        right = [g[2] for g in geoms if g[2][0] >= s - 1.0 and g[2][2] - g[2][0] >= wide]
        if len(left) >= 2 and len(right) >= 2 and (
                min(max(b[3] for b in left), max(b[3] for b in right)) - max(min(b[1] for b in left), min(b[1] for b in right))
                > 2 * h):
            return s
    return None


def _cut_at_gutter(g, s, page_styles):
    """A poppler line that runs across the gutter `s` (two columns' lines on one baseline), cut where MuPDF's
    left-column line ends: the words are counted off, without spaces, to the left line's length, and the right
    line must open with the next word. (left geom, right geom), or None when that does not come out exactly."""
    k, words, (x0, y0, x1, y1), sizes = g
    cy, h = (y0 + y1) / 2, y1 - y0
    # MuPDF's lines on this baseline, inside the poppler line (a rotated margin stamp beside it is not one)
    same = [ln for ln in page_styles if abs((ln[1] + ln[3]) / 2 - cy) <= 0.5 * max(h, ln[3] - ln[1])
            and ln[2] - ln[0] > ln[3] - ln[1] and ln[0] >= x0 - 3 and ln[2] <= x1 + 3]
    lefts = [ln for ln in same if ln[0] < s and ln[2] <= s + 2]
    rights = [ln for ln in same if ln[0] >= s - 2]
    if len(lefts) != 1 or len(rights) != 1:
        return None
    n, cum = len(re.sub(r"\s", "", lefts[0][8])), 0
    for i, w in enumerate(words):
        cum += len(w)
        if cum >= n:
            break
    if cum != n or i + 1 >= len(words) or not re.sub(r"\s", "", rights[0][8]).startswith(words[i + 1]):
        return None
    cut = i + 1
    return ((k, words[:cut], [x0, y0, min(x1, lefts[0][2]), y1], sizes[:cut]),
            (k, words[cut:], [max(x0, rights[0][0]), y0, x1, y1], sizes[cut:]))


def _split_interleaved(b, font_styles, stats, log):
    """A block holding two columns line by line becomes the left column's block and the right column's."""
    geoms = b.line_geoms()
    s = _interleave(geoms)
    if s is None:
        return [b]
    page_styles = (font_styles or {}).get(b.page, ())
    left, right = [], []
    for g in geoms:
        if g[2][2] <= s - 2.0:
            left.append(g)
        elif g[2][0] >= s - 1.0:
            right.append(g)
        else:
            cut = _cut_at_gutter(g, s, page_styles)
            if cut is None:
                stats["reference_interleave_unsplit"] += 1
                log.append({"page": b.page + 1, "status": "interleaved, not cut", "line": " ".join(g[1])[:120]})
                return [b]
            left.append(cut[0])
            right.append(cut[1])
    out = [_block_from_lines(b.page, left), _block_from_lines(b.page, right)]
    for nb in out:
        nb.kind = b.kind
    stats["reference_interleave_split"] += 1
    log.append({"page": b.page + 1, "status": "interleaved, cut at the gutter", "gutter": s})
    return out


def _label_only(t):
    """An entry number ('[12]', '12.') or an author-year label ('[Hu24]') and nothing else."""
    return bool(REF_LABEL_ONLY_RE.match(t)) or bool(re.fullmatch(AUTHOR_YEAR_LABEL_RE.pattern + r"\s*", t))


def _join_reference_labels(sec, stats):
    """An entry number set in a block of its own (MDPI '12.', IEEE TPAMI '[12]', the first '[1]' of a list), or an
    author-year label ('[Hu24]'), goes to the start of the text line beside it: the nearest line to its
    right whose middle is at the number's height, starting at most 40 pt from it (the first piece of a line poppler
    cut; never the other column's line). A number with no such line stays."""
    body = [b for b in sec if b.kind in REF_KINDS and not _label_only(b.text())]
    out = []
    for b in sec:
        if b.kind not in REF_KINDS or not _label_only(b.text()):
            out.append(b)
            continue
        left_over = []
        for g in b.line_geoms():
            gx0, gy0, gx1, gy1 = g[2]
            cy, h = (gy0 + gy1) / 2, gy1 - gy0
            best = None
            for t in body:
                if t.page != b.page:
                    continue
                for li, (k, _words) in enumerate(t.lines):
                    lb = t.line_boxes.get(k)
                    if (lb and abs((lb[1] + lb[3]) / 2 - cy) <= 0.5 * max(h, lb[3] - lb[1]) and lb[0] >= gx1 - 3.0
                            and (best is None or lb[0] < best[2])):
                        best = (t, li, lb[0])
            if best is None or best[2] - gx1 > 40.0:
                left_over.append(g)
                continue
            t, li, _x = best
            k, words = t.lines[li]
            t.lines[li] = (k, list(g[1]) + list(words))
            lb = t.line_boxes[k]
            lb[0], lb[1], lb[3] = min(lb[0], gx0), min(lb[1], gy0), max(lb[3], gy1)
            t.line_sizes[k] = list(g[3]) + t.line_sizes.get(k, [])
            t.sizes = list(g[3]) + t.sizes
            t.x0, t.y0, t.y1 = min(t.x0, gx0), min(t.y0, gy0), max(t.y1, gy1)
            stats["reference_labels_joined"] += 1
        if left_over:
            if len(left_over) < len(b.lines):
                nb = _block_from_lines(b.page, left_over)
                nb.kind = b.kind
                b = nb
            out.append(b)
    return out


def _join_label_lines(sec, stats):
    """An entry number that opens a block as a line of its own, its text line beside it having gone to the end of
    another block (Lancet: '33' opens the block of 'Kenemans JL. …' while 'Logemann HA, …', on the number's line,
    ends entry 32's block, Schönenberg 2020 p12; '2' and 'Gupte-Singh K, …', Kollins 2020 p10): that line, and the
    lines after it in its block, move to the number's block, after the number. They must start at most 40 pt right
    of the number and lie no higher than it."""
    out = list(sec)
    for bi, b in enumerate(out):
        if b.kind not in REF_KINDS or len(b.lines) < 2:
            continue
        geoms = b.line_geoms()
        box = geoms[0][2]
        cy, h = (box[1] + box[3]) / 2, box[3] - box[1]
        on_line = lambda g: abs((g[2][1] + g[2][3]) / 2 - cy) <= 0.5 * max(h, g[2][3] - g[2][1])  # noqa: E731
        if not REF_LABEL_ONLY_RE.match(" ".join(geoms[0][1])) or any(on_line(g) for g in geoms[1:]):
            continue
        for ti, t in enumerate(out):
            if t is b or t.page != b.page or t.kind not in REF_KINDS:
                continue
            tg = t.line_geoms()
            hit = next((li for li, g in enumerate(tg) if on_line(g) and 0 <= g[2][0] - box[2] <= 40.0), None)
            if not hit or any(g[2][1] < box[1] - 2.0 for g in tg[hit:]):
                continue
            nt = _block_from_lines(t.page, tg[:hit])
            nb = _block_from_lines(b.page, [geoms[0]] + tg[hit:] + geoms[1:])
            nt.kind, nb.kind = t.kind, b.kind
            out[ti], out[bi] = nt, nb
            stats["reference_label_lines_joined"] += 1
            break
    return out


def _reference_numbering(secs):
    """(form, largest number) of a document's entry numbers ('bracket', 'dot', 'bare'), over all its reference lists
    (a heading may cut a list in two, Owen 2005), when their lines open with numbers that run 1, 2, 3 …: in the
    commonest form, the largest number n such that at least 5 numbers, and half of 1..n, are there (a tail line
    that opens with a page, '763. Springer, 2020.', is left out). (None, 0) for author-year lists."""
    forms, nums = Counter(), defaultdict(set)
    for sec in secs:
        for b in sec:
            if b.kind in REF_KINDS:
                for v in _ref_vlines(b)[1]:
                    n, form = _ref_lead(v[2])
                    if n is not None:
                        forms[form] += 1
                        nums[form].add(n)
    if not forms:
        return None, 0
    form = forms.most_common(1)[0][0]
    top = max((n for i, n in enumerate(sorted(nums[form]), start=1) if i >= 5 and i >= 0.5 * n), default=0)
    return (form, top) if top else (None, 0)


def _entry_starts(b, vl, style, state):
    """The visual lines of a block that open an entry.
    Numbered list: a line that opens with a number in the list's form, at the block's left edge (within 0.9 em:
    right-aligned numbers are narrower up to [9]) or, the block's first line, indented by less than 2.5 em with
    every other line flush (a first-line indent: Chen 2023 p10, 0.95 em; Mahmmod 2026 p15, 2 em), higher
    than the block's last entry number and at most one above the list's largest. The order of blocks plays no part
    (poppler may read a page's right column first); a continuation line that opens with a volume or page number is indented, or out of sequence. Author-year list:
    in a block with indented lines, the lines at the left edge (a hanging indent: the block may open with the tail
    of the entry before it) or, when the authors open the indented lines, those (a first-line indent); in a block
    without, a line that opens with an author after a line that ended an entry, or after a wider gap (AAAI,
    entries of one line)."""
    if style:
        size = b.median_size() or 10.0
        left = min(v[3] for v in vl)
        indent = len(vl) > 1 and all(v[3] - left < 0.4 * size for v in vl[1:]) and vl[0][3] - left < 2.5 * size
        starts, last = [], 0
        for j, v in enumerate(vl):
            n, form = _ref_lead(v[2])
            if (n is not None and form == style and (v[3] - left < 0.9 * size or (j == 0 and indent))
                    and last < n <= state["max"] + 1):
                starts.append(j)
                last = n
        return starts
    size = b.median_size() or 10.0
    left = min(v[3] for v in vl)
    rel = [v[3] - left for v in vl]

    def flush(j):   # a mark set before the author ('*Alloway, T. P.', meta-analyses) hangs further left
        return rel[j] < 0.4 * size or (vl[j][2][:1] in REF_MARKS and rel[j] < 1.0 * size)

    indented = [j for j in range(len(vl)) if not flush(j) and 0.6 * size <= rel[j] <= 4 * size]
    if indented:
        # which lines open the entries: the share of each group's lines that open with an author (a hanging list's
        # wrapped author lines open with initials too, 'J. Jonides. 2012.', Stevenson 2018; counts would say indented)
        flushed = [j for j in range(len(vl)) if flush(j)]
        share = lambda js: sum(1 for j in js if REF_AUTHOR_RE.match(_unmarked(vl[j][2]))) / max(1, len(js))  # noqa: E731
        if flushed and share(indented) > share(flushed) + 0.5:
            return indented
        # a hanging indent needs evidence: most flush lines open with an author, or they are no more than the indented
        # lines and each follows a line that ended an entry; a paragraph indented on its first line (body text that
        # reading order puts after the heading, Noman 2020) has neither
        inner = [j for j in flushed if j > 0]
        ended = sum(1 for j in inner if REF_END_RE.search(vl[j - 1][2].rstrip()))
        if share(flushed) >= 0.5 or (len(flushed) <= len(indented) and ended >= 0.8 * len(inner)):
            return flushed
    tops = [v[4] for v in vl]
    pitch = _median([tops[i] - tops[i - 1] for i in range(1, len(tops)) if tops[i] > tops[i - 1]], 0.0)
    starts = []
    for j, v in enumerate(vl):
        after_end = j == 0 or bool(REF_END_RE.search(vl[j - 1][2].rstrip()))
        gap = j > 0 and pitch > 0 and tops[j] - tops[j - 1] >= 1.35 * pitch
        author = bool(REF_AUTHOR_RE.match(_unmarked(v[2])))
        if (after_end and author) or (gap and (author or after_end)):
            starts.append(j)
    return starts
