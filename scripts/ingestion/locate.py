#!/usr/bin/env python3
"""Find the place of a stored text span on the page: one tight box for each printed line.

  locate.py --doc <document id> --chunk <chunk id> --start B --end E [--json]

--start and --end are byte offsets into the chunk, as `archon docs verify-quote --json` and
`archon corpus-index dump-blocks` print them.

  1. `corpus-index dump-blocks --doc` gives the chunk's layout blocks: byte range, page, box and text.
     The blocks that overlap the span give its text and its page.
  2. `pdftotext -tsv` gives every word of that page with its box, in reading order.
  3. The span's words are matched, in order, with the page's words inside those blocks' boxes.
  4. The matched words are grouped into one box a line, [x0, y0, x1, y1] in PDF points from the top left
     of the page as displayed (`pdftotext` applies the page's rotation to its boxes and to its crops).

Nothing is estimated: a span that is empty, off a character boundary, across a page break or not found
on the page is an error (exit code 1), not a box.
"""
import argparse
import json
import re
import sys
import unicodedata
from functools import lru_cache

from ignorable import fold_ignorable
from store_reader import RAW_CODE, Archon, exit_with, run, source_pdf

MARGIN = 3.0   # points added around the blocks' boxes


class LocateError(Exception):
    """The span has no place on the page."""


class PageBreak(LocateError):
    """The span's blocks stand on more than one page."""


@lru_cache(maxsize=None)
def page_words(pdf, page):
    """The words of one page, in reading order: [{x0, y0, x1, y1, text}]."""
    out = run("pdftotext", "-enc", "UTF-8", "-tsv", "-f", str(page), "-l", str(page), str(pdf), "-")
    words = []
    for line in out.split("\n")[1:]:
        f = line.split("\t")
        if len(f) < 12 or f[0] != "5":   # level 5 is a word
            continue
        x0, y0, w, h = map(float, f[6:10])
        words.append({"x0": x0, "y0": y0, "x1": x0 + w, "y1": y0 + h, "text": f[11]})
    return words


def page_rotation(pdf, page):
    m = re.search(rf"^Page +{page} rot: +(\d+)", run("pdfinfo", "-f", str(page), "-l", str(page), str(pdf)), re.M)
    return int(m.group(1)) if m else 0


# Latin ligature characters and their letters: poppler keeps them in some PDFs and expands them in others
LIGATURES = {"ﬀ": "ff", "ﬁ": "fi", "ﬂ": "fl", "ﬃ": "ffi", "ﬄ": "ffl",
             "ﬅ": "st", "ﬆ": "st"}
# the stored text can hold these characters as HTML entities
ENTITIES = {"&lt;": "<", "&gt;": ">", "&quot;": '"', "&#x27;": "'", "&amp;": "&"}


def fold(s):
    """`s` as both sides of a comparison read it: composed accents, no ignorable characters, ligatures as
    letters, entities as characters."""
    s = fold_ignorable(unicodedata.normalize("NFC", s))
    s = "".join(LIGATURES.get(c, c) for c in s)
    for entity, c in ENTITIES.items():
        s = s.replace(entity, c)
    return s


def bare(s):
    """`s` without its accents. The extractor attaches an accent that poppler printed as a raw code
    ('Jau\\x02' 'sovec' is stored as 'Jaušovec'), so a comparison across a raw code ignores accents."""
    return "".join(c for c in unicodedata.normalize("NFD", s) if not unicodedata.combining(c))


def page_pattern(word):
    """A page word as a regular expression over the stored text without accents. A raw glyph code stands
    for what it was repaired to: up to two characters (a ligature) or none (a space)."""
    return "".join(".{0,2}" if RAW_CODE.match(c) else re.escape(c) for c in bare(word))


def same(page, stored):
    """The page's text and the stored text are equal, raw glyph codes aside."""
    if page == stored:
        return True
    return bool(RAW_CODE.search(page)) and re.fullmatch(page_pattern(page), bare(stored), re.S) is not None


def span_text(blocks, chunk, start, end):
    """(the span's text, the blocks it overlaps, its page)."""
    if end <= start:
        raise LocateError(f"empty span {start}..{end}")
    hits = sorted((b for b in blocks if b["kind"] == "block" and b["chunk_id"] == chunk
                   and b["char_start"] < end and start < b["char_end"]), key=lambda b: b["char_start"])
    if not hits:
        raise LocateError(f"no layout block of {chunk} overlaps bytes {start}..{end}")
    pages = sorted({b["page"] for b in hits})
    if len(pages) > 1:
        raise PageBreak(f"span {start}..{end} crosses a page break (pages {pages})")
    parts = []
    for b in hits:   # `char_start` and `char_end` are byte offsets in spite of their names
        if "slice" not in b:
            raise LocateError(f"block {b['block_idx']} of {chunk}: {b.get('slice_error')}")
        lo, hi = max(start, b["char_start"]) - b["char_start"], min(end, b["char_end"]) - b["char_start"]
        try:
            parts.append(b["slice"].encode("utf-8")[lo:hi].decode("utf-8"))
        except UnicodeDecodeError as e:
            raise LocateError(f"span {start}..{end} is not on a character boundary in block {b['block_idx']}") from e
    return " ".join(parts), hits, pages[0]


def match_words(tokens, words):
    """The indices of the page words that are `tokens`, in order, or None. A page word that ends in '-'
    may join the next one, and a token may be several page words. Words made only of ignorable characters
    are passed over."""
    tokens = [t for t in map(fold, tokens) if t]
    texts = [fold(w["text"]) for w in words]
    n = len(texts)
    for s in range(n):
        i, k, used = s, 0, []
        while k < len(tokens) and i < n:
            w, t = texts[i], tokens[k]
            if not w:
                i += 1
                continue
            if w.endswith("-") and i + 1 < n and not same(w, t) and same(w[:-1] + texts[i + 1], t):
                j = i + 1
            else:
                # join words until they reach the token; a raw code may stand for fewer characters, so a
                # join that is long enough may still need its next word
                joined, j = w, i
                while (len(joined) < len(t) or RAW_CODE.search(joined)) and j + 1 < n and not same(joined, t):
                    j += 1
                    joined += texts[j]
                    if len(bare(joined)) > 2 * len(t) + 4:
                        break
                if not same(joined, t):
                    break
            used += range(i, j + 1)
            i, k = j + 1, k + 1
        if tokens and k == len(tokens):
            return used
    return match_characters(tokens, texts)


def match_characters(tokens, texts):
    """The run of page words whose characters, without spaces and accents, are the span's. Subscripts,
    spaced small capitals and formulas are split into words differently by the extractor and by
    `pdftotext`; the characters are the same. A hyphen at the end of a page word may be missing from the span."""
    target = bare("".join(tokens))
    if not target:
        return None
    for s in range(len(texts)):
        pattern = ""
        for i in range(s, len(texts)):
            w = texts[i]
            if w.endswith("-") and i + 1 < len(texts) and not re.match(pattern + page_pattern(w), target, re.S):
                w = w[:-1]
            pattern += page_pattern(w)
            if not re.match(pattern, target, re.S):
                break
            if re.fullmatch(pattern, target, re.S):
                return list(range(s, i + 1))
    return None


def line_boxes(words):
    """The matched words grouped into one box for each printed run."""
    runs = []
    for w in words:
        vertical = (w["y1"] - w["y0"]) > 1.5 * (w["x1"] - w["x0"]) and len(w["text"]) >= 3
        if runs and not vertical:
            last = runs[-1]
            overlap = min(max(x["y1"] for x in last), w["y1"]) - max(min(x["y0"] for x in last), w["y0"])
            gap = w["x0"] - max(x["x1"] for x in last)
            # a word set into the one before it: it starts further right, inside that word's box, and shares half its
            # own height or the other's with it (the raised A of TeX's logo starts 3.6 points inside the L). The
            # next line, under a run of one word, shares less: only the parts where tall boxes overlap
            before = last[-1]
            shared = min(before["y1"], w["y1"]) - max(before["y0"], w["y0"])
            inside = (before["x0"] < w["x0"] < before["x1"]
                      and shared >= 0.5 * min(before["y1"] - before["y0"], w["y1"] - w["y0"]))
            # next to the run and at its height, also when raised or lowered (a footnote mark, a subscript)
            if overlap > 0 and gap <= 6 and (gap >= -2 or inside):
                last.append(w)
                continue
        runs.append([w])
    boxes = []
    for ws in runs:
        # The height is that of all the words, but at most 35 % of a line beyond the middle word's top and
        # bottom: a raised mark stays inside, and one tall glyph box cannot reach into the next line.
        tops, bottoms, mid = sorted(x["y0"] for x in ws), sorted(x["y1"] for x in ws), len(ws) // 2
        slack = 0.35 * max(bottoms[mid] - tops[mid], 1.0)
        box = [min(x["x0"] for x in ws), max(tops[0], tops[mid] - slack),
               max(x["x1"] for x in ws), min(bottoms[-1], bottoms[mid] + slack)]
        boxes.append({"bbox": [round(v, 2) for v in box], "words": [x["text"] for x in ws]})
    return boxes


def locate(archon, doc, chunk, start, end):
    """The place of bytes start..end of `chunk`, a chunk of the Document `doc`."""
    text, hits, page = span_text(archon.blocks(doc.id), chunk, start, end)
    tokens = [t for t in text.split() if fold(t)]
    if not tokens:
        raise LocateError(f"span {start}..{end} holds no words")
    pdf = source_pdf(doc)
    words = page_words(pdf, page)
    x0, y0 = min(b["x0"] for b in hits) - MARGIN, min(b["y0"] for b in hits) - MARGIN
    x1, y1 = max(b["x1"] for b in hits) + MARGIN, max(b["y1"] for b in hits) + MARGIN
    inside = [w for w in words if x0 <= (w["x0"] + w["x1"]) / 2 <= x1 and y0 <= (w["y0"] + w["y1"]) / 2 <= y1]
    rotation, scope = page_rotation(pdf, page), "blocks"
    used = match_words(tokens, inside)
    if used is None and rotation:
        # the blocks' boxes can be those of the page before its rotation: look on the whole page
        inside, scope = words, "page"
        used = match_words(tokens, inside)
    if used is None:
        raise LocateError(f"the span's text is not among the {len(inside)} words of its blocks on page {page}: "
                          f"{text[:80]!r}")
    return {"document_id": doc.id, "chunk_id": chunk, "byte_start": start, "byte_end": end, "page": page,
            "pdf": str(pdf), "rotation": rotation, "text": text, "match_scope": scope,
            "boxes": line_boxes([inside[i] for i in used])}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--archon", default="archon", metavar="PATH",
                    help="the archon binary (default: the one on the PATH)")
    ap.add_argument("--doc", required=True, help="document id, as `archon docs list` prints it")
    ap.add_argument("--chunk", required=True, help="chunk id")
    ap.add_argument("--start", type=int, required=True, help="first byte of the span in the chunk")
    ap.add_argument("--end", type=int, required=True, help="the byte after the span's last")
    ap.add_argument("--json", action="store_true", help="print the result as JSON")
    a = ap.parse_args()
    archon = Archon(a.archon)
    try:
        doc = next((d for d in archon.ingested_pdfs() if d.id == a.doc), None)
        if doc is None:
            raise LocateError(f"{a.doc} is no Ingested PDF of the store")
        r = locate(archon, doc, a.chunk, a.start, a.end)
    except LocateError as e:
        print(f"locate: {e}", file=sys.stderr)
        return 1
    if a.json:
        print(json.dumps(r, ensure_ascii=False))
        return 0
    print(f"p{r['page']}, rotation {r['rotation']}, {len(r['boxes'])} box(es) for {r['text'][:70]!r}")
    for b in r["boxes"]:
        print(f"  {b['bbox']}  {' '.join(b['words'])[:70]}")
    return 0


if __name__ == "__main__":
    exit_with(main)
