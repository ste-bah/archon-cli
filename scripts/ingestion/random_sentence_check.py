#!/usr/bin/env python3
"""Check that sentences read from the source PDFs are found in an archon store, on the right page.

Draws --n sentences from random pages of the Ingested PDFs. The sentences come from `pdftotext`, not
from the store. Each one is looked up with `archon docs verify-quote <sentence> --doc <id> --json`, and
it is good when the first location that command gives
  - has the verdict `exact` or `stepped` (exact once display equations between its words are left out),
  - is on the page the sentence was drawn from, and
  - has a bounding box.
The check passes when the share of good sentences is at least --min. Stepped matches are good, but they
are counted apart and the equations they left out are named.

A sentence is drawn again, and counted, when it stands on more than one page of its PDF (verify-quote
gives the first, so there is no one right page), when it holds a raw glyph code (a character that
`pdftotext` could not map and the native extractor repaired), or when `pdftotext` put pieces of the page
together that the page and the store keep apart:
  - one of its lines is a number and nothing else: the number of a code line or a note in the margin;
  - it runs into a new paragraph, a blank line with a capital after it: a heading, a caption or a table has
    no full stop, so the text after it looks like the same sentence.

The default sample and bar were measured on twelve public PDFs of the TeX Live documentation, in two
stores of six, with seeds 1 to 10: a sound store gave 57 to 60 of 60. With two of the six source PDFs
reversed, replaced, or missing pages from the store, 38 to 55 of 60 were good. A sample of 20 is too small to
tell the second from the first on every seed.

  random_sentence_check.py --n 60 --seed 7
"""
import json
import random
import re

from store_reader import (RAW_CODE, Archon, CheckError, arguments, exit_with, page_texts, positive_int, share,
                          source_pdf)

# a sentence of 80 to 220 characters that follows the end of another
SENTENCE = re.compile(r"(?<=[.!?]\s)([A-Z][^.!?]{80,220}[.!?])(?=\s)")
NUMBER_LINE = re.compile(r"\n[ \t]*\d+[ \t]*\n")
NEW_PARAGRAPH = re.compile(r"\n[ \t]*\n\s*[^\W\d_]")   # its last letter is looked at for a capital
GOOD = ("exact", "stepped")
TRIES = 20   # draws attempted for each sentence wanted


def candidates(page):
    """The page's sentences as `pdftotext` prints them, line breaks included."""
    text = f" {page} "
    found = (text[m.start():m.end()] for m in SENTENCE.finditer(text.replace("\n", " ")))
    return [s for s in found if len(s.split()) >= 12 and "http" not in s]


def pages_with(pages, sentence):
    """The 1-based pages that hold the sentence, whitespace aside."""
    needle = " ".join(sentence.split())
    return [i for i, page in enumerate(pages, 1) if needle in " ".join(page.split())]


def draw(docs, n, rnd):
    """([(document, page, sentence)], {why a draw was repeated: how often}); fewer than `n` draws when the
    PDFs do not give them."""
    draws, again = [], {"on more than one page": 0, "raw glyph code": 0, "a number alone on its line": 0,
                        "runs into a new paragraph": 0}
    for _ in range(n * TRIES):
        if len(draws) == n:
            break
        doc = rnd.choice(docs)
        pages = page_texts(source_pdf(doc))
        if not pages:
            continue
        p = rnd.randint(1, len(pages))
        found = candidates(pages[p - 1])
        if not found:
            continue
        printed = rnd.choice(found)
        sentence = printed.replace("\n", " ")
        if len(pages_with(pages, sentence)) > 1:
            again["on more than one page"] += 1
        elif RAW_CODE.search(sentence):
            again["raw glyph code"] += 1
        elif NUMBER_LINE.search(printed):
            again["a number alone on its line"] += 1
        elif any(m.group()[-1].isupper() for m in NEW_PARAGRAPH.finditer(printed)):
            again["runs into a new paragraph"] += 1
        else:
            draws.append((doc, p, sentence))
    return draws, again


def first_location(archon, doc, sentence):
    """verify-quote's first location of the sentence, or None when it finds none."""
    out = archon.run("docs", "verify-quote", sentence, "--doc", doc.id, "--json")
    try:
        locations = json.loads(out)["locations"]
        for loc in locations:
            loc["verdict"], loc["fragments"], loc["steps_over"]   # an answer without them cannot be judged
    except (ValueError, KeyError, TypeError) as e:
        raise CheckError(f"cannot read verify-quote's answer ({e!r}): {out[:200]!r}") from e
    return locations[0] if locations else None


def equations(loc):
    """The equations a stepped match left out: by number, or by box when they have none."""
    named = []
    for e in loc["steps_over"]:
        what = ", ".join(f"({t})" for t in e["tags"]) or "unnumbered [" + ", ".join(f"{v:.0f}" for v in e["bbox"]) + "]"
        named.append(f"{what} on p{e['page']}")
    return "; ".join(named)


def judge(loc, page):
    """(is it good, what was found) for a sentence drawn from `page`."""
    if loc is None:
        return False, "not found"
    fragment = (loc["fragments"] or [{}])[0]
    found = fragment.get("page")
    good = loc["verdict"] in GOOD and found == page and bool(fragment.get("bbox"))
    said = f"{loc['verdict']} on p{found}" + ("" if fragment.get("bbox") else ", no box")
    return good, said + (f", stepping over {equations(loc)}" if loc["verdict"] == "stepped" else "")


def main():
    ap = arguments(__doc__)
    ap.add_argument("--n", type=positive_int, default=60, help="sentences to draw (default: 60)")
    ap.add_argument("--min", type=share, default=0.95, help="share of them that must be good (default: 0.95)")
    ap.add_argument("--seed", type=int, default=7, help="seed of the draw (default: 7)")
    ap.add_argument("--docs", metavar="FILE", help="draw only from the PDFs whose file names FILE lists, one a line")
    a = ap.parse_args()
    archon = Archon(a.archon)
    docs = archon.ingested_pdfs(a.docs)
    if not docs:
        print("FAIL: no Ingested PDF to draw from")
        return 1
    draws, again = draw(docs, a.n, random.Random(a.seed))
    if len(draws) < a.n:
        print(f"FAIL: only {len(draws)} of {a.n} sentences could be drawn from {len(docs)} PDF(s); "
              f"drawn again: {again}")
        return 1
    good = stepped = 0
    for doc, page, sentence in draws:
        loc = first_location(archon, doc, sentence)
        ok, said = judge(loc, page)
        good += ok
        stepped += ok and loc["verdict"] == "stepped"
        print(f"{'ok ' if ok else 'BAD'} {doc.name} p{page}: {said} | {sentence[:70]}")
    print(f"{a.n} sentences ({len(set(draws))} different) from {len({d for d, _, _ in draws})} of {len(docs)} PDF(s); "
          f"drawn again: {again}")
    passed = good / a.n >= a.min
    print(f"{'PASS' if passed else 'FAIL'}: {good}/{a.n} good ({good - stepped} exact, {stepped} stepped), "
          f"{a.min:.2f} needed")
    return 0 if passed else 1


if __name__ == "__main__":
    exit_with(main)
