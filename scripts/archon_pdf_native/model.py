"""Data model: the blocks every engine produces."""

from __future__ import annotations


class Glued(str):
    """A word that poppler's text output prints flush against the word before it on its line: a sub- or superscript set
    against its word ('S[p(g' + 'i', '(SHAP)' + '16'). It is a `str` like any other for every test the
    passes make on words; only `RawBlock.text` (and `printed_text`) read the mark, joining it to the word before it
    without a space."""
    __slots__ = ()


class Flush(str):
    """A word that poppler's text output prints flush against the word before it on its line, the two of about the same
    size: the font or colour changes inside a token ('t' + '-test', '4.67' + '◦', '(' + 'Vrzakova', '[18]' + '.').
    Only `RawBlock.printed_text`, the text the block is emitted with, joins it; every pass reads the block's
    words and `text` as before the joining (a formula's one-letter variables, a numbered list's '10.' stay apart)."""
    __slots__ = ()


class RawBlock:
    """One visual text block: bbox in PDF points (top-left origin) + lines of words."""

    __slots__ = ("page", "x0", "y0", "x1", "y1", "lines", "sizes", "kind", "html",
                 "line_boxes", "line_sizes", "gated")

    def __init__(self, page):
        self.page = page  # 0-indexed
        self.x0 = self.y0 = float("inf")
        self.x1 = self.y1 = float("-inf")
        self.lines = []  # list[list[str]] — words per line
        self.sizes = []  # per-word glyph heights (tsv) or span sizes (pymupdf)
        self.kind = None  # classified later; "Table" blocks carry pre-built html
        self.html = None
        self.line_boxes = {}  # line_key -> [x0, y0, x1, y1] (paragraph splitting needs line geometry)
        self.line_sizes = {}  # line_key -> [word sizes]
        self.gated = False  # a Table block that passed the layout guards

    def add_word(self, text, x0, y0, x1, y1, size, line_key):
        if not self.lines or self.lines[-1][0] != line_key:
            self.lines.append((line_key, []))
        self.lines[-1][1].append(text)
        self.x0 = min(self.x0, x0)
        self.y0 = min(self.y0, y0)
        self.x1 = max(self.x1, x1)
        self.y1 = max(self.y1, y1)
        self.sizes.append(size)
        lb = self.line_boxes.get(line_key)
        if lb is None:
            self.line_boxes[line_key] = [x0, y0, x1, y1]
        else:
            lb[0] = min(lb[0], x0)
            lb[1] = min(lb[1], y0)
            lb[2] = max(lb[2], x1)
            lb[3] = max(lb[3], y1)
        self.line_sizes.setdefault(line_key, []).append(size)

    def line_geoms(self):
        """[(line_key, words, [x0,y0,x1,y1], [sizes])] in reading order."""
        return [(k, w, self.line_boxes.get(k, [self.x0, self.y0, self.x1, self.y1]),
                 self.line_sizes.get(k, [])) for k, w in self.lines]

    @property
    def bbox(self):
        return [self.x0, self.y0, self.x1, self.y1]

    @property
    def cx(self):
        return (self.x0 + self.x1) / 2.0

    def text(self, flush=False):
        """Join lines with de-hyphenation: 'analy-' + 'sis' -> 'analysis'. A sub- or superscript poppler prints flush
        against the word before it on its line (`Glued`) follows it without a space; with `flush`, so does
        a word of the same size poppler prints flush (`Flush`, `printed_text`)."""
        joined = (Glued, Flush) if flush else Glued
        out = []
        for _key, words in self.lines:
            if not words:
                continue
            if out and out[-1].endswith("-") and len(out[-1]) > 1 and words[0][:1].islower():
                out[-1] = out[-1][:-1] + words[0]
            else:
                out.append(words[0])
            for w in words[1:]:
                if isinstance(w, joined):
                    out[-1] = out[-1] + w
                else:
                    out.append(w)
        return " ".join(out)

    def printed_text(self):
        """The text the block is emitted with (`block_html`): every word poppler's text output prints flush against
        the word before it joins it without a space, as pdftotext prints the line."""
        return self.text(flush=True)

    def spaced_text(self):
        """`text` with every word spaced, a `Glued` or `Flush` one too: the text as the sidecar read it before
        `Glued` and `Flush`."""
        out = []
        for _key, words in self.lines:
            if not words:
                continue
            if out and out[-1].endswith("-") and len(out[-1]) > 1 and words[0][:1].islower():
                out[-1] = out[-1][:-1] + words[0]
                out.extend(words[1:])
            else:
                out.extend(words)
        return " ".join(out)

    def word_count(self):
        return sum(len(w) for _k, w in self.lines)

    def median_size(self):
        if not self.sizes:
            return 0.0
        s = sorted(self.sizes)
        return s[len(s) // 2]
