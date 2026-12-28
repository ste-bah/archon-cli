"""PyMuPDF engine: the layout model's tables and the engines' dependencies."""

from __future__ import annotations

import json
import os
import sys
from importlib.util import find_spec
from collections import Counter, defaultdict

from .mupdf_chars import (
    across_gutter, attach_cell_accents, prose_column, prose_like, reference_list_grid, reference_list_piece,
)
from .tsv import find_pdftotext


# Obstacles that end a table region: an image or layout picture at least this tall and
# at least this share of the table's width, overlapping it horizontally by half its own width.
OBSTACLE_MIN_H = 40.0
OBSTACLE_MAX_WORDS = 10  # an obstacle holding this many words of page text is a background
OBSTACLE_MIN_W_SHARE = 0.4


def trim_at_obstacles(bbox, obstacles):
    """The table box cut back at the figures inside it: an obstacle that starts below the table's
    top ends the table above it; one that starts at the top and ends inside starts it below.
    Returns the new box (unchanged when nothing qualifies)."""
    x0, y0, x1, y1 = bbox
    ny0, ny1 = y0, y1
    for ox0, oy0, ox1, oy1 in obstacles:
        ow = ox1 - ox0
        if oy1 - oy0 < OBSTACLE_MIN_H or ow < OBSTACLE_MIN_W_SHARE * (x1 - x0):
            continue
        if min(x1, ox1) - max(x0, ox0) < 0.5 * ow:
            continue
        if y0 + 10 < oy0 < ny1:
            ny1 = oy0 - 1
        elif oy0 <= y0 + 10 and y0 < oy1 < y1 - 10:
            ny0 = max(ny0, oy1 + 1)
    return (x0, ny0, x1, ny1)


def keep_rows_in(bbox, grid, cells):
    """The grid rows that start inside `bbox` vertically, their cell boxes clipped to it: a row
    whose box runs on into the figure (the layout model stretches the last row down to the next
    one) keeps its words above the cut."""
    _, y0, _, y1 = bbox
    keep, clipped = [], []
    for r, row in enumerate(cells):
        boxes = [c for c in (row or []) if c]
        if boxes and min(c[1] for c in boxes) < y1 - 2 and max(c[3] for c in boxes) > y0 + 2:
            keep.append(r)
            clipped.append([(c[0], max(c[1], y0), c[2], min(c[3], y1)) if c else None for c in row])
    return [grid[r] for r in keep if r < len(grid)], clipped


def drop_column(grid, cells, k):
    return ([r[:k] + r[k + 1:] for r in grid], [(row[:k] + row[k + 1:]) if row else row for row in cells])


def text_direction(page):
    """(vertical-up chars, vertical-down chars, all chars) of a page in its displayed frame."""
    m = page.rotation_matrix
    up = down = total = 0
    for b in page.get_text("dict")["blocks"]:
        for ln in b.get("lines", []):
            dx, dy = ln["dir"]
            ddy = dx * m.b + dy * m.d  # the direction vector in the displayed frame
            n = sum(len(sp["text"]) for sp in ln["spans"])
            total += n
            if ddy < -0.9:
                up += n
            elif ddy > 0.9:
                down += n
    return up, down, total


# A page whose text runs mostly vertically in its displayed frame is a landscape table set on a
# portrait page (Stevenson 2018 p33): its tables are read in a turned copy of the page.
ROTATED_MIN_SHARE = 0.5
ROTATED_MIN_CHARS = 200
# the key under which `layout_tables` records, in its `figures` dict, the boxes of the tables whose cells hold
# paragraphs (refused by the prose guard: their words stay text), {page0: [box]}; a string beside the pages' numbers
TEXT_TABLES = "text_tables"

# ONNX Runtime threads per sidecar process. ORT's default pool spans every core in every
# process, so parallel workers thrash (22 workers on 24 cores: load average 787, 50 PDFs in 232 s;
# at 1 thread, 24 s). One process alone runs as fast at 1 thread (10 PDFs: 49.6 s, 48.4 s at the
# default), and the output is the same at any count. 0 keeps ORT's default.
ORT_THREADS_ENV = "ARCHON_PDF_NATIVE_ORT_THREADS"


class MissingDependency(RuntimeError):
    """A package or tool the engine needs is not there: exit 4, never a per-document failure."""


# What each engine needs beyond the standard library: poppler's pdftotext, then the Python modules.
ENGINES_WITH_PDFTOTEXT = ("tsv", "hybrid")
ENGINE_MODULES = {
    "tsv": (),
    "hybrid": ("pymupdf", "pymupdf.layout", "pymupdf4llm", "onnxruntime"),
    "pymupdf": ("pymupdf", "pymupdf.layout", "pymupdf4llm", "onnxruntime"),
}


def missing_dependency(engine):
    """The first dependency `engine` needs that this interpreter cannot find, with where it looked;
    None when all are there. Modules are looked up, not imported: importing pymupdf.layout builds
    the layout model's sessions, which must wait for the thread cap."""
    if engine in ENGINES_WITH_PDFTOTEXT:
        found, why = find_pdftotext()
        if not found:
            return why
    for module in ENGINE_MODULES[engine]:
        try:
            found = find_spec(module) is not None
        except (ImportError, ValueError):  # a parent package missing or broken
            found = False
        if not found:
            return f"{module} (not importable by {sys.executable})"
    return None
ORT_THREADS_DEFAULT = 1
_ort_threads_applied = None  # set once the cap is decided in this process


def cap_onnx_threads():
    """Cap every ONNX Runtime session this process builds to ARCHON_PDF_NATIVE_ORT_THREADS intra-op
    threads (default 1; 0 = ORT's default), inter-op 1, with OMP/OpenBLAS/MKL set to match; the
    session options the caller passes (pymupdf's memory arena off) are kept. `import pymupdf.layout`
    builds the layout model's sessions, so this must run before it: a process that loaded it first
    keeps them uncapped, with a warning. Returns the thread count applied (0 = none)."""
    global _ort_threads_applied
    if _ort_threads_applied is not None:
        return _ort_threads_applied
    raw = os.environ.get(ORT_THREADS_ENV, "").strip() or str(ORT_THREADS_DEFAULT)
    if not raw.isdigit():
        raise ValueError(f"{ORT_THREADS_ENV} must be a whole number of threads (0 = ONNX Runtime's "
                         f"default), not {raw!r}")
    n = int(raw)
    if n and "pymupdf.layout" in sys.modules:
        print(f"pdf-native: pymupdf.layout was loaded before the thread cap; its sessions keep ONNX "
              f"Runtime's default threads ({ORT_THREADS_ENV}={n} not applied)", file=sys.stderr)
        n = 0
    elif n:
        for var in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):
            os.environ[var] = str(n)  # before onnxruntime loads numpy
        import onnxruntime as ort  # noqa: PLC0415
        init = ort.InferenceSession.__init__

        def capped(self, path_or_bytes, sess_options=None, providers=None, provider_options=None, **kw):
            so = sess_options if sess_options is not None else ort.SessionOptions()
            so.intra_op_num_threads = n
            so.inter_op_num_threads = 1
            init(self, path_or_bytes, sess_options=so, providers=providers, provider_options=provider_options, **kw)

        ort.InferenceSession.__init__ = capped
    _ort_threads_applied = n
    return n


def _layout_entries(pymupdf4llm, doc_to_read):
    """{page0: [(bbox, grid, cells)]} and {page0: [picture boxes]} from pymupdf4llm's layout JSON of
    `doc_to_read` (which pymupdf4llm de-rotates in place), plus the count of boxes without a grid."""
    layout = json.loads(pymupdf4llm.to_json(doc_to_read, use_ocr=False))
    entries, pictures, no_grid = defaultdict(list), defaultdict(list), 0
    for pg in layout.get("pages", []):
        p0 = pg["page_number"] - 1
        for b in pg.get("boxes", []):
            if b.get("boxclass") == "picture":
                pictures[p0].append((b["x0"], b["y0"], b["x1"], b["y1"]))
            if b.get("boxclass") != "table":
                continue
            t = b.get("table") or {}
            grid = [["" if c is None else attach_cell_accents(" ".join(str(c).split())) for c in row]
                    for row in (t.get("extract") or [])]
            if len(grid) >= 2 and any(any(c for c in row) for row in grid):
                bbox = t.get("bbox") or [b["x0"], b["y0"], b["x1"], b["y1"]]
                entries[p0].append((tuple(float(v) for v in bbox), grid, t.get("cells")))
            else:
                no_grid += 1
    return entries, pictures, no_grid


WARNING = "pdf-native warning: "   # a line that archon copies from the stderr of a run that went well


def _is_no_character(error):
    """Whether `error` says that a number is no character. `chr`, which PyMuPDF calls, has no class of its own for it:
    it raises a plain ValueError, as other faults do, so that one is told by its words."""
    return isinstance(error, UnicodeError) or (isinstance(error, ValueError) and str(error).startswith("chr() arg "))


def _read_entries(pymupdf4llm, doc_to_read, pdf_path, pages=None):
    """`_layout_entries`, also when PyMuPDF cannot give the characters of a page of `pdf_path`: it raises SystemError from
    the error for a character it cannot encode (1.28.2: the ornate parentheses U+FD3E and U+FD3F), and pymupdf4llm has
    no second try as `text_blocks` has. Then each page is read by itself, and only such a page is left out, with a
    warning that names it. `pages`: the numbers in the PDF, from 0, of the pages of `doc_to_read`, when these are only
    some of them. None when no page is left. Any other exception is an error."""
    try:
        return _layout_entries(pymupdf4llm, doc_to_read)
    except SystemError as e:
        if not _is_no_character(e.__cause__):
            raise
        cause = e.__cause__
    if len(doc_to_read) == 1:
        what = f"page {pages[0] + 1} of {pdf_path}" if pages else pdf_path
        print(f"{WARNING}{what}: read without layout tables, because PyMuPDF cannot encode a character there "
              f"({cause})", file=sys.stderr)
        return None
    import pymupdf  # noqa: PLC0415
    entries, pictures, no_grid, kept = defaultdict(list), defaultdict(list), 0, 0
    for p0 in range(len(doc_to_read)):
        with pymupdf.open() as one:
            one.insert_pdf(doc_to_read, from_page=p0, to_page=p0)
            read = _read_entries(pymupdf4llm, one, pdf_path, [pages[p0] if pages else p0])
        if read:
            kept += 1
            no_grid += read[2]
            for of_all, of_one in ((entries, read[0]), (pictures, read[1])):
                if of_one.get(0):
                    of_all[p0] = of_one[0]
    return (entries, pictures, no_grid) if kept else None


def _map_rect(r, m):
    """A rectangle through a 90°-multiple matrix, as (x0, y0, x1, y1)."""
    import pymupdf  # noqa: PLC0415
    q = pymupdf.Rect(r) * m
    return (q.x0, q.y0, q.x1, q.y1)


def layout_tables(pdf_path, figures=None):
    """PyMuPDF Layout table regions of a document: {page0: [(bbox, fallback_grid, cells, turn)]} in
    the displayed frame (pymupdf4llm de-rotates the pages of the private Document it is given). OCR
    is off. `fallback_grid` is pymupdf4llm's own cell text (accent- and ligature-repaired);
    `cells` is its cell-box matrix; `turn` is None, or for a table read in a turned copy of its
    page (rotated content) the matrix from the displayed frame into the turned frame, in
    which cell words are ordered.

    Guards and repairs, each counted on stderr:
      - prose guard (plus definition lists): the region's words stay prose;
      - figures: an image placement or a layout picture inside the region ends it, and
        rows past the cut are dropped;
      - prose column: an edge column of running text is cut off, and the freed area is
        searched for a ruled table (`find_tables(strategy="lines")`);
      - rotated content: a page whose text runs vertically is read again turned upright.
    A page whose characters the layout pass cannot read has no tables here (`_read_entries`): its
    words stay prose.
    `figures`, a dict, takes every page's figure boxes in the displayed frame: the layout model's pictures and
    the page's image placements, and under TEXT_TABLES the boxes of the tables refused as paragraph cells.
    Missing packages raise MissingDependency (the sidecar's exit 4)."""
    import contextlib  # noqa: PLC0415

    try:
        with contextlib.redirect_stdout(sys.stderr):
            cap_onnx_threads()  # before pymupdf.layout builds its sessions
            import pymupdf  # noqa: PLC0415
            import pymupdf.layout  # noqa: F401, PLC0415 — activates Page.get_layout()
            import pymupdf4llm  # noqa: PLC0415
    except ImportError as e:
        raise MissingDependency(
            f"this engine needs pymupdf-layout and pymupdf4llm ({e}); point the policy's "
            "pdf_native_python at an interpreter that has them"
        ) from e
    stats = Counter()
    tables = defaultdict(list)
    with contextlib.redirect_stdout(sys.stderr):
        tdoc = pymupdf.open(pdf_path)
        try:
            read = _read_entries(pymupdf4llm, tdoc, pdf_path)
        finally:
            tdoc.close()
        entries, pictures, no_grid = read or ({}, {}, 0)
        stats["no_grid"] += no_grid
        doc = pymupdf.open(pdf_path)  # untouched: images, text direction, find_tables
        try:
            # rotated content: read those pages again in a turned copy
            turned = {}
            for p0, page in enumerate(doc if read else ()):
                up, down, total = text_direction(page)
                if total >= ROTATED_MIN_CHARS and max(up, down) >= ROTATED_MIN_SHARE * total:
                    turned[p0] = 90 if up >= down else 270
            turns = {}
            if turned:
                rdoc = pymupdf.open()
                order = sorted(turned)
                for p0 in order:
                    rdoc.insert_pdf(doc, from_page=p0, to_page=p0)
                for i, p0 in enumerate(order):
                    rpage = rdoc[i]
                    rpage.set_rotation((doc[p0].rotation + turned[p0]) % 360)
                    # turned display frame → unrotated → this page's displayed frame, and back
                    to_page = rpage.derotation_matrix * doc[p0].rotation_matrix
                    turns[p0] = (to_page, ~to_page)
                r_entries, r_pictures, r_no_grid = _read_entries(pymupdf4llm, rdoc, pdf_path, order) or ({}, None, 0)
                rdoc.close()
                stats["no_grid"] += r_no_grid
                for i, p0 in enumerate(order):
                    to_page, _ = turns[p0]
                    entries[p0] = [(_map_rect(bb, to_page), grid,
                                    [[_map_rect(c, to_page) if c else None for c in (row or [])] for row in (cells or [])] or None)
                                   for bb, grid, cells in r_entries.get(i, [])]
                    if r_pictures is not None:
                        pictures[p0] = [_map_rect(bb, to_page) for bb in r_pictures.get(i, [])]
                        stats["pages_turned"] += 1
            if figures is not None:
                for p0, page in enumerate(doc):
                    rm = page.rotation_matrix
                    figures[p0] = [list(b) for b in pictures.get(p0, [])] + [
                        list(_map_rect(i["bbox"], rm)) for i in page.get_image_info()]
            for p0, page_entries in entries.items():
                page = doc[p0]
                rm = page.rotation_matrix
                obstacles = [_map_rect(i["bbox"], rm) for i in page.get_image_info()] + pictures.get(p0, [])
                # an image with text on it is a background or shading behind the table, not a figure
                # (Roberts 2016 p7: 370 words on the image; Suryadarma's confusion matrices: none)
                page_words = [_map_rect(w[:4], rm) for w in page.get_text("words")]
                obstacles = [o for o in obstacles
                             if sum(1 for w in page_words if o[0] <= (w[0] + w[2]) / 2 <= o[2] and o[1] <= (w[1] + w[3]) / 2 <= o[3])
                             < OBSTACLE_MAX_WORDS]
                queue = list(page_entries)
                # a page holding a reference list read as a table: its other pieces of the list are text too
                ref_page = any(reference_list_grid(grid) for _bbox, grid, _cells in page_entries)
                while queue:
                    bbox, grid, cells = queue.pop(0)
                    why = prose_like(grid) or ("reference-list-piece" if ref_page and reference_list_piece(grid) else None)
                    if why:
                        stats[f"prose:{why}"] += 1
                        if why == "paragraph-cells" and figures is not None:
                            # a table whose cells hold paragraphs (a Cochrane review's characteristics of studies):
                            # its words stay text, and the pipeline marks them as the table's
                            figures.setdefault(TEXT_TABLES, {}).setdefault(p0, []).append(list(bbox))
                        continue  # its words stay prose
                    if cells:
                        cut = trim_at_obstacles(bbox, obstacles)
                        if cut != bbox:
                            stats["trimmed_at_figure"] += 1
                            grid, cells = keep_rows_in(cut, grid, cells)
                            bbox = cut
                            if len(grid) < 2:
                                stats["dropped_after_trim"] += 1
                                continue
                        k = prose_column(grid)
                        if k is not None:
                            xs = [row[k] for row in cells if row and k < len(row) and row[k]]
                            rest = [c for row in cells for j, c in enumerate(row or []) if c and j != k]
                            if xs and rest and across_gutter(xs, rest, page.rect.width):
                                stats["prose_column_cut"] += 1
                                if k == 0:
                                    split = max(c[2] for c in xs)
                                    freed, bbox = (bbox[0], bbox[1], split, bbox[3]), (split + 1, bbox[1], bbox[2], bbox[3])
                                else:
                                    split = min(c[0] for c in xs)
                                    freed, bbox = (split, bbox[1], bbox[2], bbox[3]), (bbox[0], bbox[1], split - 1, bbox[3])
                                grid, cells = drop_column(grid, cells, k)
                                queue.insert(0, (bbox, grid, cells))  # the rest is checked again
                                for found in _ruled_tables(page, freed, rm):
                                    stats["ruled_table_in_freed_area"] += 1
                                    queue.append(found)
                                continue
                    tables[p0].append((bbox, grid, cells, turns[p0][1] if p0 in turns else None))
        finally:
            doc.close()
    if stats:
        print(f"pdf-native: layout tables: {dict(sorted(stats.items()))}", file=sys.stderr)
    return tables


def _ruled_tables(page, freed, rm):
    """Tables drawn with rules inside `freed` (displayed frame), from PyMuPDF's rule-based finder,
    as layout entries in the displayed frame."""
    import pymupdf  # noqa: PLC0415
    clip = pymupdf.Rect(freed) * ~rm
    out = []
    try:
        found = page.find_tables(clip=clip, strategy="lines").tables
    except Exception:  # noqa: BLE001 — the finder is a repair; its failure keeps the words prose
        return out
    for t in found:
        grid = [["" if c is None else attach_cell_accents(" ".join(str(c).split())) for c in row] for row in t.extract()]
        if len(grid) < 2 or max((len(r) for r in grid), default=0) < 2:
            continue
        cells = [[_map_rect(c, rm) if c else None for c in row.cells] for row in t.rows]
        out.append((_map_rect(t.bbox, rm), grid, cells))
    return out
