#!/usr/bin/env python3
"""Check that stored sentences can be cut back out of their source PDFs.

Draws --n sentences from the sentence rows of random Ingested PDFs (`archon corpus-index dump-blocks`),
finds each one's boxes on the page with locate.py, has `pdftotext` read each box on its own, and compares
what it reads with the stored sentence. A sentence is exact when every box gives back its own words and
the boxes together give back the whole sentence; spaces and line-end hyphens are not compared. Letters
of a word that only touches the box, with its middle outside it, are not the box's text. The check passes when the share of exact sentences is at least --min.

A sentence that runs over a page break has no single page; it is drawn again and counted.

The default bar was measured on twelve public PDFs of the TeX Live documentation, in two stores of six,
with seeds 1 to 10: a sound store gave 48 to 50 of 50, and the misses were text of tables and display
equations, which `pdftotext` puts in another order than the store. With two of the six source PDFs
reversed, or moved by 40 points, 28 to 37 of 50 came back.

  locate_roundtrip.py --n 50 --seed 7
"""
import math
import random

from locate import LocateError, PageBreak, fold, locate, page_words, same
from store_reader import Archon, arguments, exit_with, positive_int, run, share

SHORTEST = 20   # bytes; shorter sentence rows are not drawn
TRIES = 6       # draws attempted for each sentence wanted


def crop_rectangle(bbox):
    """(x, y, width, height) in whole points. `pdftotext` takes every glyph its rectangle touches, so the
    rectangle is rounded outward along the line, to keep the first and last glyph, and inward across it, to
    stay clear of the lines above and below. A box under 4 points across is taken as it is."""
    x0, y0, x1, y1 = bbox

    def outward(a, b, extra=0):
        return math.floor(a) - extra, math.ceil(b) - math.floor(a) + 2 * extra

    def inward(a, b):
        size = math.floor(b) - math.ceil(a)
        return (math.ceil(a), size) if size >= 4 else outward(a, b)

    if x1 - x0 >= y1 - y0:
        (x, w), (y, h) = outward(x0, x1), inward(y0, y1)
    else:   # vertical text: poppler's box can be a fraction of a point short at its ends
        (x, w), (y, h) = inward(x0, x1), outward(y0, y1, 1)
    return x, y, w, h


def crop(pdf, page, bbox):
    """The words `pdftotext` reads inside the box."""
    x, y, w, h = crop_rectangle(bbox)
    text = run("pdftotext", "-enc", "UTF-8", "-f", str(page), "-l", str(page),
               "-x", str(x), "-y", str(y), "-W", str(w), "-H", str(h), str(pdf), "-")
    return fold(text).split()


def joins_to(cropped, stored):
    """The cropped words are the stored words once line-end hyphens are joined where the stored text
    joined them: 'dem-' 'onstrate' is 'demonstrate', while 'within-' in 'within- and between-subject'
    keeps its hyphen and stays a word of its own."""
    i = j = 0
    while i < len(cropped) and j < len(stored):
        w = cropped[i]
        if w == stored[j]:
            i += 1
        elif (w.endswith("-") and len(w) > 1 and i + 1 < len(cropped)
              and stored[j] in (w[:-1] + cropped[i + 1], w + cropped[i + 1])):
            i += 2
        else:
            return False
        j += 1
    return i == len(cropped) and j == len(stored)


def dehyphenate(words):
    """`words` with every 'video-' 'based' joined as 'videobased'."""
    out = []
    for w in words:
        if out and out[-1].endswith("-") and len(out[-1]) > 1 and w[:1].islower():
            out[-1] = out[-1][:-1] + w
        else:
            out.append(w)
    return out


def same_span(cropped, stored):
    """The cropped words give back the stored words. Spaces are not compared: `pdftotext` splits
    subscripts and spaced capitals differently when it reads a page and when it reads a box."""
    return joins_to(cropped, stored) or any(same("".join(words), "".join(stored))
                                            for words in (cropped, dehyphenate(cropped)))


def without_neighbors(got, want, place, bbox):
    """`got` without the letters of words beside the box, if it then reads as `want`; else `got`. In a font whose
    boxes are taller than its lines, the box of a line touches words of the lines above and below. Such a word
    has its middle outside the box; a word with its middle inside is covered by the box and stays."""
    x0, y0, x1, y1 = bbox
    beside = [fold(w["text"]) for w in page_words(place["pdf"], place["page"])
              if w["x0"] < x1 + 1 and x0 - 1 < w["x1"] and w["y0"] < y1 and y0 < w["y1"]
              and not (x0 <= (w["x0"] + w["x1"]) / 2 <= x1 and y0 <= (w["y0"] + w["y1"]) / 2 <= y1)]
    target = "".join(want)
    kept = {0: []}   # how much of `target` is read so far: the words that read it
    for word in got:
        after = {n + len(word): [*words, word] for n, words in kept.items() if target.startswith(word, n)}
        if any(word in w for w in beside):
            after = {**kept, **after}
        kept = after
    return kept.get(len(target), got)


def problems(place):
    """What does not come back from the PDF for a located sentence."""
    found, cropped = [], []
    for b in place["boxes"]:
        got, want = crop(place["pdf"], place["page"], b["bbox"]), fold(" ".join(b["words"])).split()
        if "".join(got) != "".join(want):
            got = without_neighbors(got, want, place, b["bbox"])
        cropped += got
        if "".join(got) != "".join(want):
            found.append(f"box {b['bbox']} reads {' '.join(got)!r}, not {' '.join(want)!r}")
    if not found and not same_span(cropped, fold(place["text"]).split()):
        found.append(f"the boxes read {' '.join(cropped)!r}, not {place['text']!r}")
    return found


def main():
    ap = arguments(__doc__)
    ap.add_argument("--n", type=positive_int, default=50, help="sentences to draw (default: 50)")
    ap.add_argument("--min", type=share, default=0.96, help="share of them that must be exact (default: 0.96)")
    ap.add_argument("--seed", type=int, default=7, help="seed of the draw (default: 7)")
    ap.add_argument("--docs", metavar="FILE", help="draw only from the PDFs whose file names FILE lists, one a line")
    a = ap.parse_args()
    archon = Archon(a.archon)
    docs = archon.ingested_pdfs(a.docs)
    if not docs:
        print("FAIL: no Ingested PDF to draw from")
        return 1
    rnd = random.Random(a.seed)
    drawn, exact, across = [], 0, 0
    for _ in range(a.n * TRIES):
        if len(drawn) == a.n:
            break
        doc = rnd.choice(docs)
        rows = [r for r in archon.blocks(doc.id)
                if r["kind"] == "sentence" and r["byte_end"] - r["byte_start"] >= SHORTEST]
        if not rows:
            continue
        s = rnd.choice(rows)
        span = (s["chunk_id"], s["byte_start"], s["byte_end"])
        try:
            place = locate(archon, doc, *span)
            bad, said = problems(place), f"p{place['page']} {len(place['boxes'])} box(es) {place['text'][:60]!r}"
        except PageBreak:
            across += 1
            continue
        except LocateError as e:
            bad, said = [str(e)], "not located"
        drawn.append((doc.id, *span))
        exact += not bad
        print(f"{'BAD' if bad else 'ok '} {doc.name} {span[0]} {span[1]}..{span[2]} {said}")
        for b in bad:
            print(f"      {b}")
    print(f"{len(drawn)} sentences ({len(set(drawn))} different) from {len({d[0] for d in drawn})} of {len(docs)} "
          f"PDF(s); across a page break, drawn again: {across}")
    if len(drawn) < a.n:
        print(f"FAIL: only {len(drawn)} of {a.n} sentences could be drawn")
        return 1
    passed = exact / a.n >= a.min
    print(f"{'PASS' if passed else 'FAIL'}: {exact}/{a.n} exact, {a.min:.2f} needed")
    return 0 if passed else 1


if __name__ == "__main__":
    exit_with(main)
