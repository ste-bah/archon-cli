"""The hybrid and pymupdf engines' extraction."""

from __future__ import annotations

import sys
import tempfile
from collections import Counter, defaultdict

from .model import RawBlock
from .tsv import extract_tsv
from .mupdf_chars import (
    attach_accents, cells_from_chars, cells_hold_cut_letters, join_surrogates, kept_cell, LIGATURES, named_characters,
    restore_math_char, text_blocks, UNMAPPED, without_no_characters,
)
from .glyph_repair import repair_glyph_maps
from .glyph_tables import BAD_GLYPH
from .doubled_glyphs import repair_doubled_glyphs
from .clipped_text import CLIPPED, visible_text_copy
from .mupdf_layout import cap_onnx_threads, layout_tables, MissingDependency
from .table_cells import attach_marker_blocks, cells_from_words, reads_as_entries, return_region_words
from .common import table_html


def extract_hybrid(pdf_path, figures=None, clip_record=None):
    """Hybrid engine: every character comes from poppler (`pdftotext -tsv`, the text the
    verification tools read), and PyMuPDF Layout contributes table geometry only. Words inside a
    layout table region are taken out of the prose and set into that table's cells; the rest is
    the tsv engine's prose. The tsv grid heuristic does not run. `figures`, a dict, takes the pages' figure boxes
    (`layout_tables`); `clip_record`, a dict, the PDF's record of clipped text (`visible_text_copy`)."""
    tables = layout_tables(pdf_path, figures)
    regions = {p0: [(bbox, []) for bbox, _, _, _ in tabs] for p0, tabs in tables.items()}
    glyphs, doubled, clipped, clip_log = Counter(), Counter(), Counter(), {}
    # poppler reads the text the pages show; the glyph maps are repaired against the same copy,
    # then a glyph the font's map reads as one math letter twice is read once
    with tempfile.TemporaryDirectory(prefix="archon-native-") as tmp:
        text_pdf = visible_text_copy(pdf_path, tmp, clipped, clip_log, clip_record)
        page_dims, blocks = extract_tsv(text_pdf, regions=regions,
                                        repair=lambda lines: repair_doubled_glyphs(
                                            text_pdf, repair_glyph_maps(text_pdf, lines, glyphs), doubled))
    if clipped:
        print(f"pdf-native: clipped text: {dict(clipped)}", file=sys.stderr)
    if figures is not None and clip_log:
        figures[CLIPPED] = clip_log
    if glyphs:
        print(f"pdf-native: glyph repair: {dict(glyphs)}", file=sys.stderr)
    if doubled:
        print(f"pdf-native: doubled glyphs: {dict(doubled)}", file=sys.stderr)
    stats = Counter()
    by_page = defaultdict(list)
    for b in blocks:
        by_page[b.page].append(b)
    for p0, tabs in tables.items():
        for (bbox, fallback, cells, turn), (_, words) in zip(tabs, regions[p0]):
            if reads_as_entries(words):
                stats["tables_reading_as_entries"] += 1
                return_region_words(by_page[p0], p0, words, stats, "entry_table_blocks_returned")
                continue
            spans = {}
            grid = cells_from_words(cells, fallback, words, stats, turn, spans)
            if len(grid) < 2 or not any(any(c for c in row) for row in grid):
                stats["tables_dropped_empty"] += 1
                return_region_words(by_page[p0], p0, words, stats, "dropped_table_blocks_returned")
                continue
            tb = RawBlock(p0)
            tb.x0, tb.y0, tb.x1, tb.y1 = bbox
            tb.kind = "Table"
            tb.gated = True
            tb.html = table_html(grid, spans)
            tb.lines = [(0, ["[table]"])]
            # reading position: before the first block of the page that starts below the table's
            # top and overlaps it horizontally, else at the end of the page
            page_blocks = by_page[p0]
            at = next((i for i, b in enumerate(page_blocks)
                       if b.y0 >= tb.y0 and min(b.x1, tb.x1) > max(b.x0, tb.x0)), len(page_blocks))
            page_blocks.insert(at, tb)
    for p0 in list(by_page):
        by_page[p0] = attach_marker_blocks(by_page[p0], stats)
    ordered = [b for p0 in sorted(set(by_page) | set(page_dims)) for b in by_page.get(p0, [])]
    if stats:
        print(f"pdf-native: hybrid tables: {dict(stats)}", file=sys.stderr)
    return page_dims, ordered


NO_CODE = "\ue000"      # stands for such a glyph in the repair: a bad character that says nothing of the glyph


def repair_unmapped(pdf_path, page0, line_chars, codes, stats):
    """Give the unmapped glyphs of a page's `line_chars` ([[[(char, bbox)]]], changed in place) to the hybrid engine's
    glyph repair, each as a word of its own: the glyph's code where poppler would print it as a bad character (a
    control character: `codes`, {bbox: MuPDF's character with the code left in}), else NO_CODE, so that the font
    program's name for the glyph decides ('summationdisplay' → ∑). A glyph the repair does not know stays U+FFFD; so
    does one it gives MuPDF's character (`mupdf`): MuPDF has none for this glyph, so that is another glyph's, drawn
    over it (the plus sign under the stroke of a cancelled term)."""
    found = [(chars, i) for lines in line_chars for chars in lines for i, (c, _bb) in enumerate(chars) if c == UNMAPPED]
    if not found:
        return
    rows = []
    for n, (chars, i) in enumerate(found):
        x0, y0, x1, y1 = bb = chars[i][1]
        code = codes.get(tuple(bb), NO_CODE)
        rows.append("\t".join(map(str, (5, page0 + 1, 0, 0, 0, n, x0, y0, x1 - x0, y1 - y0, 100,
                                        code if BAD_GLYPH.match(code) else NO_CODE))) + "\n")
    stats["unmapped"] += len(found)
    log, counts = [], Counter()
    repaired = repair_glyph_maps(pdf_path, rows, counts, log)
    others = {tuple(entry["box"]) for entry in log for mark in entry.get("chars", ()) if mark[3] == "mupdf"}
    del counts["glyphs_repaired_mupdf"]
    stats.update(counts)
    for (chars, i), before, after in zip(found, rows, repaired):
        x0, y0, w, h = map(float, before.split("\t")[6:10])
        if after == before or (x0, y0, x0 + w, y0 + h) in others:
            stats["unmapped_left"] += 1
        else:   # a glyph repaired to a space comes back empty: the repair strips its words
            text = after.rstrip("\n").split("\t")[11] or " "
            chars[i] = ("".join(LIGATURES.get(c, c) for c in text), chars[i][1])


def extract_pymupdf(pdf_path):
    """PyMuPDF engine: prose from MuPDF's text layer, tables from the PyMuPDF Layout
    model. Same output shape as tsv.

    Frame: every page is de-rotated first (`Page.remove_rotation()`, which pymupdf4llm also
    applies to the pages it reads), so every box is in the displayed frame that poppler,
    pdftoppm and pdf.js use. MuPDF's own coordinates on a /Rotate page are unrotated.
    Tables: `pymupdf4llm.to_json(use_ocr=False)` runs on a private copy of the document. Each
    `table` box of the layout model whose grid has at least 2 rows with text becomes one Table
    block, and its cells are pymupdf4llm's grid: the PDF's own text, never OCR. A table box
    without a usable grid consumes nothing, so its text stays prose. Prose blocks whose centre
    falls inside a Table block are dropped, because their text is in the cells.
    Characters: a glyph whose font maps it to none is repaired by its name or is U+FFFD, never the letter its number
    would be (`repair_unmapped`); a control code or a noncharacter is such a glyph too (`without_no_characters`). A
    letter MuPDF cut to 16 bits is restored by its glyph's name (`restore_math_char`); half a surrogate pair is dropped
    (`join_surrogates`). All are counted on stderr.
    A missing pymupdf.layout or pymupdf4llm fails loudly: this engine never falls back to
    find_tables. Nothing the libraries print may reach stdout, which carries the JSON."""
    import contextlib  # noqa: PLC0415

    try:
        with contextlib.redirect_stdout(sys.stderr):
            cap_onnx_threads()  # before pymupdf.layout builds its sessions
            import pymupdf  # noqa: PLC0415
            import pymupdf.layout  # noqa: F401, PLC0415 — activates Page.get_layout()
            import pymupdf4llm  # noqa: PLC0415
    except ImportError as e:
        raise MissingDependency(
            f"the pymupdf engine needs pymupdf-layout and pymupdf4llm ({e}); point the policy's "
            "pdf_native_python at an interpreter that has them"
        ) from e

    tables = layout_tables(pdf_path)  # shared with the hybrid engine, prose guard included

    page_dims = {}
    blocks = []
    stats = Counter()
    pending_tables = []  # (RawBlock, grid): html is built after every page's fonts are known
    fonts_read = {}  # xref -> the characters the font's glyph names stand for
    doc = pymupdf.open(pdf_path)
    try:
        for page0, page in enumerate(doc):
            if page.rotation:
                page.remove_rotation()
            rect = page.rect
            page_dims[page0] = (rect.width, rect.height)
            # Ligatures expanded ("ﬁ" → "fi"): poppler keeps the code point in some PDFs and
            # expands it in others, so no choice matches it everywhere; the letters are what a
            # reader searches for and quotes (the locator folds both forms).
            # No MediaBox clip: MuPDF drops glyphs whose box pokes outside the MediaBox, and
            # broken glyph boxes (PalatinoLinotype ligatures, for one) made it drop in-page text —
            # up to a quarter of a paper. poppler does not clip; neither does this engine now.
            # No code for a glyph without a character mapping: by default MuPDF returns the glyph's number
            # as if it were a character, so a sum sign reads 'X' and a math font's glyphs read as Armenian.
            coded = pymupdf.TEXTFLAGS_RAWDICT & ~pymupdf.TEXT_PRESERVE_LIGATURES & ~pymupdf.TEXT_MEDIABOX_CLIP
            raw_blocks = text_blocks(page, coded & ~pymupdf.TEXT_CID_FOR_UNKNOWN_UNICODE, pymupdf.TEXT_PRESERVE_LIGATURES)
            # every line's characters, math-restored once, for the cells and the prose
            named = named_characters(doc, page, fonts_read)

            def character(c, font, named=named):
                return without_no_characters(restore_math_char(c, font, stats, named), stats)

            line_chars = [[join_surrogates([(character(ch["c"], sp.get("font")), ch["bbox"])
                                            for sp in line.get("spans", []) for ch in sp.get("chars", [])], stats)
                           for line in b.get("lines", [])] for b in raw_blocks]
            if any(c == UNMAPPED for lines in line_chars for chars in lines for c, _bb in chars):
                codes = {ch["bbox"]: ch["c"] for b in text_blocks(page, coded, pymupdf.TEXT_PRESERVE_LIGATURES)
                         for line in b.get("lines", ()) for sp in line["spans"] for ch in sp["chars"]}
                repair_unmapped(pdf_path, page0, line_chars, codes, stats)
            table_bboxes = []
            for (x0, y0, x1, y1), fallback, cells, _turn in tables.get(page0, []):
                grid = cells_from_chars(cells, fallback, line_chars, (x0, y0, x1, y1), stats)
                if len(grid) < 2 or not any(any(c for c in row) for row in grid):
                    stats["tables_dropped_empty"] += 1
                    continue  # its text stays prose
                tb = RawBlock(page0)
                tb.x0, tb.y0, tb.x1, tb.y1 = x0, y0, x1, y1
                tb.kind = "Table"
                tb.gated = True
                tb.lines = [(0, ["[table]"])]
                blocks.append(tb)
                pending_tables.append((tb, grid))
                table_bboxes.append((x0, y0, x1, y1))

            for bi, b in enumerate(raw_blocks):
                rb = RawBlock(page0)
                for li, line in enumerate(b.get("lines", [])):
                    # Line by line, not block by block: MuPDF can group a caption with the first
                    # rows of its table, and dropping that block lost the caption.
                    lx0, ly0, lx1, ly1 = line["bbox"]
                    cx, cy = (lx0 + lx1) / 2, (ly0 + ly1) / 2
                    if any(tx0 <= cx <= tx1 and ty0 <= cy <= ty1 for tx0, ty0, tx1, ty1 in table_bboxes):
                        continue  # cell text already captured by the table block
                    line_text = attach_accents(line_chars[bi][li])
                    words = line_text.split()
                    if not words:
                        continue
                    lx0, ly0, lx1, ly1 = line["bbox"]
                    sizes = [s.get("size", 0.0) for s in line.get("spans", [])
                             if "".join(ch["c"] for ch in s.get("chars", [])).strip()]
                    size = sorted(sizes)[len(sizes) // 2] if sizes else 0.0
                    for w in words:
                        rb.add_word(w, lx0, ly0, lx1, ly1, size, li)
                if rb.lines:
                    blocks.append(rb)
    finally:
        doc.close()
    cut = cells_hold_cut_letters(stats)
    for tb, grid in pending_tables:
        grid = [[kept_cell(c, cut, stats) for c in row] for row in grid]
        tb.html = table_html(grid)
    if stats["cells_from_extract"] or stats["tables_without_cells"] or stats["tables_dropped_empty"]:
        print(f"pdf-native: table cells from the character stream; pymupdf4llm text kept for "
              f"{stats['cells_from_extract']} empty cell(s) and {stats['tables_without_cells']} table(s) without "
              f"a cell matrix; {stats['tables_dropped_empty']} table(s) with no text left as prose", file=sys.stderr)
    if stats["no_character"]:
        print(f"pdf-native: control codes and noncharacters read as unmapped glyphs: {stats['no_character']}",
              file=sys.stderr)
    if stats["unmapped"]:
        routes = {k: n for k, n in stats.items() if k.startswith(("glyphs_repaired_", "glyph_repair_failed"))}
        print(f"pdf-native: glyphs without a character mapping: {stats['unmapped']}, {stats['unmapped_left']} left as "
              f"U+FFFD; repaired: {routes}", file=sys.stderr)
    if stats["lone_surrogates"]:
        print(f"pdf-native: lone surrogates dropped: {stats['lone_surrogates']}", file=sys.stderr)
    if stats["math_restored"] or stats["hangul_left"]:
        print(f"pdf-native: math characters restored from 16-bit truncation: {stats['math_restored']} "
              f"(cells {'restored' if cut else 'untouched'}); Hangul left: {stats['hangul_left']}", file=sys.stderr)
    return page_dims, blocks
