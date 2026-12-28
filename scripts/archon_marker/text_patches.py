"""Text-fidelity patches: Marker's prose keeps the PDF's characters."""


# Counted in this process; pdftext's forked page workers count in their own copies.
PATCH_STATS = {"surrogate_pairs_joined": 0, "lone_surrogates_dropped": 0}
_PATCHED = False


def _high(ch):
    return len(ch) == 1 and 0xD800 <= ord(ch) <= 0xDBFF


def _low(ch):
    return len(ch) == 1 and 0xDC00 <= ord(ch) <= 0xDFFF


def join_surrogates(chars, stats=None):
    """pdftext's character stream for one page with each high+low UTF-16 surrogate pair joined
    into one character. pdfium gives a character above U+FFFF as two indices, pdftext
    reads one code unit per index (`pdftext/pdf/chars.py`: `chr(FPDFText_GetUnicode(...))`), and
    its category-C filter (`postprocessing.py`) later deletes both halves: 'The same 𝜌 was used'
    became 'The same  was used'. The joined character keeps the first half's font and index and
    takes both halves' box. This runs on the stream, before spans are built, so a pair that span
    building would split still joins. A surrogate without its partner (a high one at the end of a
    page) is dropped and counted; the stream is one page, so nothing joins across pages."""
    stats = PATCH_STATS if stats is None else stats
    out, i = [], 0
    while i < len(chars):
        c = chars[i]
        if _high(c["char"]) and i + 1 < len(chars) and _low(chars[i + 1]["char"]):
            lo = chars[i + 1]
            cp = 0x10000 + ((ord(c["char"]) - 0xD800) << 10) + (ord(lo["char"]) - 0xDC00)
            a, b = c["bbox"], lo["bbox"]
            box = type(a)([min(a[0], b[0]), min(a[1], b[1]), max(a[2], b[2]), max(a[3], b[3])])
            out.append(dict(c, char=chr(cp), bbox=box))
            stats["surrogate_pairs_joined"] += 1
            i += 2
            continue
        if _high(c["char"]) or _low(c["char"]):
            stats["lone_surrogates_dropped"] += 1
            i += 1
            continue
        out.append(c)
        i += 1
    return out


def fix_text_keep_quotes(text, *args, **kwargs):
    """ftfy's `fix_text` with every default fix except `uncurl_quotes`. Marker's PDF
    provider ran it with the defaults, which straighten curly quotes ('participant’s' →
    "participant's", '‘‘Learning' → "''Learning"); mojibake and ligature fixes still apply."""
    from ftfy import fix_text  # noqa: PLC0415

    kwargs.setdefault("uncurl_quotes", False)
    return fix_text(text, *args, **kwargs)


def apply_text_patches():
    """Install the patches (idempotent): Marker's PDF provider calls `fix_text_keep_quotes`,
    and pdftext's page builder reads a character stream with surrogate pairs joined. Both
    transports convert through `run_marker`, which calls this first. pdftext's page workers are
    forked after it, so they inherit the patched functions (Linux's default start method)."""
    global _PATCHED
    if _PATCHED:
        return
    import marker.providers.pdf as marker_pdf  # noqa: PLC0415
    import pdftext.pdf.pages as pdftext_pages  # noqa: PLC0415

    marker_pdf.fix_text = fix_text_keep_quotes
    # the table processor and the OCR builder call ftfy with its defaults as well (table
    # cells lost 54 curly quotes in Stevenson 2018's tables); the equation processor passes its
    # own config and keeps it
    for name in ("marker.processors.table", "marker.builders.ocr"):
        try:
            module = __import__(name, fromlist=["fix_text"])
        except ImportError:  # a Marker without that module
            continue
        if getattr(module, "fix_text", None) is not None:
            module.fix_text = fix_text_keep_quotes
    get_chars = pdftext_pages.get_chars

    def get_chars_joined(*args, **kwargs):
        return join_surrogates(get_chars(*args, **kwargs))

    pdftext_pages.get_chars = get_chars_joined
    _PATCHED = True


def count_page_rereads():
    """With page OCR off (ARCHON_MARKER_PAGE_OCR=off), record the pages Marker would have re-read
    with its recognition model: no provider lines, its OCR-error classifier's 'bad',
    layout coverage failed, or provider lines overlapping. Marker evaluates all four for every
    page before `disable_ocr` overrides the verdict, so wrapping the two checks and reading the
    classifier's label afterwards sees exactly what it would have decided. Idempotent; the pages
    of the last conversion are in PATCH_STATS["reread_pages"] (0-based page ids) with a reason."""
    import marker.builders.line as line_mod  # noqa: PLC0415

    lb = line_mod.LineBuilder
    if getattr(lb, "_archon_counts_rereads", False):
        return
    coverage, overlaps, get_all_lines = lb.check_layout_coverage, lb.check_line_overlaps, lb.get_all_lines

    def note(self, page_id, reason):
        self.__dict__.setdefault("_archon_reread", {}).setdefault(page_id, reason)

    def check_layout_coverage(self, document_page, provider_lines):
        ok = coverage(self, document_page, provider_lines)
        if not ok:
            note(self, document_page.page_id, "layout coverage")
        return ok

    def check_line_overlaps(self, document_page, provider_lines):
        ok = overlaps(self, document_page, provider_lines)
        if not ok:
            note(self, document_page.page_id, "line overlaps")
        return ok

    def get_all_lines_counted(self, document, provider):
        self.__dict__["_archon_reread"] = {}
        out = get_all_lines(self, document, provider)
        for page in document.pages:
            if not provider.page_lines.get(page.page_id):
                note(self, page.page_id, "no provider lines")
            elif getattr(page, "ocr_errors_detected", False):
                note(self, page.page_id, "OCR-error classifier")
        PATCH_STATS["reread_pages"] = sorted(self.__dict__["_archon_reread"].items())
        return out

    lb.check_layout_coverage = check_layout_coverage
    lb.check_line_overlaps = check_line_overlaps
    lb.get_all_lines = get_all_lines_counted
    lb._archon_counts_rereads = True
