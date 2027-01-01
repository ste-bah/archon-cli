"""Marker's equation processor patched to trim its boxes and rewrite its LaTeX."""

import os
import re

from .equation_boxes import (
    base_font, body_font, EQUATIONS, _italic_span, mark_slanted, _NUMBER_LINE, _overlap, page_glyphs, SYMBOL_FONT,
    trim_equation_box,
)
from .display_rows import glyph_numbers
from .display_layout import equation_html, finish_equation, _line_record


_EQ_PATCHED = False


def apply_equation_patches():
    """Install the patch on Marker's EquationProcessor (idempotent). Before recognition, each
    Equation block's polygon is trimmed of the prose lines it touches (`trim_equation_box`, on
    pdftext's lines and fonts); after it, the LaTeX is rewritten in the PDF's style (`rewrite_latex`).
    EQUATIONS records every equation of the conversion. ARCHON_MARKER_EQUATION_TRIM=off leaves
    Marker's equation handling as it was (the rollback switch)."""
    global _EQ_PATCHED
    if _EQ_PATCHED:
        return
    import marker.processors.equation as eqmod  # noqa: PLC0415
    from marker.schema import BlockTypes  # noqa: PLC0415
    from marker.schema.polygon import PolygonBox  # noqa: PLC0415

    ep = eqmod.EquationProcessor
    original = ep.__call__

    def call(self, document):
        if os.environ.get("ARCHON_MARKER_EQUATION_TRIM", "on") == "off":
            return original(self, document)
        pages = {}
        for page in document.pages:
            eqs = page.contained_blocks(document, (BlockTypes.Equation,))
            if eqs:
                lines = [_line_record(document, ln) for ln in page.contained_blocks(document, (BlockTypes.Line,))]
                pages[page.page_id] = (eqs, lines)
        all_spans = [s for page in document.pages for ln in page.contained_blocks(document, (BlockTypes.Line,))
                     for s in _line_record(document, ln)["spans"]]
        body = body_font(all_spans)
        for page_id, (eqs, lines) in pages.items():
            layout = {str(b.id): [float(v) for v in b.polygon.bbox] for b in eqs}
            for block in eqs:
                box = layout[str(block.id)]
                others = [b for k, b in layout.items() if k != str(block.id)]
                new, cut, note = trim_equation_box(box, lines, body, others)
                if new != box:
                    block.polygon = PolygonBox.from_bbox(new)
                EQUATIONS[str(block.id)] = {"page": page_id, "layout_box": [round(v, 2) for v in box],
                                            "box": [round(v, 2) for v in new], "cut": cut, "note": note,
                                            "body_font": list(body)}
        original(self, document)
        inside_of = {}
        for page_id, (eqs, lines) in pages.items():
            for block in eqs:
                x0, y0, x1, y1 = block.polygon.bbox
                inside_of[str(block.id)] = [
                    ln for ln in lines
                    if _overlap(ln["bbox"][1], ln["bbox"][3], y0, y1) >= 0.5 * max(ln["bbox"][3] - ln["bbox"][1], 0.1)
                    and _overlap(ln["bbox"][0], ln["bbox"][2], x0, x1) >= 0.5 * max(ln["bbox"][2] - ln["bbox"][0], 0.1)]
        # glyphs drawn slanted count as italic (Sala 2019): pdfium's text matrix, read where pdftext reads
        glyphs, slant_read = {}, True
        try:
            glyphs = page_glyphs(document.filepath, sorted(pages))
        except Exception as e:  # noqa: BLE001 — without it, only font names and flags say italic, and no rows are read
            slant_read = False
            print(f"archon-marker: equation glyphs not read ({type(e).__name__}: {e})", file=__import__("sys").stderr)
        for page_id, (eqs, _lines) in pages.items():
            letters = [(g[0], g[1], g[2], g[3], g[5]) for g in glyphs.get(page_id, []) if g[4].isalpha()]
            for block in eqs:
                for ln in inside_of[str(block.id)]:
                    mark_slanted(ln["spans"], letters)
        # single upright letters are trusted where the slant was read (a slanted regular font reads as
        # italic then); without it, only in a PDF whose equations set letters in an italic face
        italic_face = slant_read or any(
            _italic_span(s) and not SYMBOL_FONT.search(base_font(s["font"])) and re.search(r"[A-Za-z]", s["text"])
            for lns in inside_of.values() for ln in lns for s in ln["spans"])
        for page_id, (eqs, lines) in pages.items():
            for block in eqs:
                rec = EQUATIONS[str(block.id)]
                inside = inside_of[str(block.id)]
                spans = [s for ln in inside for s in ln["spans"]]
                numbers = [m.group(1) for ln in inside
                           for m in [_NUMBER_LINE.match("".join(s["text"] for s in ln["spans"]))] if m]
                bx0, by0, bx1, by1 = block.polygon.bbox
                box_glyphs = [g for g in glyphs.get(page_id, [])
                              if bx0 - 1 <= (g[0] + g[2]) / 2 <= bx1 + 1 and by0 - 1 <= (g[1] + g[3]) / 2 <= by1 + 1]
                numbers = list(dict.fromkeys(numbers + glyph_numbers(box_glyphs, bx1)))
                done = finish_equation(block.html, spans, numbers, italic_face, box_glyphs, bx1, glyphs.get(page_id, []))
                if done["latex_raw"]:
                    block.html = equation_html(done["latex"])
                rec.update({**done, "numbers": numbers, "italic_face": italic_face})

    ep.__call__ = call
    _EQ_PATCHED = True
