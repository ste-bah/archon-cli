"""PDF path (+ optional page range) to the normalized block-tree dict: what both transports call."""

import os

from .text_patches import apply_text_patches, count_page_rereads, PATCH_STATS
from .equation_boxes import EQUATIONS
from .equation_patches import apply_equation_patches


def resolve_device(explicit: str | None) -> str:
    """cuda → mps → cpu. An explicit device / `TORCH_DEVICE` overrides auto-detection."""
    chosen = explicit or os.environ.get("TORCH_DEVICE")
    if chosen and chosen != "auto":
        return chosen
    try:
        import torch  # noqa: WPS433 (local import: keep torch-free callers torch-free)

        if torch.cuda.is_available():
            return "cuda"
        if getattr(torch.backends, "mps", None) is not None and torch.backends.mps.is_available():
            return "mps"
    except Exception:  # torch absent or broken → CPU is always valid
        pass
    return "cpu"


def run_marker(
    pdf_path: str,
    device: str,
    page_range: "list[int] | None" = None,
    artifact_dict: "dict | None" = None,
) -> dict:
    """Run Marker with its JSON renderer and return the block tree as a dict.

    Marker's JSON renderer already emits `{block_type, id, html, bbox/polygon, children}`,
    which is exactly the Rust parser's contract. `TORCH_DEVICE` is set before importing
    Marker so its models load on the resolved device.

    `page_range` (0-indexed original-PDF page numbers) restricts the run to those pages; Marker
    keeps ABSOLUTE page ids (`/page/N/`), so a caller can process a big PDF in page-range chunks
    that each fit VRAM and concatenate the block streams without re-offsetting. `None` = whole doc.

    `artifact_dict` lets a persistent caller (the HTTP server) pass pre-loaded surya models so
    they are loaded ONCE per process instead of once per document; `None` (the subprocess
    sidecar's case) loads them fresh. The conversion itself is identical either way.

    [CONFIRM on the Mac] against the installed Marker version: the converter/renderer import
    paths and whether boxes come back as `bbox` (used here) or `polygon` (map to a bbox).
    """
    os.environ["TORCH_DEVICE"] = device
    import json

    from marker.converters.pdf import PdfConverter
    from marker.models import create_model_dict

    apply_text_patches()  # curly quotes and characters above U+FFFF survive
    apply_equation_patches()  # equation boxes trimmed of prose, LaTeX set in the PDF's style
    EQUATIONS.clear()
    if artifact_dict is None:
        artifact_dict = create_model_dict()
    config = {"page_range": page_range} if page_range is not None else {}
    # ARCHON_MARKER_PAGE_OCR=off: every page keeps pdftext's text, none is re-read by the recognition
    # model. Marker re-reads a page whose provider lines fail its checks (overlapping lines, layout
    # coverage, its OCR-error classifier), and the model's text has straight quotes and no characters
    # above U+FFFF: 8 of Zhang 2019's 14 pages on pdfium 6462 (a head-to-head run had it off).
    if os.environ.get("ARCHON_MARKER_PAGE_OCR", "on") == "off":
        config["disable_ocr"] = True
        count_page_rereads()
    PATCH_STATS["reread_pages"] = []
    converter = PdfConverter(
        artifact_dict=artifact_dict,
        config=config,
        renderer="marker.renderers.json.JSONRenderer",
    )
    rendered = converter(pdf_path)
    if config.get("disable_ocr"):
        import sys  # noqa: PLC0415
        from collections import Counter  # noqa: PLC0415

        rr = PATCH_STATS["reread_pages"]
        print(f"archon-marker: page OCR off; pages Marker would have re-read: {len(rr)} "
              f"{dict(Counter(r for _p, r in rr))} {[p for p, _r in rr]}", file=sys.stderr)
    # `rendered` is a pydantic model with `.children`; round-trip via JSON for a plain dict.
    if hasattr(rendered, "model_dump"):
        return rendered.model_dump(mode="json")
    if hasattr(rendered, "dict"):
        return rendered.dict()
    return json.loads(rendered.json())
