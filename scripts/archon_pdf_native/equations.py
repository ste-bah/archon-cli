"""Display equations: route B merges Marker's equations into the native tree."""

from __future__ import annotations

import html as html_mod
import json
import sys

from .model import RawBlock
from .common import _block_from_lines
from .blocks import classify


EQ_SHARE = 0.5      # a native line goes to the equation box holding at least half of its area
EQ_PARTIAL = 0.1    # a line this much inside a box, and given to none, is kept and listed
EQ_KEEP_KINDS = ("Footnote", "FrontMatter", "Abstract")  # a piece of such a block keeps its kind; others are re-classified


def load_equations(pdf_path):
    """The equation pass's record for this PDF (written by the corpus's equation pass), read from
    ARCHON_EQUATIONS_DIR/<sha256 of the PDF>.json; None when the variable is unset (no merge). A PDF
    without a record, or whose pass failed, gets no equations and says so on stderr: the sidecar never
    fails over it, since a failure sends the document to the flat-text fallback."""
    import hashlib  # noqa: PLC0415
    import os  # noqa: PLC0415
    d = os.environ.get("ARCHON_EQUATIONS_DIR")
    if not d:
        return None
    h = hashlib.sha256()
    with open(pdf_path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    sha = h.hexdigest()
    path = os.path.join(d, f"{sha}.json")
    if not os.path.exists(path):
        print(f"pdf-native: equations: no record {sha[:16]} in {d} — no equations merged", file=sys.stderr)
        return {"sha256": sha, "dir": d, "missing": True, "equations": []}
    with open(path, encoding="utf-8") as f:
        rec = json.load(f)
    rec["dir"] = d
    if rec.get("error"):
        print(f"pdf-native: equations: the pass failed for {sha[:16]} ({rec['error'][:120]}) — no equations merged",
              file=sys.stderr)
        rec["equations"] = []
    rec["frames"] = page_frames(pdf_path, {e["page"] for e in rec.get("equations", [])})
    return rec


def page_frames(pdf_path, pages):
    """{page (1-based): (crop width, crop height, dx, dy)} for the pages whose CropBox does not start at the MediaBox's
    top-left. The equation pass (pdfium) measures a page in its CropBox, poppler in its MediaBox: a box of
    the pass lies at (x + dx, y + dy) in poppler's frame, dx = CropBox x0 − MediaBox x0 and dy = MediaBox y1 −
    CropBox y1 (MuPDF's `cropbox_position`: x0 itself, y counted from the MediaBox's top). North 2019: (8.5, 8.5);
    Sugano 2008 (a CropBox larger than its MediaBox): (−82.5, −92); Kim 2018: (8.5, 8.5); Kable 2017: (0, 9). A turned
    page is left out (its frame turns too), and so is everything when MuPDF cannot read the
    file, which leaves those pages' equations unmerged, as before, and listed."""
    out = {}
    try:
        import pymupdf  # noqa: PLC0415
        with pymupdf.open(pdf_path) as doc:
            for pg in sorted(pages):
                if not 1 <= pg <= doc.page_count:
                    continue
                page = doc[pg - 1]
                pos, media, crop = page.cropbox_position, page.mediabox, page.cropbox
                dx, dy = pos.x - media.x0, pos.y
                if page.rotation or (abs(dx) <= 0.01 and abs(dy) <= 0.01):
                    continue
                out[pg] = (crop.width, crop.height, dx, dy)
    except Exception as e:  # noqa: BLE001 — the pages keep their equations unmerged, and say so
        print(f"pdf-native: equations: page frames unread ({type(e).__name__}: {e}) — a page whose CropBox differs "
              f"from its MediaBox merges nothing", file=sys.stderr)
    return out


def _area_in(box, rect):
    """Share of `box`'s area inside `rect` (both [x0, y0, x1, y1])."""
    w = max(0.0, min(box[2], rect[2]) - max(box[0], rect[0]))
    h = max(0.0, min(box[3], rect[3]) - max(box[1], rect[1]))
    return w * h / max((box[2] - box[0]) * (box[3] - box[1]), 0.01)


def equation_block(p0, e):
    b = RawBlock(p0)
    b.x0, b.y0, b.x1, b.y1 = e["box"]
    b.kind = "Equation"
    b.html = '<math display="block">' + html_mod.escape(e["latex"], quote=False) + "</math>"
    b.lines = [(0, ["[equation]"])]
    return b


def _shift_box(box, dx, dy):
    return [box[0] + dx, box[1] + dy, box[2] + dx, box[3] + dy]


def merge_equations(page_blocks, p0, eqs, body_size, stats, log, page_size=None, rec_size=None, frame=None):
    """One page's native blocks with its display equations merged in (route B).

    Each native line goes to the equation box that holds at least EQ_SHARE of its area (the largest
    share when two boxes overlap, as stacked equations do; EQ_PARTIAL for a line of symbols only, such
    as the top of a matrix bracket) and is replaced by that equation; a line the equation pass cut away
    as prose is never replaced. A block that loses lines keeps its other lines
    in their order, cut into pieces only where a line lies below the middle of an equation's box, in its column;
    the equation follows the piece before that line (or ends the block). The pieces keep their lines'
    words byte-exact and are re-classified (a Footnote or FrontMatter piece keeps its kind). Every other block is left
    as it is, in its place. An equation over no native line is inserted before the first block that
    starts below its top and overlaps it horizontally. Not merged (the native lines stay): LaTeX
    pdflatex cannot draw, prose left in the LaTeX, a box half or more on a native table, a page whose
    size differs from the pass's. Everything is counted in `stats` and listed in `log`. `frame` (`page_frames`): the
    page's CropBox (width, height) and its offset in the MediaBox; the pass's boxes are moved into poppler's frame
    by it when the pass measured the CropBox (North 2019, Sugano 2008, Kim 2018; Kable 2017, the same
    size, sat 9 pt off)."""
    if not eqs:
        return page_blocks
    accepted = []
    tables = [b.bbox for b in page_blocks if b.kind == "Table"]
    if frame and rec_size and abs(frame[0] - rec_size[0]) <= 1.0 and abs(frame[1] - rec_size[1]) <= 1.0:
        dx, dy = frame[2], frame[3]
        eqs = [dict(e, box=_shift_box(e["box"], dx, dy), pass_box=e["box"],
                    cut=[dict(c, bbox=_shift_box(c["bbox"], dx, dy)) for c in e.get("cut") or []]) for e in eqs]
        stats["equations_moved_into_poppler_frame"] += len(eqs)
        rec_size = page_size   # the boxes are poppler's now
    frame_off = (page_size and rec_size and
                 (abs(page_size[0] - rec_size[0]) > 1.0 or abs(page_size[1] - rec_size[1]) > 1.0))
    for e in eqs:
        reason = ("page size differs from the equation pass's" if frame_off else
                  f"not drawable: {e.get('pdflatex_error')}" if not e.get("valid") else
                  "prose in the LaTeX" if e.get("prose") else
                  "on a native table" if any(_area_in(e["box"], t) >= 0.5 for t in tables) else None)
        if reason:
            stats["equations_not_merged"] += 1
            log.append({"page": p0 + 1, "box": e["box"], "status": "not merged", "reason": reason, "latex": e["latex"][:200]})
        else:
            accepted.append(e)
    if not accepted:
        return page_blocks
    # the prose lines the pass cut from a box's top or bottom; a line it only saw beside the equation
    # (Sala 2019 sets its maths in the body font) is inside the box and part of the equation, and a line
    # it cut because a neighbouring equation holds it is that equation's to take
    guards = [c["bbox"] for e in accepted for c in e.get("cut") or []
              if c.get("side") in ("top", "bottom") and c.get("kind", "prose") == "prose"]
    assign, partial = {}, []
    for bi, b in enumerate(page_blocks):
        if b.kind in ("Table", "Equation"):
            continue
        for li, (_k, words, box, _s) in enumerate(b.line_geoms()):
            shares = [_area_in(box, e["box"]) for e in accepted]
            best = max(range(len(accepted)), key=lambda k: shares[k])
            cx, cy = (box[0] + box[2]) / 2, (box[1] + box[3]) / 2
            guarded = any(g[0] <= cx <= g[2] and g[1] <= cy <= g[3] for g in guards)
            # a line of symbols only (the top of a matrix bracket, '⎤ ⎡') is part of the equation it touches
            symbolic = not any(ch.isalnum() for w in words for ch in w)
            if shares[best] >= (EQ_PARTIAL if symbolic else EQ_SHARE) and not guarded:
                assign[(bi, li)] = best
            elif shares[best] >= EQ_PARTIAL:
                partial.append((bi, li))
                stats["equation_lines_partly_covered_kept"] += 1
                log.append({"page": p0 + 1, "status": "line kept", "reason": "prose line cut from the box" if guarded else
                            f"{shares[best]:.2f} inside the box", "text": " ".join(words)[:120], "equation_box": accepted[best]["box"]})
    out, placed, pieces = [], set(), []
    for bi, b in enumerate(page_blocks):
        geoms = b.line_geoms() if b.kind not in ("Table", "Equation") else []
        tags = [assign.get((bi, li)) for li in range(len(geoms))]
        if not any(t is not None for t in tags):
            out.append(b)
            continue
        # the block's other lines, in their order, are cut into pieces only where a line lies below the
        # middle of an equation's box, in that equation's column; a line beside it (poppler mixes Sala 2019 p5's columns in
        # one block) stays with the text before it, so 'prop-' / 'er cognitive…' is not cut in two
        kept, cur, pending = [], [], []

        def flush():
            if cur:
                nb = _block_from_lines(b.page, list(cur))
                nb.kind = b.kind if b.kind in EQ_KEEP_KINDS else None
                out.append(nb)
                kept.append(nb)
                pieces.append(nb)
                cur.clear()
            for t in pending:
                out.append(equation_block(p0, accepted[t]))
                placed.add(t)
            pending.clear()

        for tag, g in zip(tags, geoms):
            if tag is not None:
                if tag not in placed and tag not in pending:
                    pending.append(tag)
                continue
            box = g[2]
            below = any(min(box[2], accepted[t]["box"][2]) > max(box[0], accepted[t]["box"][0])
                        and (box[1] + box[3]) / 2 > (accepted[t]["box"][1] + accepted[t]["box"][3]) / 2 for t in pending)
            if below:
                flush()
            cur.append(g)
        flush()
        stats["blocks_holding_equation_lines"] += 1
        stats["equation_lines_replaced"] += sum(t is not None for t in tags)
        log.append({"page": p0 + 1, "status": "block split" if kept else "block replaced", "kind": b.kind,
                    "text": b.text(), "kept": [k.text() for k in kept], "kept_ids": [id(k) for k in kept]})
    classify([p for p in pieces if p.kind is None], body_size)
    kinds = {id(p): p.kind for p in pieces}
    for entry in log:
        if "kept_ids" in entry:
            entry["kept_kinds"] = [kinds.get(i) for i in entry.pop("kept_ids")]
    for k, e in enumerate(accepted):
        if k in placed:
            stats["equations_merged"] += 1
            log.append({"page": p0 + 1, "box": e["box"], "status": "merged", "latex": e["latex"][:200]})
            continue
        eb = equation_block(p0, e)
        at = next((i for i, b in enumerate(out) if b.y0 >= eb.y0 and min(b.x1, eb.x1) > max(b.x0, eb.x0)), len(out))
        out.insert(at, eb)
        stats["equations_inserted_over_no_native_line"] += 1
        log.append({"page": p0 + 1, "box": e["box"], "status": "inserted, no native line under it", "latex": e["latex"][:200]})
    return out


def write_equation_log(rec, stats, log):
    """The merge's listing for this PDF, beside the pass's record: ARCHON_EQUATIONS_DIR/merged/<sha256>.json."""
    import os  # noqa: PLC0415
    d = os.path.join(rec["dir"], "merged")
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, f"{rec['sha256']}.json"), "w", encoding="utf-8") as f:
        json.dump({"sha256": rec["sha256"], "pdf": rec.get("pdf"), "recipe": rec.get("recipe"), "missing": rec.get("missing", False),
                   "stats": dict(stats), "log": log}, f, ensure_ascii=False, indent=1)
