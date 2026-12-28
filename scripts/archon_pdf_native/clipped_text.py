"""Text the page does not show."""

from __future__ import annotations

import json
import os
import sys
from collections import Counter, defaultdict


CLIPPED = "clipped"     # figures[CLIPPED]: {page0: {"glyphs": n, "matched": n, "words": n, "twins": n, "text": …}}: left out
CLIP_ORIGIN_TOL = 0.02  # a glyph the filter meets is a clipped one when its origin lies this close to one (floating
                        # point; a draft layer's copy of a running head sits 0.1-0.4 pt off the visible one, Hyönä 2019)


def _mupdf_glyphs(page, flags):
    """[(character, origin x, origin y)] of a page (MuPDF's page frame)."""
    out = []
    for blk in page.get_text("rawdict", flags=flags)["blocks"]:
        for ln in blk.get("lines", ()):
            for sp in ln["spans"]:
                for ch in sp["chars"]:
                    out.append((ch["c"], ch["origin"][0], ch["origin"][1]))
    return out


CLIP_CHECK_TOL = 0.25   # the copy's glyph lies where the original's visible one does, within this (MuPDF's rounding)


def same_glyphs(want, got):
    """Every glyph of `want` and `got` ([(character, x, y)]) paired one to one: the same character within CLIP_CHECK_TOL
    in both directions; white space aside (a space glyph is no text poppler prints)."""
    want = [g for g in want if not g[0].isspace()]
    got = [g for g in got if not g[0].isspace()]
    if len(want) != len(got):
        return False
    free = defaultdict(list)
    for g in got:
        free[(g[0], int(g[1]))].append(g)
    for c, x, y in want:
        hit = None
        for k in (int(x), int(x) - 1, int(x) + 1):
            for i, g in enumerate(free.get((c, k), ())):
                if abs(g[1] - x) <= CLIP_CHECK_TOL and abs(g[2] - y) <= CLIP_CHECK_TOL:
                    hit = (k, i)
                    break
            if hit:
                break
        if hit is None:
            return False
        del free[(c, hit[0])][hit[1]]
    return True


CLIP_RECORD = "pdf-native clipped-text record: "   # the run's one line per PDF on clipped text
CLIP_FALLBACKS = ("clip_check_failed", "clip_filter_failed", "clip_copy_differs",
                  "clip_pages_turned_and_cropped_not_filtered")   # why a PDF, or a page of it, is read as it is


def clip_record_line(pdf_path, record):
    """The sidecar's record of a PDF's clipped text, one line, or None for a PDF with neither
    clipped text left out nor a fallback. `record` is what `visible_text_copy` filled: the pages read without their
    clipped text with the glyphs and MuPDF's words left out, and every fallback (`CLIP_FALLBACKS`) with its pages and,
    for a failure, the error. `main` writes it on stderr once the extraction has succeeded, and `docs reprocess` (Rust,
    `pdf_native_source.rs`) copies it into the run's log, where a log check compares it with the
    recorded list (`run_reprocess_102.sh gates`)."""
    if not record or not (record.get("filtered") or record.get("fallbacks")):
        return None
    return CLIP_RECORD + json.dumps({"pdf": str(pdf_path), "filtered": record["filtered"], "glyphs": record["glyphs"],
                                     "words": record["words"], "fallbacks": record["fallbacks"]}, ensure_ascii=False)


def visible_text_copy(pdf_path, folder, stats, log=None, record=None):
    """The PDF poppler reads its text from: `pdf_path` itself, or, when some page holds text outside its clip, a copy in
    `folder` with those glyphs taken out of the pages' content.

    A PDF can carry text the page does not show: MDPI's papers place pages of the authors' draft as figures (a Form
    XObject whose /BBox shows the figure only), each with the draft page's whole text ('Electronics 2022, 11, x FOR
    PEER REVIEW 9 of 20', the figure's caption, the running text). poppler reads it all and builds its lines from both
    layers, so captions and body text come twice and interleaved ('Eye Eye blink blink detection detection', Dewi 2022
    p8; Kim 2017 p16). MuPDF reads a page with and without its clip (`TEXT_CLIP`); on a page where the two differ, the
    glyphs outside the clip are found by their origins and MuPDF's content filter (the sanitize filter's text filter,
    forms followed and instanced) leaves exactly those out of the copy (the filter culls a few more outside the clip
    itself). Nothing else on the page changes: fonts, positions and every visible glyph stay, so poppler reads the page
    as it is shown. The copy is read again: each filtered page's glyphs must be the original's visible glyphs, one to one
    and in place (`same_glyphs`), else the PDF is read as it is, said on stderr and counted (Fan 2021 p8: the filter
    moved a visible '20.' 1.5 pt; its printer's slug stays). Per page `stats` and `log` ({page0: …}) count the glyphs and
    MuPDF's words left out, with how many of those words are also visible on the page (the second copy of a draft
    layer). A page turned and cropped at once is not filtered and is counted; a copy MuPDF
    cannot write leaves the text as poppler reads the PDF, said on stderr.
    `record`, a dict, takes the PDF's record for the run's log (`clip_record_line`): the pages read without
    their clipped text ("filtered", 1-based) with the glyphs and words left out, and each of the four ways to give up
    ("fallbacks": reason, pages, error)."""
    import pymupdf  # noqa: PLC0415
    mu = pymupdf.mupdf
    rec = record if record is not None else {}
    rec.update(filtered=[], glyphs=0, words=0, fallbacks=[])

    def fell_back(reason, pages=(), error=None):
        rec["fallbacks"].append({"reason": reason, "pages": list(pages)} | ({"error": error[:300]} if error else {}))

    try:
        doc = pymupdf.open(pdf_path)
    except Exception as e:  # noqa: BLE001 — the text stays as poppler reads the PDF, and says so
        stats["clip_check_failed"] += 1
        fell_back("clip_check_failed", error=f"{type(e).__name__}: {e}")
        print(f"pdf-native: clipped text: MuPDF could not open the PDF ({type(e).__name__}: {e}); the text is read as "
              f"it is", file=sys.stderr)
        return pdf_path
    # every glyph, and the glyphs inside the clip (`TEXT_CLIP`, the same bit as `TEXT_MEDIABOX_CLIP` in PyMuPDF 1.28,
    # is on in MuPDF's default flags: its own text extraction already leaves clipped text out). The default
    # TEXT_CID_FOR_UNKNOWN_UNICODE stays on here: these characters are compared and printed on stderr, never stored, and
    # a glyph without a character mapping is told from another by its number (`same_glyphs`), where U+FFFD is one for all
    flags = pymupdf.TEXTFLAGS_RAWDICT & ~pymupdf.TEXT_PRESERVE_IMAGES & ~pymupdf.TEXT_CLIP
    pages = {}   # page0 -> what was left out, and the page's visible glyphs for the check of the copy
    turned = []  # the pages with clipped text that are turned and cropped: not filtered
    at = "reading the pages"   # where a raise happens, for its record: the page being read and filtered, or a step
    try:
        for p0 in range(doc.page_count):
            at = p0 + 1
            page = doc[p0]
            words = page.get_text("words", flags=flags)
            shown = page.get_text("words", flags=flags | pymupdf.TEXT_CLIP)
            if len(words) == len(shown):
                continue
            off = page.cropbox_position
            if page.rotation and (abs(off.x) > 0.01 or abs(off.y) > 0.01):
                stats["clip_pages_turned_and_cropped_not_filtered"] += 1
                turned.append(p0 + 1)
                print(f"pdf-native: clipped text p{p0 + 1}: the page is turned and cropped; it is read as "
                      f"it is", file=sys.stderr)
                continue
            shown_glyphs = _mupdf_glyphs(page, flags | pymupdf.TEXT_CLIP)
            visible_glyphs = shown_glyphs
            seen = Counter(shown_glyphs)
            hidden = defaultdict(list)   # (x, y) rounded to 0.1 pt -> the clipped glyphs' exact origins there
            want = 0
            for g in _mupdf_glyphs(page, flags):
                if seen[g] > 0:
                    seen[g] -= 1
                else:
                    hidden[(round(g[1], 1), round(g[2], 1))].append((g[1], g[2]))
                    want += 1
            if not want:
                continue
            to_page = page.transformation_matrix
            removed = Counter()

            class Filter(mu.PdfSanitizeFilterOptions2):
                def __init__(self):
                    super().__init__()
                    self.use_virtual_text_filter()

                def text_filter(self, ctx, ucsbuf, ucslen, trm, ctm, bbox, *rest):  # noqa: ARG002 — MuPDF's callback
                    t, c = mu.FzMatrix(trm), mu.FzMatrix(ctm)
                    pt = pymupdf.Point(t.e, t.f) * pymupdf.Matrix(c.a, c.b, c.c, c.d, c.e, c.f) * to_page
                    rx, ry = round(pt.x, 1), round(pt.y, 1)
                    for kx in (rx, round(rx - 0.1, 1), round(rx + 0.1, 1)):
                        for ky in (ry, round(ry - 0.1, 1), round(ry + 0.1, 1)):
                            cell = hidden.get((kx, ky))
                            for i, (hx, hy) in enumerate(cell or ()):
                                if abs(hx - pt.x) <= CLIP_ORIGIN_TOL and abs(hy - pt.y) <= CLIP_ORIGIN_TOL:
                                    del cell[i]
                                    removed["glyphs"] += 1
                                    return 1
                    return 0

            opts = Filter()
            fo = pymupdf._make_PdfFilterOptions(recurse=1, instance_forms=1, sanitize=1, sopts=opts, no_update=0)
            mu.pdf_filter_page_contents(pymupdf._as_pdf_document(doc), pymupdf._as_pdf_page(page), fo)
            gone = Counter(w[4] for w in words) - Counter(w[4] for w in shown)
            left = Counter(w[4] for w in shown)
            pages[p0] = {"glyphs": want, "matched": removed["glyphs"], "words": sum(gone.values()),
                         "twins": sum(n for w, n in gone.items() if left[w] > 0),
                         "text": " ".join(w[4] for w in words if gone[w[4]] > 0)[:300], "visible": visible_glyphs}
        if turned:
            fell_back("clip_pages_turned_and_cropped_not_filtered", turned)
        if not pages:
            return pdf_path
        at = "writing the copy"
        out = os.path.join(folder, "visible-text.pdf")
        doc.save(out, garbage=0)
        # the separate read: the copy's every glyph, clip or none, is the original's visible glyphs, page by page (the
        # filter's own culling takes clipped glyphs the origins did not name, Guo 2018 p5); else the PDF is read as it is
        at = "reading the copy"
        bad = []
        with pymupdf.open(out) as copy:
            for p0, info in pages.items():
                if not same_glyphs(info.pop("visible"), _mupdf_glyphs(copy[p0], flags)):
                    bad.append(p0 + 1)
        if bad:
            stats["clip_copy_differs"] += len(bad)
            fell_back("clip_copy_differs", bad)
            print(f"pdf-native: clipped text: the copy's glyphs are not the visible ones on page(s) {bad}; the text is read "
                  f"as it is", file=sys.stderr)
            return pdf_path
        for p0, info in sorted(pages.items()):
            stats["clipped_pages"] += 1
            stats["clipped_glyphs"] += info["glyphs"]
            stats["clipped_words"] += info["words"]
            rec["filtered"].append(p0 + 1)
            rec["glyphs"] += info["glyphs"]
            rec["words"] += info["words"]
            if log is not None:
                log[p0] = info
            print(f"pdf-native: clipped text p{p0 + 1}: {info['glyphs']} glyph(s) left out ({info['matched']} by their "
                  f"origins, the rest culled by the filter), MuPDF's words {info['words']} ({info['twins']} of them also "
                  f"visible on the page): {info['text'][:100]!r}", file=sys.stderr)
        return out
    except Exception as e:  # noqa: BLE001 — the text stays as poppler reads the PDF, and says so
        stats["clip_filter_failed"] += 1
        where = f"p{at}" if isinstance(at, int) else at
        rec.update(filtered=[], glyphs=0, words=0)   # no page is read without its clipped text
        fell_back("clip_filter_failed", [at] if isinstance(at, int) else (), f"{where}: {type(e).__name__}: {e}")
        print(f"pdf-native: clipped text: the copy without it failed at {where} ({type(e).__name__}: {e}); the text is "
              f"read as it is", file=sys.stderr)
        return pdf_path
    finally:
        doc.close()
