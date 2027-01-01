"""Native-coordinate block extraction for born-digital PDFs.

Reads the PDF's own glyph positions (no OCR, no GPU) and emits the SAME nested
block-tree JSON the Marker sidecar prints, so the Rust side parses it with the
existing `archon_ingest_ext::marker::parse_marker_str` — no new Rust parser.

Engines (all emit the same JSON shape):
  - tsv:     the default. `pdftotext -tsv` (poppler) — word rows grouped into paragraph
    blocks by (page_num, par_num, block_num); heuristic classification. Needs poppler
    and the standard library.
  - hybrid:  poppler's text, as tsv, with the tables, cell boxes, figures and font sizes
    of PyMuPDF and its Layout model. Needs the packages of scripts/pdf-native-requirements.txt.
  - pymupdf: MuPDF block/span extraction — real font sizes for header
    classification, correct ligatures; tables from the PyMuPDF Layout model through
    pymupdf4llm (no OCR); pages de-rotated so boxes are in the displayed frame. Needs
    the same packages.

Shared post-processing (all engines):
  - de-hyphenation across line breaks (trailing '-' + lowercase continuation)
  - running-head strip: same normalized text in the top/bottom band on >= 3
    pages is dropped there; outside the band only what also keeps its place from
    page to page goes (postprocess.strip_running_heads). Bare page numbers are KEPT as standalone blocks — the
    Rust side's locator extraction (layout::extract_locators) strips them from
    the body and stores them as PageNumber locators, same as the Marker path.
  - conservative 2-column reordering: applied only when the page has a
    high-confidence gutter (>= 3 blocks fully on each side, few spanners) AND
    the geometric order disagrees with the extractor's order. Poppler's own
    reading order is usually right; agreement is a no-op.
  - table detection (tsv engine only; the others use the layout model): a grid of
    short blocks with >= 3 aligned rows and >= 2 aligned columns becomes one
    `<table>` block. The Rust `is_real_table` gate rejects false positives.

Block font sizes and figure placements (hybrid and pymupdf engines; docs/ingestion/native-extraction.md):
every leaf block carries `font_size` (the character-weighted median size of MuPDF's text lines centred in
its box, null when none has a readable size) and `size_lines`; the root carries `native_extras` with every
image placement of the PDF. The ingest writes both in the same run as the chunks, so neither needs a second
PyMuPDF pass. The tsv engine opens no PyMuPDF and writes neither.

Usage:
  archon_pdf_native_sidecar.py <pdf> [--engine auto|hybrid|tsv|pymupdf] [--output F]
  archon_pdf_native_sidecar.py --selftest [--output F]

Exit codes: 0 ok; 2 usage; 3 this document's extraction failed (the caller falls back to flat
text, flagged); 4 a required dependency is missing (pdftotext, or for the hybrid and pymupdf
engines PyMuPDF, pymupdf-layout, pymupdf4llm or onnxruntime): it would fail every document, so
the caller stops the ingest and names the install step.
"""

from __future__ import annotations

import argparse
import json
import sys

from .tsv import extract_tsv
from .clipped_text import clip_record_line
from .mupdf_layout import missing_dependency, MissingDependency
from .engines import extract_hybrid, extract_pymupdf
from .note_signs import page_font_lines, page_font_styles, pdf_outline
from .equations import load_equations
from .output import run_pipeline
from .selftest import selftest
from .native_extras import attach_native_extras


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("pdf", nargs="?", help="path to a born-digital PDF")
    ap.add_argument("--engine", choices=["auto", "tsv", "pymupdf", "hybrid"], default="auto")
    ap.add_argument("--output", help="write JSON here instead of stdout")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--device", help=argparse.SUPPRESS)  # marker-sidecar arg parity; ignored
    args = ap.parse_args()

    if args.selftest:
        tree = selftest()
        if tree is None:
            return 1
    else:
        if not args.pdf:
            ap.error("pdf path required unless --selftest")
        engine = args.engine
        if engine == "auto":
            # tsv is the default: it needs poppler and the standard library, nothing that
            # archon does not ship. archon always passes --engine (the policy's
            # pdf_native_engine, tsv when unset), so this only decides a run started by
            # hand. hybrid reads the same text of poppler, so the words match the flat
            # pdftotext text the citation matching relies on, and adds PyMuPDF Layout's
            # table and cell boxes; pymupdf reads MuPDF's text, which renders combining
            # diacritics differently: pathē -> "path¯e". Both are run when they are asked
            # for, and a package they miss is an error, never a switch to tsv.
            engine = "tsv"
        missing = missing_dependency(engine)
        if missing:
            print(f"pdf-native: missing dependency: {missing}", file=sys.stderr)
            return 4
        clip = {}   # the hybrid engine's record of clipped text
        try:
            if engine == "pymupdf":
                page_dims, blocks = extract_pymupdf(args.pdf)
            elif engine == "hybrid":
                figures = {}
                page_dims, blocks = extract_hybrid(args.pdf, figures, clip)
            else:
                page_dims, blocks = extract_tsv(args.pdf)
            # footnotes are found by font size; the tsv engine keeps to word heights
            font_lines = page_font_lines(args.pdf) if engine in ("hybrid", "pymupdf") else None
            # route B: the equation pass's record, when ARCHON_EQUATIONS_DIR is set
            equations = load_equations(args.pdf)
            # section headings: the PDF's outline and MuPDF's font styles
            font_styles = page_font_styles(args.pdf) if engine in ("hybrid", "pymupdf") else None
            outline = pdf_outline(args.pdf) if engine in ("hybrid", "pymupdf") else None
            tree = run_pipeline(page_dims, blocks, engine, font_lines, equations, font_styles, outline,
                                figures if engine == "hybrid" else None)
            # block font sizes and figure placements, written with the chunks (the tsv engine has no PyMuPDF)
            if engine in ("hybrid", "pymupdf"):
                attach_native_extras(tree, args.pdf)
        except MissingDependency as e:
            print(f"pdf-native: missing dependency: {e}", file=sys.stderr)
            return 4
        except Exception as e:  # noqa: BLE001 — any other failure → exit 3, caller falls back
            print(f"pdf-native: extraction failed ({engine}): {e}", file=sys.stderr)
            return 3
        print(f"pdf-native: engine={engine}", file=sys.stderr)
        # one line for a PDF with clipped text left out or a fallback, written only on success (the text it
        # describes is the text written below); Rust copies it into the run's log
        line = clip_record_line(args.pdf, clip)
        if line:
            print(line, file=sys.stderr)

    out = json.dumps(tree, ensure_ascii=False)
    if args.output:
        with open(args.output, "w", encoding="utf-8") as f:
            f.write(out)
    else:
        print(out)
    return 0
