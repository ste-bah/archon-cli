"""Reference lists: where one entry ends and the next begins."""

from __future__ import annotations

import re
from collections import defaultdict

from .common import _block_from_lines, _median, PAGE_NUM_RE, _visual_lines
from .reference_lines import (
    BACK_MATTER_RE, _entry_starts, _join_label_lines, _join_reference_labels, _label_only, REF_AUTHOR_RE,
    REF_END_RE, REF_KINDS, REF_LABEL_ONLY_RE, _ref_lead, REF_LEAD_RE, _ref_vlines, REFERENCE_CONT,
    _split_interleaved, _unmarked,
)


# a line that can only continue an entry: it opens in lower case, with a digit or a mark, a link, or a venue
REF_TAIL_RE = re.compile(r"^(?:[a-z0-9(\[{,.;:–—/-]|https?:|www\.|doi\b|DOI\b|Retrieved\b|Available\b|Accessed\b|In\s|pp\.|PMID)")


def _entry_open(t):
    """An entry's line that leaves it unfinished: no stop, page range, link or index name at its end, or a
    hyphen, a slash or a link broken at a dot ('DOI: https://doi.') there."""
    t = t.rstrip()
    return not REF_END_RE.search(t) or t.endswith(("-", "/", "doi.", "https://doi", "http://dx."))


def _continues(prev, gs):
    """Lines with no entry start continue the entry before them: they open like a tail, or that entry is open."""
    first = " ".join(gs[0][1]).strip()
    return bool(REF_TAIL_RE.match(first)) or _entry_open(_ref_vlines(prev)[1][-1][2])


def _below(prev, page, gs):
    """The lines lie in the entry's own column, directly under it or on its last line: not across a column or page
    break. Directly under: within 1.6 of the entry's own line pitch of its last line (an author's bio set under the
    list after a gap, Fan 2021 p8, is not the entry's), or, for an entry of one line, a gap of at most 2.5 of its
    line heights."""
    if prev.page != page:
        return False
    x0, y0 = min(g[2][0] for g in gs), min(g[2][1] for g in gs)
    x1 = max(g[2][2] for g in gs)
    geoms = prev.line_geoms()
    lh = _median([g[2][3] - g[2][1] for g in geoms], 10.0)
    tops = sorted({g[2][1] for g in geoms})
    pitch = _median([b - a for a, b in zip(tops, tops[1:]) if b - a > 0.5 * lh], 0.0)
    near = y0 - tops[-1] <= 1.6 * pitch if pitch else y0 - prev.y1 <= 2.5 * lh
    return min(prev.x1, x1) - max(prev.x0, x0) > 0 and y0 >= prev.y0 - 2.0 and near


PAGE_LABEL_RE = re.compile(r"^\W*(?:\d{1,4}|\d{1,3}:\d{1,3}|[ivxlc]{1,6})\W*$", re.I)   # '24:16', '81:26 •', '/ 171'
# a running head poppler left in the list: 'DOES WORKING MEMORY TRAINING TRANSFER?' (capitals, no digit; and, in
# `_furniture`, 'A. Mariakakis et al.' and a table's '(Continued)')
RUNNING_HEAD_CAPS_RE = re.compile(r"^\d{0,4}\s*[^a-z0-9]{3,80}?\s*\d{0,4}$")   # with its page number: '166 SCHWAIGHOFER, …'

REF_CONT_MAX_WORDS = 60               # an entry's tail after a break; body text after the list runs longer


def _running_key(text):
    return re.sub(r"\d+", "#", " ".join(text.lower().split()))


def _running_heads(blocks, page_dims, min_pages=3):
    """The running heads `strip_running_heads` leaves, below its top band (ACM's title head at 77 pt,
    'PupilNet, Measuring Task Evoked Pupillary Response using Commodity RGB Tablet Cameras...', Wangwiwattana 2018):
    the texts (`_running_key`) of rows of 20 words or fewer starting in a page's top 15 % on `min_pages` pages."""
    pages = defaultdict(set)
    for b in blocks:
        h = page_dims.get(b.page, (612.0, 792.0))[1]
        if b.kind != "Table" and 0 < b.word_count() <= 20 and b.y0 < 0.15 * h:
            pages[_running_key(b.text())].add(b.page)
    return frozenset(k for k, p in pages.items() if len(p) >= min_pages)


def _furniture(gs, narrow=True, running=frozenset()):
    """Lines that are page furniture left in the list: a page label, a running head (or one of the document's
    `running` heads, `_running_heads`), turned text (a rotated table, a margin stamp). `narrow`: a block under 15 pt
    wide, or taller than wide, is a stamp too; else only one twice as tall as wide (a piece level with an entry's
    line, 'at:' in Falch 2024 p12)."""
    text = " ".join(w for g in gs for w in g[1]).strip()
    if running and _running_key(text) in running:
        return True
    x0, y0 = min(g[2][0] for g in gs), min(g[2][1] for g in gs)
    x1, y1 = max(g[2][2] for g in gs), max(g[2][3] for g in gs)
    if PAGE_LABEL_RE.match(text) or x0 < 20.0 or (narrow and x1 - x0 < 15.0):
        return True
    if re.search(r"\.indd\b", text):   # a print slug left on an advert ('Lugrin_Half_Page.indd 1', Fan 2021 p8)
        return True
    head = re.sub(r"^\d{1,4}\s+|\s+\d{1,4}$", "", text)   # with its page number: '896 Martine van Dongen-Boomsma et al.'
    if RUNNING_HEAD_CAPS_RE.match(text) or re.match(r"(?i)^\W*\(?continued\)?", text) or (
            len(head.split()) <= 6 and re.search(r"\bet al\.?$", head) and not re.search(r"\d", head)):
        return True
    tall = 1.0 if narrow else 2.0
    if sum(1 for g in gs if g[2][3] - g[2][1] > tall * (g[2][2] - g[2][0])) * 2 > len(gs):
        return True
    return tall * (x1 - x0) < (y1 - y0) and len(text.split()) <= 12


def _across_break(prev, b, gs, body, running=frozenset()):
    """The lines `gs`, the start of block `b`, continue the entry `prev` across a column or page break: they open a
    column (no row of the list above them in their column on the page, page furniture aside), the entry is in an
    earlier column of the page or on an earlier page, and they read as an entry's tail: at most REF_CONT_MAX_WORDS
    words, with a digit, a link or a closing stop."""
    x0, y0 = min(g[2][0] for g in gs), min(g[2][1] for g in gs)
    x1 = max(g[2][2] for g in gs)
    text = " ".join(w for g in gs for w in g[1]).strip()
    if _furniture(gs, running=running) or len(text.split()) > REF_CONT_MAX_WORDS:
        return False
    if not (re.search(r"\d", text) or "http" in text or "doi" in text.lower() or text.endswith(".")):
        return False
    if any(o is not b and o.page == b.page and o.y1 <= y0 + 2.0 and min(o.x1, x1) - max(o.x0, x0) > 0
           and not _furniture(o.line_geoms(), running=running) for o in body):
        return False
    return prev.page < b.page or (prev.page == b.page and prev.x1 <= x0 + 5.0)


# the rest of an entry after its title: a page range, a volume and issue, 'vol:pages', a DOI or a link, 'pp.'
REF_VENUE_RE = re.compile(r"\d+\s*[–-]\s*\d+|\b\d+\s*\(\s*[\w–-]+\s*\)|\b\d+:\s?\d+|\bdoi\b|https?:|www\.|\bpp\.", re.I)
# an entry whose author is an organisation or a title, its year straight after ('OpenVINO (2023).', 'sleepdogs _
# The Bullet And The Bass Trombone. (n.d.).'), or that opens with a list of full names ('Ken Pfeuffer, Mélodie
# Vidal, Jayson Turner, …', Saxena 2023 p7)
REF_OTHER_OPENING_RE = re.compile(r"^[^()]{1,60}?\((?:(?:19|20)\d\d[a-z]?|n\.\s?d\.)\)\.|"
                                  r"^(?:[A-ZÀ-Þ][\w'’\-]+(?:\s+[A-ZÀ-Þ][\w'’.\-]+){1,2},\s+){2,}")


def _tail_after_stop(prev, b, gs, body, running=frozenset()):
    """The lines `gs` are the tail of the entry `prev`, which ends in a stop, across a column or page break
    (Huang 2017 p16 '… state of the art.' / 'Pattern Analysis and Machine Intelligence, IEEE Transactions
    on 34(4), 743–761 (2012)'; Taore 2024 p22 '… (2019).' / 'Exploring relationships …'): `_across_break`, the entry
    still lacks its venue (no page range, volume, DOI or link), and the lines carry one (or the year in
    parentheses) and do not open like an entry of their own."""
    text = " ".join(w for g in gs for w in g[1]).strip()
    first = " ".join(gs[0][1]).strip()
    if REF_LEAD_RE.match(first) or REF_AUTHOR_RE.match(_unmarked(first)) or REF_OTHER_OPENING_RE.match(text):
        return False
    if REF_VENUE_RE.search(prev.text()) or not (REF_VENUE_RE.search(text) or re.search(r"\((?:19|20)\d\d\)", text)):
        return False
    return _across_break(prev, b, gs, body, running)


def _hangs_under(prev, page, gs):
    """The lines are the entry's hanging continuation, whatever its last line ends with (an abbreviated venue: 'J.
    Child Psychol.' / 'Psychiatry Allied Discip. 62, 1120–1131 (2021).', Babu 2024 p10; Angsana 2023 p4; Garrett 2024
    p18): they start directly under its last line (within 1.3 of its line pitch, or 1.5 line heights for an entry of
    one line), indented by half an em or more from its left edge and overlapping it, and do not open like an entry
    (a number, an author)."""
    if prev.page != page:
        return False
    first = " ".join(gs[0][1]).strip()
    if REF_LEAD_RE.match(first) or REF_AUTHOR_RE.match(_unmarked(first)) or REF_LABEL_ONLY_RE.match(first):
        return False
    geoms = prev.line_geoms()
    lh = _median([g[2][3] - g[2][1] for g in geoms], 10.0)
    size = prev.median_size() or lh
    tops = sorted({g[2][1] for g in geoms})
    pitch = _median([b - a for a, b in zip(tops, tops[1:]) if b - a > 0.5 * lh], 0.0)
    x0, y0, x1 = min(g[2][0] for g in gs), min(g[2][1] for g in gs), max(g[2][2] for g in gs)
    step = y0 - tops[-1]
    return (0.5 * lh <= step <= (1.3 * pitch if pitch else 1.5 * lh) and x0 >= prev.x0 + 0.5 * size
            and min(prev.x1, x1) - max(prev.x0, x0) > 0)


def _on_last_line(prev, page, gs):
    """The lines start on the row's last line, to the right of it: the rest of a justified line poppler cut at its
    wide word gaps (Ferreira 2023: 'Speed,' | 'Closed-Loop' | 'Eye-Tracking.' | 'Frontiers' | 'in' …)."""
    if prev.page != page:
        return False
    last = prev.line_geoms()[-1][2]
    for g in prev.line_geoms():
        if abs((g[2][1] + g[2][3]) / 2 - (last[1] + last[3]) / 2) <= 0.5 * max(0.1, last[3] - last[1]):
            last = [min(last[0], g[2][0]), min(last[1], g[2][1]), max(last[2], g[2][2]), max(last[3], g[2][3])]
    box = gs[0][2]
    return (abs((box[1] + box[3]) / 2 - (last[1] + last[3]) / 2) <= 0.5 * max(0.1, last[3] - last[1])
            and box[0] >= last[2] - 2.0)


def _merge_lines(prev, gs):
    """The entry's block with the lines `gs` added, all in reading order: visual lines top to bottom (centres within
    half a line height), each left to right."""
    geoms = prev.line_geoms() + list(gs)
    centre = lambda g: (g[2][1] + g[2][3]) / 2  # noqa: E731
    lines = []
    for g in sorted(geoms, key=centre):
        h = max(g[2][3] - g[2][1], 0.1)
        if lines and centre(g) - lines[-1][0] <= 0.5 * h:
            lines[-1][1].append(g)
        else:
            lines.append([centre(g), [g]])
    nb = _block_from_lines(prev.page, [g for _c, ln in lines for g in sorted(ln, key=lambda g: g[2][0])])
    nb.kind = prev.kind
    return nb


def _ref_skippable(b):
    t = b.text().strip()
    return (b.kind in ("Footnote", "Caption", "Table", "Equation") or PAGE_NUM_RE.match(t) is not None
            or not any(c.isalnum() for c in t))


def _prepare_reference_section(sec, font_styles, stats, log):
    """One reference list's back matter, interleaved columns and entry numbers set apart (`_split_reference_section`
    follows, once the document's numbering is known)."""
    out = []
    for b in sec:
        if b.kind in REF_KINDS and BACK_MATTER_RE.match(b.text()):
            b.kind = "FrontMatter"
            stats["reference_back_matter"] += 1
        out.extend(_split_interleaved(b, font_styles, stats, log) if b.kind in REF_KINDS else [b])
    return _join_label_lines(_join_reference_labels(out, stats), stats)


def _split_reference_section(sec, numbering, stats, running=frozenset()):
    """One row per entry. A row that opens with no entry start and follows an entry or its continuation (the tail
    of an entry after a column or page break) is a `ReferenceCont` block: Rust gives it the role `reference-cont`;
    such lines directly under their entry, in its column, join it. Page furniture, the document's `running` heads
    among it, is passed over."""
    style, top = numbering
    state = {"max": top}
    body = [x for x in sec if x.kind in REF_KINDS and not REF_LABEL_ONLY_RE.match(x.text()) and not _ref_skippable(x)]
    # the section's previous row: 'entry' (or its 'cont'inuation), a 'loose' row with no entry start (pieces directly
    # under it join it, no continuation row follows it), or 'other'
    last = None
    at = None                            # where in `out` that row is
    out, furniture, entry_at = [], set(), set()   # indices in `out` of page furniture and of entry rows
    for k, b in enumerate(sec):
        if b.kind not in REF_KINDS or REF_LABEL_ONLY_RE.match(b.text()) or _ref_skippable(b):
            out.append(b)
            if b.kind not in REF_KINDS and not _ref_skippable(b):
                last = "other"
            continue
        geoms, vl = _ref_vlines(b)
        starts = sorted(set(_entry_starts(b, vl, style, state)))
        # never between the halves of a word broken at a line's hyphen ('nec-' / 'essarily')
        starts = [j for j in starts if j == 0 or not (vl[j - 1][2].rstrip().endswith("-") and vl[j][2][:1].islower())]
        cuts = [vl[j][0] for j in starts]
        bounds = ([0] if not cuts or cuts[0] != 0 else []) + cuts + [len(geoms)]
        pieces = [(a in cuts, geoms[a:e]) for a, e in zip(bounds, bounds[1:]) if e > a]
        for entry, gs in pieces:
            # a line that opens with the list's entry number is never another entry's tail, wherever it is set
            # (Mahmmod 2026 p15: '[10] B.-G. Lee …' under entry 9, its number further in than 9's)
            numbered = style is not None and _ref_lead(" ".join(gs[0][1]))[1] == style
            linked = not entry and not numbered and last in ("entry", "cont", "loose") and (
                _continues(out[at], gs) or _on_last_line(out[at], b.page, gs) or _hangs_under(out[at], b.page, gs))
            if linked and _below(out[at], b.page, gs) and not _level_with_later(
                    gs, [o for o in sec[k + 1:] if o.page == b.page and o.kind in REF_KINDS]):
                # a piece poppler set apart in the row's own column (a DOI line, the words of a justified line in a
                # double-spaced list): back into the row, in reading order
                out[at] = _merge_lines(out[at], gs)
                stats["reference_pieces_joined"] += 1
                continue
            if _furniture(gs, running=running):
                # page furniture ('A. Mariakakis et al.' reads like an entry's first author) stays where it is, as it
                # is, and the list reads on past it
                out.append(b if len(pieces) == 1 else _block_from_lines(b.page, gs))
                out[-1].kind = b.kind
                furniture.add(len(out) - 1)
                stats["reference_furniture_rows"] += 1
                continue
            after_stop = not entry and not linked and last == "entry" and _tail_after_stop(out[at], b, gs, body, running)
            if (linked and last != "loose" and _across_break(out[at], b, gs, body, running)) or after_stop:
                nb = _block_from_lines(b.page, gs)
                nb.kind = REFERENCE_CONT
                out.append(nb)
                at, last = len(out) - 1, "cont"
                stats["reference_continued"] += 1
                stats["reference_continued_after_stop"] += after_stop
                continue
            nb = b if len(pieces) == 1 else _block_from_lines(b.page, gs)
            nb.kind = b.kind
            out.append(nb)
            if entry:
                at, last = len(out) - 1, "entry"
                entry_at.add(len(out) - 1)
                stats["reference_entries"] += 1
            elif last in ("entry", "cont", "loose"):
                # no entry start, no tail: a row of its own (an entry whose start is not recognised, or text after
                # the list: a figure legend, a table), which pieces directly under it may join
                at, last = len(out) - 1, "loose"
                stats["reference_rows_unrecognised"] += 1
            else:
                last = "other"
                stats["reference_other_rows"] += 1
        stats["reference_blocks_split"] += len(pieces) > 1
    # a continuation row is followed by an entry, or ends the list: a figure legend or a table cell after the list
    # (Barry 2022, Young 2021) is followed by more of the same (a stray piece of 3 words or fewer, an accent split
    # from its line, is passed over)
    for i, x in enumerate(out):
        if x.kind != REFERENCE_CONT:
            continue
        j = next((j for j in range(i + 1, len(out)) if j not in furniture and not _ref_skippable(out[j])
                  and not REF_LABEL_ONLY_RE.match(out[j].text()) and (j in entry_at or out[j].word_count() > 3)), None)
        if j is not None and j not in entry_at and out[j].kind != REFERENCE_CONT:
            x.kind = "Text"
            stats["reference_continued"] -= 1
            stats["reference_cont_undone"] += 1
    stats["reference_numbered_lists" if style else "reference_author_year_lists"] += 1
    entries = {id(out[i]) for i in entry_at} | {id(x) for x in out if x.kind == REFERENCE_CONT}
    return _join_reference_pieces(out, entries, stats)


REF_PIECE_MAX_WORDS = 3


def _level_with_later(gs, later):
    """The lines `gs` are a piece (at most three words a line) whose first line is level with a line of more than
    three words of a block read after it (`later`), at most 1.6 line heights from it or inside it: the piece is that
    block's ('per-' read before Gronau's entry, under Gati's, Lancry-Dayan 2018 p12), and
    `_join_reference_pieces` takes it there. The other pieces of a justified line poppler cut word by word (Ferreira
    2023) are no such line."""
    if max(len(g[1]) for g in gs) > REF_PIECE_MAX_WORDS:
        return False
    pl = gs[0][2]
    for o in later:
        geoms = o.line_geoms()
        for (f, e), box in zip(_visual_lines(geoms), _line_boxes(o)):
            if sum(len(geoms[i][1]) for i in range(f, e + 1)) <= REF_PIECE_MAX_WORDS:
                continue
            h = max(pl[3] - pl[1], box[3] - box[1])
            if abs((pl[1] + pl[3]) / 2 - (box[1] + box[3]) / 2) > 0.5 * h:
                continue
            d = pl[0] - box[2] if pl[0] >= box[2] else box[0] - pl[2] if pl[2] <= box[0] else 0.0
            if d <= 1.6 * h:
                return True
    return False


def _line_boxes(b):
    """A block's visual lines as boxes [x0, y0, x1, y1] (`_visual_lines`)."""
    geoms = b.line_geoms()
    return [[min(geoms[i][2][0] for i in range(f, e + 1)), min(geoms[i][2][1] for i in range(f, e + 1)),
             max(geoms[i][2][2] for i in range(f, e + 1)), max(geoms[i][2][3] for i in range(f, e + 1))]
            for f, e in _visual_lines(geoms)]


def _join_reference_pieces(rows, entries, stats):
    """A piece poppler cut from an entry's lines joins that entry, at those lines ('Prentice' after '[1] T.
    Kailath, … Linear estimation.', Chen 2022 p20; 'per-' after 'Dissociations of', Lancry-Dayan 2018 p12; 'V. (1997).'
    / 'Cambridge' and 'Bootstrap Methods' / 'University Press.' inside Davison's two lines, Özsoy 2023 p14), whether it
    is read before or after the entry (`entries`: the ids of the rows that open an entry or continue one; a table's
    notes after the list take no pieces). A piece: a row of at most three lines of at most three words each that does
    not open like an entry (an author, a number). Each of its lines is level with a line of the entry (middles within
    half a line), at most 1.6 line heights from it or inside it; and it is in the entry's column: the nearest line above
    the piece that overlaps it lies above the entry's line too (the right column's 'openvino.ai/…' is level with the
    left column's Arar entry, Falch 2024 p12, and under its own entry), or, with no line above it, it is at most one
    line height from the entry's line (a column gap is wider: Legault 2013, 1.2). Entry numbers, entries of their own
    ('[39] http://…') and page furniture stay. Pieces of one line that only reach the entry once a nearer piece joined
    it ('estimation.', 'Available', 'at:', 'https://github.' after 'Falch, L. (2023). Gaze', Falch 2024 p12) join on the
    next round."""
    out = list(rows)
    for _round in range(6):
        n = stats["reference_pieces_joined_level"]
        out = _join_pieces_once(out, entries, stats)
        if stats["reference_pieces_joined_level"] == n:
            break
    return out


def _join_pieces_once(rows, entries, stats):
    """One round of `_join_reference_pieces`; `entries` takes the joined rows' ids."""
    kinds = REF_KINDS + (REFERENCE_CONT,)
    out = list(rows)
    level = lambda a, b: abs((a[1] + a[3]) / 2 - (b[1] + b[3]) / 2) <= 0.5 * max(a[3] - a[1], b[3] - b[1])  # noqa: E731
    overlap = lambda a, b: min(a[2], b[2]) - max(a[0], b[0]) > 0  # noqa: E731

    def gap(pl, box):   # how far the piece's line is from the entry's line: 0 inside it, None when not level or too far
        if not level(pl, box) or pl[3] - pl[1] > 1.5 * (box[3] - box[1]):
            return None
        d = pl[0] - box[2] if pl[0] >= box[2] else box[0] - pl[2] if pl[2] <= box[0] else 0.0
        return d if d <= 1.6 * max(pl[3] - pl[1], box[3] - box[1]) else None

    for p in list(out):
        t = p.text().strip()
        geoms = p.line_geoms()
        plines = _line_boxes(p)
        per_line = [sum(len(geoms[i][1]) for i in range(f, e + 1)) for f, e in _visual_lines(geoms)]
        if (p.kind not in kinds or not plines or len(plines) > 3 or max(per_line) > REF_PIECE_MAX_WORDS
                or not any(c.isalnum() for c in t) or _label_only(t) or REF_LEAD_RE.match(t)
                or REF_AUTHOR_RE.match(_unmarked(t)) or _furniture(geoms, narrow=False)):
            continue
        pl = plines[0]
        page_lines = [(h, box) for h in out if h is not p and h.page == p.page and h.kind in kinds for box in _line_boxes(h)]
        above = [box for _h, box in page_lines if (box[1] + box[3]) / 2 < (pl[1] + pl[3]) / 2 - 0.5 * (pl[3] - pl[1])
                 and overlap(box, pl)]
        top = max(above, key=lambda box: box[3]) if above else None
        best = None
        for h in {id(h): h for h, _box in page_lines}.values():
            if id(h) not in entries or h.word_count() <= REF_PIECE_MAX_WORDS * len(plines):
                continue
            boxes = _line_boxes(h)
            first = [(d, box) for box in boxes if (d := gap(pl, box)) is not None
                     and (overlap(top, box) if top is not None else d <= max(pl[3] - pl[1], box[3] - box[1]))]
            rest = [min((d for box in boxes if (d := gap(ql, box)) is not None), default=None) for ql in plines[1:]]
            if not first or None in rest:
                continue
            d = max([min(first, key=lambda x: x[0])[0]] + rest)
            if best is None or d < best[0]:
                best = (d, h)
        if best is None:
            continue
        h = best[1]
        merged = _merge_lines(h, p.line_geoms())
        merged.kind = h.kind
        out[next(i for i, x in enumerate(out) if x is h)] = merged
        entries.discard(id(h))
        entries.add(id(merged))
        out = [x for x in out if x is not p]
        stats["reference_pieces_joined_level"] += 1
    return out
