"""Footnotes: the face abstract and the notes at a page's foot."""

from __future__ import annotations

import re
from collections import Counter, defaultdict

from .common import _block_from_lines, _median, PAGE_NUM_RE
from .heading_styles import body_style, _despaced, _face, is_heading_kind, _style_at, _style_key
from .note_signs import (
    BOILERPLATE_RE, _first_page_parts, font_body_size, _font_size_of, _merge_bare_marks, NOTE_BARE_MARK_RE,
    NOTE_CITATION_RE, _note_marked, NOTE_MATH_RE, NOTE_REFERENCE_RE, NOTE_SIZE, NOTE_TABLE_REACH, NOTE_ZONE_TOP,
    PUBLISHER_RE, _split_at_note_size, STRONG_AUTHOR_RE, _tabular_text,
)
from .reference_lines import is_reference_heading, _ref_lead, _ref_vlines


# an unlabelled abstract told apart from the body by its face (Nature, Scientific Reports, Cell)
FACE_ABSTRACT_MIN_WORDS = 80
FACE_ABSTRACT_SHARE = 0.8       # of its lines set in one face that is not the body's
ABSTRACT_LABEL_RE = re.compile(r"^\W*(abstract|summary)\b", re.I)
SENTENCE_END_RE = re.compile(r"[a-z0-9)%][.!?]\s+[A-Z]")


def mark_face_abstract(blocks, font_styles, first=0, stats=None, log=None):
    """The paper's abstract when nothing labels it and its face sets it apart: on the first content page,
    the topmost paragraph of FACE_ABSTRACT_MIN_WORDS words, when FACE_ABSTRACT_SHARE of its lines are set in one face
    (font, bold, italic) that is not the body's, and it reads as sentences (three at least: not a list of authors).
    Scientific Reports sets it in Corbel Bold over a Minion body (Babu 2023), Nature Communications and Trends in
    their own sans faces (Valliappan 2020, Tang 2009). Nothing changes when 'Abstract' or 'Summary' opens a block on
    the first two content pages: the paragraph layer finds those. Its kind becomes 'Abstract'. Returns the block or
    None."""
    stats = stats if stats is not None else Counter()
    log = log if log is not None else []
    body = body_style(font_styles)
    if not font_styles or body is None:
        return None
    if any(b.page in (first, first + 1) and (ABSTRACT_LABEL_RE.match(b.text()) or
                                              ABSTRACT_LABEL_RE.match(_despaced(b.text().strip())))
           for b in blocks):
        return None
    long_ = sorted((b for b in blocks if b.page == first and b.kind == "Text" and b.word_count() >= FACE_ABSTRACT_MIN_WORDS),
                   key=lambda b: (b.y0, b.x0))
    if not long_:
        return None
    page_styles = font_styles.get(first, ())

    def style_of(x):
        """The style that sets FACE_ABSTRACT_SHARE of a block's lines, or None."""
        c = Counter()
        for g in x.line_geoms():
            st = _style_key(_style_at(page_styles, g[2]))
            c[(*_face(st), round(st[1])) if st else None] += 1
        st, n = c.most_common(1)[0]
        return st if n >= FACE_ABSTRACT_SHARE * sum(c.values()) else None
    b = long_[0]
    style = style_of(b)
    if style is None or style[:3] == _face(body) or len(SENTENCE_END_RE.findall(b.text())) < 2:
        return None
    # a structured abstract set as a stack of blocks in its face ('IMPORTANCE …', 'OBJECTIVE …', JAMA): the blocks
    # directly above and below it in its column, in its style
    col = sorted((x for x in blocks if x.page == first and x.kind == "Text"
                  and min(x.x1, b.x1) - max(x.x0, b.x0) > 0.5 * min(x.x1 - x.x0, b.x1 - b.x0)), key=lambda x: x.y0)
    k = next(i for i, x in enumerate(col) if x is b)
    line_h = max(1.0, _median([bx[3] - bx[1] for bx in b.line_boxes.values()], 10.0))
    run = [b]
    for step in (-1, 1):
        i, last = k + step, b
        while 0 <= i < len(col):
            x = col[i]
            gap = (last.y0 - x.y1) if step < 0 else (x.y0 - last.y1)
            if gap > 2.5 * line_h or x.word_count() < 4 or style_of(x) != style:
                break
            run.append(x)
            last, i = x, i + step
    for x in run:
        x.kind = "Abstract"
    stats["face_abstract"] += 1
    stats["face_abstract_blocks"] += len(run)
    log.append({"page": b.page + 1, "status": "face abstract", "style": list(style), "body": list(body),
                "blocks": len(run), "text": b.text()[:80]})
    return b


def mark_footnotes(blocks, page_dims, body_size, stats=None, font_lines=None, first=0):
    """Label footnotes 'Footnote' and first-page publisher boilerplate 'FrontMatter'.

    Sizes are MuPDF's font sizes against the document's body font size (`font_lines`), and the
    blocks' word heights against `body_size` where no font size is known.

    A block is in its page's foot zone when:
    - it is prose (Text or ListItem);
    - it is set at most NOTE_SIZE of the body size;
    - it starts in the lower part of the page;
    - no body-size block lies below it in the same horizontal range, so a column's notes are found
      under that column.

    What is left out of the zone:
    - a block directly under a table (the table-note rule's case);
    - a block that reads like table rows, maths letters, or references;
    - every block on a page without running text (at least 40 words at body size).

    On the first page a block matching the publisher's boilerplate is in the zone whatever its size
    or kind: copyright lines are often set in tall faces.

    - **After the first page:** a column's zone must open with a note mark. Each marked block is a
      footnote, and so is an unmarked block directly under a footnote in the same column (a note
      that runs on).
    - **On the first page:** lines are split into author notes (Footnote) and publisher boilerplate
      (FrontMatter); a marked block that is neither is a Footnote.

    A bare mark beside its note's first line joins the note. Returns the blocks, with merged and
    split blocks in place."""
    stats = stats if stats is not None else Counter()
    font_lines = font_lines or {}
    font_body = font_body_size(font_lines) if font_lines else 0.0
    if body_size <= 0 and font_body <= 0:
        return blocks
    by_page = defaultdict(list)
    for b in blocks:
        by_page[b.page].append(b)
    replace = {}
    joined_ids = set()

    def substitute(old, new):
        """`old` (an input block, or one an earlier step made) is replaced by the blocks `new`."""
        hit = False
        for k, reps in list(replace.items()):
            if any(r is old for r in reps):
                replace[k] = [n for r in reps for n in (new if r is old else [r])]
                hit = True
        if not hit:
            replace[id(old)] = new

    def rel_line(page, box):
        """A line's font size against the body font size, or None where MuPDF has no line there."""
        if not font_body:
            return None
        ls = [size for x0, y0, x1, y1, size, _n in font_lines.get(page, ())
              if box[0] - 1 <= (x0 + x1) / 2 <= box[2] + 1 and box[1] - 1 <= (y0 + y1) / 2 <= box[3] + 1]
        return _median(ls) / font_body if ls else None

    for p, pb in by_page.items():
        W, H = page_dims.get(p, (612.0, 792.0))
        for step in (lambda pb_: _split_at_note_size(pb_, H, rel_line, stats), lambda pb_: _merge_bare_marks(pb_, H, stats, joined_ids)):
            got = step(pb)
            if got:
                for b in pb:
                    if id(b) in got:
                        substitute(b, got[id(b)])
                pb = [nb for b in pb for nb in got.get(id(b), [b])]
        rel = {}
        for b in pb:
            fs = _font_size_of(b, font_lines) if font_body else None
            rel[id(b)] = fs / font_body if fs else (b.median_size() / body_size if body_size > 0 else 1.0)
        bodies = [b for b in pb if (b.kind in ("Text", "ListItem") or (b.kind or "").startswith("RunIn"))
                  and 0.97 <= rel[id(b)] <= 1.3 and b.word_count() >= 4]
        if sum(b.word_count() for b in bodies) < 40:
            continue
        tables = [b for b in pb if b.kind == "Table"]
        ref_heads = [o for o in pb if o.word_count() <= 4 and is_reference_heading(o.text())]

        def in_list(b):
            """`b` continues the numbered reference list above it in its column (Kollins 2020 p10: '8 Health
            Resources & Services Administration. …' under '7 Weiss M, …', the list set at the notes' size): a reference
            heading above it there, and the nearest block above it has a line opening with the number before b's. A
            note under the list ('1 Asterisks have been added …', de Greeff 2018 p6) does not continue it."""
            n = _ref_lead(b.text())[0]
            over = lambda o: o is not b and o.y1 <= b.y0 + 2 and min(o.x1, b.x1) - max(o.x0, b.x0) > 0  # noqa: E731
            if n is None or not any(over(h) for h in ref_heads):
                return False
            prev = max((o for o in pb if over(o)), key=lambda o: o.y1)
            nums = [m for m in (_ref_lead(v[2])[0] for v in _ref_vlines(prev)[1]) if m is not None]
            return bool(nums) and nums[-1] + 1 == n

        def in_zone(b, loose=False):
            t = b.text()
            if NOTE_BARE_MARK_RE.match(t) or PAGE_NUM_RE.match(t.strip()) or (ref_heads and in_list(b)):
                return False          # a page number, a mark no note line took (left to the folio rule), a list entry
            # publisher lines in tall faces: short blocks only, a paragraph is never boilerplate by one phrase
            boiler = (p == first and (b.kind in ("Text", "ListItem") or is_heading_kind(b.kind)) and b.word_count() <= 50
                      and bool(BOILERPLATE_RE.search(t) or PUBLISHER_RE.search(t)))
            if b.y0 < H * NOTE_ZONE_TOP or not (boiler or (b.kind in ("Text", "ListItem") and rel[id(b)] <= NOTE_SIZE)):
                return False
            if not boiler and not loose and (_tabular_text(t) or NOTE_MATH_RE.search(t) or NOTE_REFERENCE_RE.search(t)
                                             or NOTE_CITATION_RE.search(t)):
                return False
            # at the foot: every body block in its horizontal range ends above it. One that ends below its
            # top is beside it (a run-in heading on a paragraph's first line, Slim 2024 p37) or under it.
            if any(o.y1 > b.y0 + 2 and min(o.x1, b.x1) - max(o.x0, b.x0) > 5 for o in bodies):
                return False
            return not any(0 <= b.y0 - t_.y1 <= NOTE_TABLE_REACH and min(b.x1, t_.x1) - max(b.x0, t_.x0) > 0 for t_ in tables)

        zone = [b for b in pb if in_zone(b)]
        # blocks that may run on under a note: in the zone but for the table, maths and reference filters
        # (Angele 2025 p7: note 5 runs on with '-.25, .25, .25); Contrast 2: c(-.5, .5, 0, 0) …')
        strict = {id(b) for b in zone}
        loose = [b for b in pb if id(b) in strict or in_zone(b, loose=True)]

        def marked(b):
            return id(b) in joined_ids or _note_marked(b)

        def col(b):
            return 0 if b.x1 <= W / 2 + 5 else 2 if b.x0 >= W / 2 - 5 else 1
        if p == first:
            labelled = []
            for b in zone:
                parts = _first_page_parts(b)
                if len(parts) == 1 and parts[0][0] is None:
                    if marked(b) and not is_heading_kind(b.kind):
                        b.kind = "Footnote"
                        stats["first_page_notes"] += 1
                    labelled.append((b, marked(b)))
                    continue
                new = []
                for cls, geoms in parts:
                    nb = _block_from_lines(b.page, geoms) if len(parts) > 1 else b
                    nb.kind = {"author": "Footnote", "boiler": "FrontMatter"}.get(cls, b.kind)
                    stats[{"author": "first_page_author_notes", "boiler": "first_page_boilerplate"}.get(cls, "first_page_other")] += 1
                    new.append(nb)
                    labelled.append((nb, marked(b) if nb is b else False))
                if len(parts) > 1:
                    substitute(b, new)
                    stats["first_page_blocks_split"] += 1
            labelled.sort(key=lambda t: (col(t[0]), t[0].y0))
            for (a, _ma), (n, mn) in zip(labelled, labelled[1:]):
                line_h = max(1.0, _median([bx[3] - bx[1] for bx in n.line_boxes.values()], 8.0))
                if (a.kind == "FrontMatter" and n.kind == "Footnote" and not mn and col(a) == col(n)
                        and not STRONG_AUTHOR_RE.search(n.text()) and n.y0 - a.y1 <= 1.5 * line_h):
                    n.kind = "FrontMatter"
                    stats["first_page_boilerplate_run_on"] += 1
            placed = {id(b) for b, _m in labelled}
            labelled += [(b, marked(b)) for b in loose if id(b) not in placed]
            labelled.sort(key=lambda t: (col(t[0]), t[0].y0))
            prev = None
            for n, mn in labelled:
                line_h = max(1.0, _median([bx[3] - bx[1] for bx in n.line_boxes.values()], 8.0))
                # the first page stacks names, addresses and notes: a block runs on only when the text says
                # so (it starts in lower case, a digit or punctuation, or the note stops mid-phrase), not
                # '<author name>' under '<author e-mail address>'
                nt, pt = n.text().lstrip(), prev.text().rstrip() if prev is not None else ""
                runs_on = bool(nt) and (not nt[0].isupper() or pt.endswith((",", "-", "(", ";", "–")))
                if (prev is not None and n.kind in ("Text", "ListItem") and not mn and col(n) == col(prev)
                        and 0 <= n.y0 - prev.y1 <= 1.5 * line_h and runs_on):
                    merged = _block_from_lines(n.page, prev.line_geoms() + n.line_geoms())
                    merged.kind = "Footnote"
                    substitute(prev, [merged])
                    substitute(n, [])
                    stats["note_continuations_joined"] += 1
                    prev = merged
                elif n.kind == "Footnote":
                    prev = n
                else:
                    prev = None
            continue

        for c in (0, 1, 2):
            cz = sorted((b for b in loose if col(b) == c), key=lambda b: b.y0)
            first = next((b for b in cz if id(b) in strict), None)
            if first is None or not marked(first):
                continue
            prev = None
            for b in cz:
                line_h = max(1.0, _median([bx[3] - bx[1] for bx in b.line_boxes.values()], 8.0))
                if id(b) in strict and marked(b):
                    b.kind = "Footnote"
                    stats["notes"] += 1
                    prev = b
                elif prev is not None and b.y0 - prev.y1 <= 1.5 * line_h:
                    # the note runs on in a block of its own: one note, one block
                    merged = _block_from_lines(b.page, prev.line_geoms() + b.line_geoms())
                    merged.kind = "Footnote"
                    substitute(prev, [merged])
                    substitute(b, [])
                    stats["note_continuations_joined"] += 1
                    prev = merged
                else:
                    prev = None
    if not replace:
        return blocks
    out = []
    for b in blocks:
        out.extend(replace.get(id(b), [b]))
    return out
