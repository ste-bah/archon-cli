"""Archon Marker core, as a package: the shared "PDF path (+ optional page range) → normalized
block-tree dict" conversion both transports call through `scripts/archon_marker_core.py`.

One module per part, in the order a conversion uses them:

- text_patches: Marker's prose keeps the PDF's characters (surrogate pairs, quotes, page re-reads)
- equation_boxes: equation boxes trimmed of prose; the fonts and glyph slants they are read with
- latex_style: LaTeX set in the PDF's style
- brackets: brackets the paper leaves open
- display_rows, display_layout: equation numbers as \\tag, rows as the paper sets them, the html
- equation_patches: Marker's equation processor patched to use all of the above
- convert: `resolve_device` and `run_marker`, what the sidecar and the server import

Imports nothing at load time beyond the standard library; Marker and torch are imported by `convert`
and the patches when a conversion runs.
"""
