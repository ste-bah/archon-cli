#!/usr/bin/env python3
"""Check the paragraph rows of an archon store. One of three checks is run:

  --sample N        Draws N paragraph rows from random Ingested PDFs (`archon corpus-index
                    dump-paragraphs`) and checks that the hash recorded for each row is the hash of the
                    text its offsets select in the store now, and that it has a box on the page, a role,
                    a page number and a derivation version. A PDF without paragraph rows fails.
  --sections        Checks that the share of body paragraphs with a section path is at least --min.
                    Every PDF counts, also one without headings.
  --raw-codes FILE  Looks for raw glyph codes in the paragraph texts of FILE, the `doc_paragraphs.jsonl`
                    that `archon corpus-index export-snapshot --out DIR` writes. A raw glyph code (a
                    control character or a private-use code point) is a character that no font map
                    explained. Body and abstract rows must have none, except in the documents that
                    --accept lists.

  audit_paragraphs.py --sample 50 --seed 3
"""
import json
import random
from collections import Counter

from store_reader import (RAW_CODE, Archon, ArchonFailed, arguments, exit_with, json_lines, positive_int,
                          read_text, share)

# `pdftotext` can place the first glyphs of a line a point or two outside the page
OUTSIDE = -5


def row_problems(row):
    """What is wrong with one row of `dump-paragraphs`."""
    problems = []
    if "slice_error" in row:
        problems.append(row["slice_error"])
    elif row["text_sha256"] != row["slice_sha256"]:
        problems.append("the recorded hash is not the hash of the text in the store")
    try:
        x0, y0, x1, y1 = json.loads(row["bbox"])
        boxed = x1 > x0 and y1 > y0 and min(x0, y0) >= OUTSIDE
    except (TypeError, ValueError):
        boxed = False
    if not boxed:
        problems.append(f"bad box {row['bbox']}")
    if not row["role"]:
        problems.append("no role")
    if row["page"] < 1:
        problems.append(f"page {row['page']}")
    if not row["derivation_version"]:
        problems.append("no derivation version")
    return problems


def paragraph_rows(archon, doc):
    """The document's rows. A PDF without any is a problem of the store, not of the check."""
    try:
        return archon.paragraphs(doc.id)
    except ArchonFailed as e:
        print(f"FAIL: no paragraph rows for {doc.path}: {e}")
        raise SystemExit(1) from e


def sample(archon, docs, n, seed):
    rnd = random.Random(seed)
    cache, rows = {}, []
    for _ in range(n):
        doc = rnd.choice(docs)
        if doc not in cache:
            cache[doc] = paragraph_rows(archon, doc)
        rows.append((doc, rnd.choice(cache[doc])))
    print(f"{n} paragraph rows ({len({r['para_id'] for _, r in rows})} different) from {len(cache)} of {len(docs)} "
          f"Ingested PDF(s); roles {dict(Counter(r['role'] for _, r in rows))}")
    bad = {(doc.path, r["para_id"]): row_problems(r) for doc, r in rows if row_problems(r)}
    for (path, para), problems in bad.items():
        print(f"  {path} {para}: {'; '.join(problems)}")
    print(f"FAIL: {len(bad)} row(s) with a problem" if bad else
          "PASS: every row has the hash of its text, a box, a role, a page and a derivation version")
    return 1 if bad else 0


def sections(archon, docs, minimum):
    body = [bool(r["section_path"]) for d in docs for r in paragraph_rows(archon, d) if r["role"] == "body"]
    if not body:
        print(f"FAIL: no body paragraph in {len(docs)} Ingested PDF(s)")
        return 1
    passed = sum(body) / len(body) >= minimum
    print(f"{'PASS' if passed else 'FAIL'}: {sum(body)} of {len(body)} body paragraphs in {len(docs)} PDF(s) have a "
          f"section path ({sum(body) / len(body):.3f}, {minimum:.2f} needed)")
    return 0 if passed else 1


def raw_codes(snapshot, accept):
    rows = json_lines(read_text(snapshot))
    if not rows:
        print(f"FAIL: no paragraph row in {snapshot}")
        return 1
    accepted = set(read_text(accept).split()) if accept else set()
    with_code, by_char, example, failing = 0, Counter(), {}, Counter()
    for r in rows:
        codes = RAW_CODE.findall(r["text"])
        if not codes:
            continue
        with_code += 1
        by_char.update(codes)
        for c in codes:
            at = r["text"].index(c)
            example.setdefault(c, (r["document_id"], r["text"][max(0, at - 30):at + 30]))
        if r["role"] in ("body", "abstract") and r["document_id"] not in accepted:
            failing[r["document_id"]] += 1
    print(f"{len(rows)} paragraph rows, {with_code} with a raw glyph code")
    for c, count in by_char.most_common():
        print(f"  U+{ord(c):04X} {count} time(s), first in {example[c][0]}: {example[c][1]!r}")
    for doc, count in failing.most_common():
        print(f"  {doc}: {count} body or abstract row(s)")
    print(f"FAIL: {sum(failing.values())} body or abstract row(s) with a raw glyph code" if failing else
          "PASS: no body or abstract row has a raw glyph code"
          + (" outside the accepted documents" if accepted else ""))
    return 1 if failing else 0


def main():
    ap = arguments(__doc__)
    which = ap.add_mutually_exclusive_group(required=True)
    which.add_argument("--sample", type=positive_int, metavar="N", help="check N rows drawn at random")
    which.add_argument("--sections", action="store_true", help="check how many body paragraphs have a section path")
    which.add_argument("--raw-codes", metavar="FILE",
                       help="look for raw glyph codes in an exported file")
    ap.add_argument("--seed", type=int, default=3, help="--sample: seed of the draw (default: 3)")
    ap.add_argument("--min", type=share, default=0.90, help="--sections: the share needed (default: 0.90)")
    ap.add_argument("--docs", metavar="FILE",
                    help="--sample and --sections: only the PDFs whose file names FILE lists, one a line")
    ap.add_argument("--accept", metavar="FILE", help="--raw-codes: document ids whose raw glyph codes are known")
    a = ap.parse_args()
    if a.raw_codes:
        return raw_codes(a.raw_codes, a.accept)
    archon = Archon(a.archon)
    docs = archon.ingested_pdfs(a.docs)
    if not docs:
        print("FAIL: no Ingested PDF in the store")
        return 1
    return sample(archon, docs, a.sample, a.seed) if a.sample else sections(archon, docs, a.min)


if __name__ == "__main__":
    exit_with(main)
