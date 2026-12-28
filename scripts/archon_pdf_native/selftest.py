"""Selftest: a synthetic TSV run through the pipeline."""

from __future__ import annotations

import re
import sys

from .tsv import tsv_rows
from .output import run_pipeline


def selftest_tsv_lines():
    """Synthetic 3-page TSV: title header, 2 columns (deliberately interleaved to
    exercise the reorder), a hyphenated line break, running heads on 3 pages,
    bare page numbers, and a 3x2 grid on page 2."""
    rows = ["level\tpage_num\tpar_num\tblock_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext"]
    n = {"par": 0}

    def page(p, w=612.0, h=792.0):
        rows.append(f"1\t{p}\t0\t0\t0\t0\t0\t0\t{w}\t{h}\t-1\t###PAGE###")

    def block(p, words_lines, x, y, wordw=40.0, wh=10.0, line_h=14.0, indents=None):
        n["par"] += 1
        par = n["par"]
        for li, words in enumerate(words_lines):
            wx = x + (indents[li] if indents else 0.0)
            for wi, w in enumerate(words):
                rows.append(
                    f"5\t{p}\t{par}\t0\t{li}\t{wi}\t{wx:.2f}\t{y + li * line_h:.2f}\t{wordw:.2f}\t{wh:.2f}\t100\t{w}"
                )
                wx += wordw + 5

    # Page 1 — running head, title (big glyphs), interleaved 2-column body, page number.
    page(1)
    block(1, [["Journal", "of", "Testing"]], 200, 30)
    block(1, [["On", "Native", "Extraction"]], 150, 90, wordw=90, wh=22)
    block(1, [["The", "left", "column", "begins", "the", "analy-"], ["sis", "of", "position."]], 72, 150, wordw=32.0)
    block(1, [["Right", "column", "starts", "here", "instead."]], 330, 150)
    block(1, [["Left", "middle", "paragraph", "content", "continues."]], 72, 300)
    block(1, [["Right", "middle", "paragraph", "text", "continues."]], 330, 300)
    block(1, [["Left", "bottom", "paragraph", "concludes", "column."]], 72, 450)
    block(1, [["Right", "bottom", "paragraph", "ends", "page."]], 330, 450)
    block(1, [["1"]], 300, 762, wordw=10)
    # Page 2 — running head, a paragraph, a 3x2 grid, page number.
    page(2)
    block(2, [["Journal", "of", "Testing"]], 200, 30)
    block(2, [["Results", "appear", "in", "the", "table", "below."]], 72, 120)
    for r, (a, b) in enumerate([("Year", "N"), ("2019", "12"), ("2020", "8")]):
        block(2, [[a]], 100, 200 + r * 20, wordw=30)
        block(2, [[b]], 200, 200 + r * 20, wordw=30)
    block(2, [["2"]], 300, 762, wordw=10)
    # Page 3 — running head, a paragraph, page number.
    page(3)
    block(3, [["Journal", "of", "Testing"]], 200, 30)
    block(3, [["Closing", "discussion", "paragraph", "on", "page", "three."]], 72, 120)
    block(3, [["3"]], 300, 762, wordw=10)
    # Page 4 — paragraph-segmentation fixtures. (a) ONE poppler block holding three indent-only
    # paragraphs (first lines indented 18 pt, last lines short); (b) a double-spaced
    # paragraph that poppler delivers as five single-line blocks (pitch 24 = 2.4 x glyph
    # height), whose third line begins a new paragraph with an indent; (c) a
    # hanging-indent reference list in one block; (d) a centered two-line title.
    page(4)
    block(4, [["Journal", "of", "Testing"]], 200, 30)
    block(
        4,
        [
            ["Alpha", "paragraph", "opens", "with", "an", "indent", "here."],
            ["alpha", "continues", "on", "a", "full", "line", "again."],
            ["alpha", "ends", "short."],
            ["Beta", "paragraph", "opens", "with", "an", "indent", "too."],
            ["beta", "continues", "on", "a", "full", "line", "again."],
            ["Gamma", "paragraph", "opens", "with", "an", "indent", "last."],
            ["gamma", "continues", "and", "then", "it", "ends", "here."],
        ],
        72,
        100,
        wordw=30.0,
        indents=[18, 0, 0, 18, 0, 18, 0],
    )
    for li, words in enumerate(
        [
            ["Double", "spaced", "line", "one", "of", "the", "abstract."],
            ["double", "spaced", "line", "two", "of", "the", "abstract."],
            ["Second", "paragraph", "starts", "indented", "on", "line", "three."],
            ["double", "spaced", "line", "four", "continues", "the", "second."],
            ["double", "spaced", "line", "five", "closes", "the", "second."],
        ]
    ):
        block(4, [words], 72 + (18 if li == 2 else 0), 300 + li * 24, wordw=30.0)
    block(
        4,
        [
            ["Reference", "one", "author", "title", "journal", "year", "pages."],
            ["continued", "on", "the", "indented", "second", "line."],
            ["Reference", "two", "author", "title", "journal", "year", "pages."],
            ["continued", "on", "the", "indented", "second", "line", "also."],
        ],
        72,
        500,
        wordw=30.0,
        indents=[0, 20, 0, 20],
    )
    block(4, [["A", "Centered", "Title"], ["Second", "Line"]], 220, 640, wordw=40.0, wh=18.0, indents=[0, 42])
    block(4, [["4"]], 300, 762, wordw=10)
    return rows


def selftest():
    page_dims, blocks = tsv_rows(iter(selftest_tsv_lines()))
    tree = run_pipeline(page_dims, blocks, engine="tsv")

    def leaves(t):
        out = []
        for pg in t["children"]:
            out.extend(pg["children"])
        return out

    ls = leaves(tree)
    texts = [re.sub(r"<[^>]+>", "", l["html"]) for l in ls]
    fail = []
    if any("Journal of Testing" in t for t in texts):
        fail.append("running head not stripped")
    if not any(l["block_type"] == "SectionHeader" and "Native Extraction" in l["html"] for l in ls):
        fail.append("title not classified as SectionHeader")
    if not any("analysis of position." in t for t in texts):
        fail.append("hyphenated line break not merged")
    if "1" not in texts or "2" not in texts:
        fail.append("bare page numbers must be KEPT (locator capture is Rust-side)")
    tables = [l for l in ls if l["block_type"] == "Table"]
    if len(tables) != 1 or "<td>Year</td>" not in tables[0]["html"] or "<td>2020</td>" not in tables[0]["html"]:
        fail.append("3x2 grid not detected as a Table")
    p1 = [re.sub(r"<[^>]+>", "", l["html"]) for l in tree["children"][0]["children"]]
    body = [t for t in p1 if t.startswith(("The left", "Left", "Right"))]
    if body != [
        "The left column begins the analysis of position.",
        "Left middle paragraph content continues.",
        "Left bottom paragraph concludes column.",
        "Right column starts here instead.",
        "Right middle paragraph text continues.",
        "Right bottom paragraph ends page.",
    ]:
        fail.append(f"2-column reorder wrong: {body}")
    for l in ls:
        if not (isinstance(l["bbox"], list) and len(l["bbox"]) == 4 and l["bbox"][2] > l["bbox"][0]):
            fail.append(f"degenerate bbox on {l['id']}")
            break
    # paragraph geometry on page 4
    p4 = [re.sub(r"<[^>]+>", "", l["html"]) for l in tree["children"][3]["children"]]
    paras = [t for t in p4 if t.startswith(("Alpha", "Beta", "Gamma"))]
    if [t.split()[0] for t in paras] != ["Alpha", "Beta", "Gamma"] or not paras[0].endswith("alpha ends short."):
        fail.append(f"indent-only paragraphs not split into three: {paras}")
    ds = [t for t in p4 if t.startswith(("Double", "Second"))]
    if len(ds) != 2 or not ds[0].endswith("two of the abstract.") or not ds[1].endswith("closes the second."):
        fail.append(f"double-spaced lines not merged into two paragraphs: {ds}")
    refs = [t for t in p4 if t.startswith("Reference")]
    if len(refs) != 2 or not refs[0].endswith("second line.") or not refs[1].endswith("line also."):
        fail.append(f"hanging-indent references not split per reference: {refs}")
    if not any(t == "A Centered Title Second Line" for t in p4):
        fail.append(f"centered title must stay one block: {p4}")
    if fail:
        for f in fail:
            print(f"SELFTEST FAIL: {f}", file=sys.stderr)
        return None
    print("SELFTEST OK", file=sys.stderr)
    return tree
