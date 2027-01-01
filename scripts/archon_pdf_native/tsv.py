"""TSV engine (pdftotext -tsv)."""

from __future__ import annotations

import io
import os
import re
import signal
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

from .model import Flush, Glued, RawBlock


TSV_FIELDS = 12


def normalize_tsv_lines(lines):
    """`pdftotext -tsv` lines with every word row whole. Poppler writes a word's text as it
    is, so a word holding a tab spills into extra fields (Liu 2025 'ISC⇥\\x07Intersubject'), and one
    holding a line feed continues on lines of its own (Zhang 'Closed-form↵Ridge Head'); both were
    dropped. A line of fewer than 12 fields after a word row is that word's tail. A word row whose
    text holds a tab, CR or LF is split on whitespace into word rows, each taking a share of the
    row's box by its characters (a gap counts one), on the same line; a row of whitespace alone goes.
    Every other line is passed on as it came, so the rest of the document reads as before."""
    pending = None  # the last word row's fields, held until no tail can follow
    for line in lines:
        parts = line.rstrip("\n").split("\t")
        if len(parts) < TSV_FIELDS:
            if pending is not None:
                pending[TSV_FIELDS - 1] += "\n" + "\t".join(parts)
            continue
        if pending is not None:
            yield from _split_word_row(pending)
            pending = None
        if parts[0] == "5":
            if len(parts) > TSV_FIELDS:
                parts = parts[:TSV_FIELDS - 1] + ["\t".join(parts[TSV_FIELDS - 1:])]
            pending = parts
            pending.append(line)  # the original line, passed on unchanged when nothing changes
            continue
        yield line
    if pending is not None:
        yield from _split_word_row(pending)


def _split_word_row(parts):
    line = parts.pop()
    text = parts[TSV_FIELDS - 1]
    if not any(c in text for c in "\t\r\n"):
        yield line
        return
    words = text.split()
    try:
        left, width = float(parts[6]), float(parts[8])
    except ValueError:
        return
    units = sum(len(w) for w in words) + len(words) - 1
    at = 0
    for w in words:
        x0 = left + width * at / units
        x1 = left + width * (at + len(w)) / units
        at += len(w) + 1
        yield "\t".join(parts[:6] + [f"{x0:.2f}", parts[7], f"{x1 - x0:.2f}"] + parts[9:11] + [w]) + "\n"


_WS_RE = re.compile(r"\s")


def _despaced_page(text):
    """A page of pdftotext's text without its whitespace, and per character whether whitespace came before it."""
    chars, spaced, gap = [], [], False
    for ch in text:
        if _WS_RE.match(ch):
            gap = True
            continue
        chars.append(ch)
        spaced.append(gap)
        gap = False
    return "".join(chars), spaced


POPPLER_GLUE_MAX_PLACES = 20   # a line whose characters stand more often on its page is not read for its spaces


def poppler_glue(lines, text):
    """The TSV words that pdftotext's own text output prints with no space before them, as
    {(page, par, block, line, word_num)}: the word follows the word before it on its poppler line directly.

    poppler's TSV lists each TextWord of a line; its text output joins them with a space only where the word has
    `spaceAfter` (`TextLine::coalesce`, poppler 24.02: the gap to the next word at least 0.03 of the font size), so a
    script set flush against its word ('S[p(g' + 'i', '(SHAP)' + '16') or a token whose font changes inside it ('t' +
    '-test', '4.67' + '◦') reads as one in pdftotext and as two in the TSV. Each TSV line (its words without their
    whitespace, a hyphen ending the line dropped as the text output drops it) is found in its page's text and the
    spaces between its words are read there. A line found nowhere gives nothing (its words keep their spaces); a line
    whose characters stand at several places on the page gives the joins only when every place has them (pdftotext's
    order of lines is not always the TSV's, so the place cannot be told by order). `lines`: the TSV lines,
    `text`: `pdftotext <pdf> -` of the same file."""
    pages = text.split("\f")
    rows = defaultdict(list)
    order = []
    for line in lines:
        p = line.rstrip("\n").split("\t")
        if len(p) != TSV_FIELDS or p[0] != "5" or not p[11] or p[11].startswith("###"):
            continue
        try:
            key = (int(p[1]), int(p[2]), int(p[3]), int(p[4]))
            num = int(p[5])
        except ValueError:
            continue
        if key not in rows:
            order.append(key)
        rows[key].append((num, p[11]))
    index, glue = {}, set()
    for key in order:
        ws = rows[key]
        if len(ws) < 2 or len({n for n, _ in ws}) != len(ws):  # a word split at a tab or line feed: left as it is
            continue
        page = key[0]
        if page not in index:
            index[page] = _despaced_page(pages[page - 1] if 0 < page <= len(pages) else "")
        flat, spaced = index[page]
        parts = [_WS_RE.sub("", w) for _, w in ws]
        if parts[-1].endswith("-"):
            parts[-1] = parts[-1][:-1]
        needle = "".join(parts)
        if not needle:
            continue
        # every place the line's characters stand on the page; where they stand more than once (a label repeated in a
        # table, '2Edwards' and '2 Edwards'), the joins are taken only if every place agrees on them
        found, at = [], flat.find(needle)
        while at >= 0 and len(found) <= POPPLER_GLUE_MAX_PLACES:
            found.append(at)
            at = flat.find(needle, at + 1)
        if not found or len(found) > POPPLER_GLUE_MAX_PLACES:
            continue

        def joins(at):
            out = []
            for (num, _w), part, nxt in zip(ws[1:], parts, parts[1:]):
                at += len(part)
                if nxt and part and not spaced[at]:
                    out.append(num)
            return out

        places = {tuple(joins(at)) for at in found}
        if len(places) == 1:
            glue.update(key + (num,) for num in places.pop())
    return glue


SCRIPT_SIZE_RATIO = 0.8   # a sub- or superscript is set this much smaller than its block's text, or more


def merge_script_lines(words):
    """A block's words [(line_num, x0, y0, x1, y1, text)], in poppler's order, with each sub- or superscript that
    poppler set as a line of its own put back into its printed line. A script line: at most three words,
    each smaller than SCRIPT_SIZE_RATIO of the block's median word height. A printed line: consecutive other lines on
    one baseline (poppler gives each word of a justified math line a line of its own, Medeiros 2021 p5). A script line
    inside the band of the printed line before it or after it (overlapping half its own height) and inside its span
    joins it: that printed line's words become one line, in x order. The '10' of 'log10' (Angele 2025 p3) read after
    the line otherwise ('log (…) = log (…) 10 10'); a footnote mark stays with its word."""
    lines = {}
    for w in words:
        lines.setdefault(w[0], []).append(w)
    keys = list(lines)
    if len(keys) < 2:
        return words
    # turned text (a rotated table's note, Seiffer 2021 p5): its 'lines' are columns; left as poppler reads it
    long_words = [w for w in words if len(w[5]) >= 3]
    if sum(1 for w in long_words if w[4] - w[2] > w[3] - w[1]) * 2 > len(long_words):
        return words
    heights = sorted(w[4] - w[2] for w in words)
    median = heights[len(heights) // 2]
    box = lambda ws: (min(w[1] for w in ws), min(w[2] for w in ws), max(w[3] for w in ws), max(w[4] for w in ws))  # noqa: E731
    script = {k for k in keys if len(lines[k]) <= 3 and all(w[4] - w[2] <= SCRIPT_SIZE_RATIO * median for w in lines[k])}
    # printed lines: consecutive other lines on the first one's baseline, each starting just after the one before
    # (within two line heights: a running head on the same baseline is another line, Yüksel 2023 p7)
    groups, where = [], {}
    for k in keys:
        if k in script:
            continue
        b = box(lines[k])
        if groups:
            first, last = box(lines[groups[-1][0]]), box(lines[groups[-1][-1]])
            if (min(first[3], b[3]) - max(first[1], b[1]) >= 0.6 * min(first[3] - first[1], b[3] - b[1])
                    and last[2] - 1.0 <= b[0] <= last[2] + 2.0 * median):
                groups[-1].append(k)
                where[k] = len(groups) - 1
                continue
        groups.append([k])
        where[k] = len(groups) - 1
    taken = defaultdict(list)    # group index -> the script lines it takes
    for i, k in enumerate(keys):
        if k not in script:
            continue
        b = box(lines[k])
        before = next((where[q] for q in reversed(keys[:i]) if q in where), None)
        after = next((where[q] for q in keys[i + 1:] if q in where), None)
        for gi in (before, after):
            if gi is None:
                continue
            g = box([w for q in groups[gi] for w in lines[q]])
            if min(b[3], g[3]) - max(b[1], g[1]) >= 0.5 * (b[3] - b[1]) and b[0] >= g[0] - 1.0 and b[2] <= g[2] + 1.0:
                taken[gi].append(k)
                break
    if not taken:
        return words
    absorbed = {k for ks in taken.values() for k in ks}
    out = []
    for k in keys:
        if k in absorbed:
            continue
        gi = where.get(k)
        if gi in taken:
            if k == groups[gi][0]:
                ws = [w for q in groups[gi] + taken[gi] for w in lines[q]]
                out.extend((k,) + w[1:] for w in sorted(ws, key=lambda w: w[1]))
            continue
        out.extend(lines[k])
    return out


def tsv_rows(lines, regions=None, glue=None):
    """Parse TSV lines -> (page_dims: {page0: (w, h)}, blocks: [RawBlock]).

    `regions` (hybrid engine): {page0: [(bbox, sink_list)]}; a word whose centre lies in a
    region goes to that region's sink as (line_key, x0, y0, x1, y1, text) instead of a block.

    Level 1 rows carry page dims; level 5 rows with conf >= 0 are words.
    Grouping key for a block is (page_num, par_num, block_num) — block_num
    RESETS within par_num (verified against poppler 24.02 output).
    Line identity within a block is line_num (drives de-hyphenation). A sub- or superscript pdftotext prints flush
    against the word before it (`glue`, from `poppler_glue`: poppler's own rule read from its own output) is marked:
    `Glued` when one of the two is set at most SCRIPT_SIZE_RATIO of the other's height (a sub- or superscript),
    else `Flush` (a font or colour change inside a token: 't' + '-test', '4.67' + '◦'). A sub- or
    superscript that poppler set as a line of its own goes back into its line (`merge_script_lines`).
    """
    page_dims = {}
    blocks = {}
    order = []  # grouping keys in first-seen (reading) order
    glue = glue or set()
    last = {}   # (page, par, block, line) -> the word number of the last word taken into a block
    it = iter(lines)
    header = next(it, None)
    if header is None or not header.startswith("level"):
        raise ValueError("tsv: missing header row")
    for line in it:
        parts = line.rstrip("\n").split("\t")
        if len(parts) != 12:
            continue
        level, page_num, par_num, block_num, line_num = parts[0], parts[1], parts[2], parts[3], parts[4]
        try:
            left, top, width, height = (float(parts[6]), float(parts[7]), float(parts[8]), float(parts[9]))
            conf = float(parts[10])
        except ValueError:
            continue
        text = parts[11]
        page0 = int(page_num) - 1  # poppler tsv pages are 1-indexed
        if level == "1":
            page_dims[page0] = (width, height)
            continue
        if level != "5" or conf < 0 or not text or text.startswith("###"):
            continue
        if regions and page0 in regions:
            cx, cy = left + width / 2, top + height / 2
            sink = next((sk for (rx0, ry0, rx1, ry1), sk in regions[page0]
                         if rx0 <= cx <= rx1 and ry0 <= cy <= ry1), None)
            if sink is not None:
                sink.append(((int(par_num), int(block_num), int(line_num)), left, top, left + width, top + height, text))
                continue
        key = (page0, int(par_num), int(block_num))
        if key not in blocks:
            blocks[key] = []
            order.append(key)
        lk = (page_num, par_num, block_num, line_num)
        try:
            num = int(parts[5])
        except ValueError:
            num = None
        # a word pdftotext prints flush against the word just before it on its line, when that word was taken too
        # (not routed to a table region): poppler's `TextLine::coalesce` puts no space where the gap is under 0.03 of
        # the font size, so a sub- or superscript (`Glued`) and a token whose font or colour changes inside
        # it (`Flush`; 't' + '-test', '4.67' + '◦', '(' + 'Vrzakova') read as one
        prev = last.get(lk)
        if (num is not None and prev is not None and prev[0] == num - 1
                and (int(page_num), int(par_num), int(block_num), int(line_num), num) in glue):
            text = Glued(text) if min(prev[1], height) <= SCRIPT_SIZE_RATIO * max(prev[1], height) else Flush(text)
        last[lk] = (num, height)
        blocks[key].append((int(line_num), left, top, left + width, top + height, text))
    out = []
    for key in order:
        b = RawBlock(key[0])
        for line_num, x0, y0, x1, y1, text in merge_script_lines(blocks[key]):
            b.add_word(text, x0, y0, x1, y1, y1 - y0, line_num)
        out.append(b)
    return page_dims, out


PDFTOTEXT_ENV = "ARCHON_PDFTOTEXT_BIN"
EXE = ".exe" if sys.platform == "win32" else ""   # what the file name of a program ends with


def find_pdftotext():
    """(the full path of pdftotext, None), or (None, why there is none). archon names it with a full path in
    ARCHON_PDFTOTEXT_BIN; for a reader started by hand it is looked up here, by the rule of archon: the variable, then
    the PATH, and never the current folder. `subprocess` with a bare name, and `shutil.which`, look there first on
    Windows, and the folder may be somebody else's."""
    named = os.environ.get(PDFTOTEXT_ENV, "")
    name = named or "pdftotext"
    if Path(name).is_absolute():
        places = [name]
    elif os.path.dirname(name) or name in (".", ".."):
        return None, (f"{PDFTOTEXT_ENV} is not used: it is a relative path, so each project folder could put a "
                      "program of its own there. Write the full path.")
    else:
        folders = os.environ.get("PATH", "").split(os.pathsep)
        if EXE:   # Windows allows quotes around an entry
            folders = [folder.strip('"') for folder in folders]
        places = [os.path.join(folder, name) for folder in folders if Path(folder).is_absolute()]
    for place in places:
        whole = place if os.path.splitext(place)[1] or not EXE else place + EXE
        for path in dict.fromkeys((whole, place + EXE)):
            if os.path.isfile(path) and os.access(path, os.X_OK):
                return path, None
    if named:
        return None, f"pdftotext ({PDFTOTEXT_ENV} names {named}, and no such program is there)"
    return None, "pdftotext (not on PATH; it comes with poppler-utils)"


PR_SET_PDEATHSIG = 1     # <sys/prctl.h>
LAST_WORDS = 1000        # characters of a program's messages that an error repeats


def ends_with_this_process():
    """`preexec_fn` for pdftotext: what the child asks for before it becomes pdftotext, that the system ends it when
    this process ends. Archon stops a sidecar that takes too long, and a pdftotext that hangs would run on alone.
    Only Linux has this; elsewhere (None) pdftotext ends by itself, at its next write to the closed pipe or with its
    work."""
    if sys.platform != "linux":
        return None
    try:
        import ctypes
        prctl = ctypes.CDLL(None).prctl   # looked up here: the child only calls it
    except (ImportError, OSError, AttributeError):
        return None
    parent = os.getpid()

    def ask():
        prctl(PR_SET_PDEATHSIG, signal.SIGKILL)
        if os.getppid() != parent:   # this process ended before the child could ask
            os._exit(1)
    return ask


def last_words(stderr):
    """The end of what a program wrote to its stderr: the cause of an error comes after the warnings."""
    text = stderr.decode("utf-8", "replace").strip()
    return text if len(text) <= LAST_WORDS else "..." + text[-LAST_WORDS:]


def pdftotext_text(pdf_path, pdftotext_bin):
    """`pdftotext <pdf> -`: poppler's own text of the document (pages split by form feeds), read for its spacing."""
    proc = subprocess.run([pdftotext_bin, pdf_path, "-"], capture_output=True, preexec_fn=ends_with_this_process())
    if proc.returncode != 0:
        raise RuntimeError(f"pdftotext exited {proc.returncode}: {last_words(proc.stderr)}")
    return proc.stdout.decode("utf-8", "replace")


def extract_tsv(pdf_path, pdftotext_bin=None, regions=None, repair=None):
    """Run `pdftotext -tsv` (`pdftotext_bin`, or the one of `find_pdftotext`) on the whole document, streaming stdout
    line-by-line. `repair`
    (hybrid engine) rewrites the TSV lines before they are parsed. Lines end at a line
    feed only: a carriage return inside a word is the word's text. The words pdftotext's text output
    prints flush against the word before them are read from it before any rewrite (`poppler_glue`).
    stderr goes to a file, not a pipe: for some PDFs poppler prints more warnings than a pipe holds, and it would wait
    for a reader of them while this function waits for the next line. A pdftotext that failed is the error, with its
    last words, before its lines are parsed: what is missing in them is only what follows from it."""
    if pdftotext_bin is None:
        pdftotext_bin, why = find_pdftotext()
        if pdftotext_bin is None:
            raise RuntimeError(why)
    with tempfile.TemporaryFile() as warnings:
        proc = subprocess.Popen([pdftotext_bin, "-tsv", pdf_path, "-"], stdout=subprocess.PIPE, stderr=warnings,
                                preexec_fn=ends_with_this_process())
        stdout = io.TextIOWrapper(proc.stdout, encoding="utf-8", errors="replace", newline="\n")
        try:
            lines = list(normalize_tsv_lines(stdout))
        finally:
            stdout.close()
            proc.wait()
        if proc.returncode != 0:
            warnings.seek(0)
            raise RuntimeError(f"pdftotext -tsv exited {proc.returncode}: {last_words(warnings.read())}")
    glue = poppler_glue(lines, pdftotext_text(pdf_path, pdftotext_bin))
    return tsv_rows(lines if repair is None else repair(lines), regions, glue)
