"""Display formulas the equation pass did not merge, kept as the PDF's text in Equation blocks."""

from __future__ import annotations

import re
import unicodedata
from collections import Counter, defaultdict

from .table_cells import NOTE_MARKS
from .common import MATH_FONT_RE


# display formulas the equation pass did not merge, kept as the PDF's text in `Equation` blocks
NATIVE_EQ_RELATION_RE = re.compile(r"[=<>≤≥≠≈≡≅≃∼∝∈∉∋⊂⊆⊃⊇→⇒⇔↦←⟶⟹⊢⊨≪≫≺≻]|:=")
NATIVE_EQ_BIG = set("∑∏∫∬∮√∂∇")
# words a formula prints in its own text: function and operator names, a case's 'otherwise'
NATIVE_EQ_NAMES = {"sin", "cos", "tan", "cot", "sec", "csc", "sinh", "cosh", "tanh", "arcsin", "arccos", "arctan", "exp",
                   "log", "ln", "lg", "min", "max", "arg", "argmin", "argmax", "lim", "sup", "inf", "det", "diag", "tr",
                   "var", "cov", "mod", "softmax", "sgn", "sign", "avg", "std", "otherwise", "rank", "dim", "ker", "deg"}
# a word of running text: three lower-case letters or more, or a capital and three or more ('Journal', 'Number'; not a
# variable with its subscript joined, 'Zij', 'Wmn', nor a category's name, 'Cat', 'Set')
NATIVE_EQ_PROSE_RE = re.compile(r"^[(\[“\"‘']?([a-z]{3,}|[A-Z][a-z]{3,})(?:[-'’][A-Za-z][a-z]+)*[)\]”\"’',.;:!?]*$")
# never a formula: an address, a link, a reference's year, the small capitals of a caption read apart ('C OMPARISON OF E YE')
NATIVE_EQ_NOT_RE = re.compile(r"https?:|www\.|doi\b|@|\((?:19|20)\d\d[a-z]?[,)]|(?:(?<!\S)[A-Z] [A-Z]{2,}\b.*){2}")
NATIVE_EQ_TAG_RE = re.compile(r"^\(\s*\d{1,3}[a-z]?\s*\)$")   # an equation's number on its own: '(3)', '(12a)'
NATIVE_EQ_ARITH_RE = re.compile(r"[+−×÷/·∗^]|(?<=\s)-(?=\s)")
# a statistic or a significance note: 'p < .05', 'F(1, 38) = 4.2', 'n = 45', 'r = −.31', 'M = 4.5'
NATIVE_EQ_STAT_RE = re.compile(r"(?<![\w.])(?:p|n|N|t|F|r|R2?|d|z|M|SD|SE|df|β|η2?|χ2?)\s*(?:\([\d,.\s]*\))?\s*"
                               r"[<>=≤≥]\s*[-−]?\d*\.?\d")
NATIVE_EQ_MAX_TOKENS = 80
NATIVE_EQ_MATH_FONT = 0.5       # this share of the block's characters in a math font is a formula's evidence
NATIVE_EQ_MATH_LETTERS = 0.3    # or this share in mathematical alphanumerics or Greek ('𝑋 𝑡 < 𝑋 𝑚', 'Γ ⊢ T')
NATIVE_EQ_PIECE_TOKENS = 8      # a piece of a formula beside it: at most this many tokens and no prose word
NATIVE_EQ_BOX_WORDS = 2         # words in a block in the box of an equation the pass did not merge, with a formula's evidence
# a letter with its index, and nothing more: 'P5', '𝐴2', 'A′', 'P 1 ∗'. On its own it is the label of a drawing
LABEL_RE = re.compile("^[^\\W\\d_]\\s?\\d{0,2}\\s?[\u2032'*\u2217]{0,3}$")
# fonts whose codes are signs: an integral, a sum or a root from them can arrive as a letter ('Z', 'X', 'q')
SIGN_FONT_RE = re.compile(r"EX\d|Ext|MathEx|-Ex\b|SY\d|MSAM|MSBM|Symbol|Dingbat")
LABEL_GAP = 6.0                 # pt: text nearer than this may be the rest of the formula
# what Rust's `layout::extract_locators` takes out of the text as a page or Bekker number whatever the block's type ('2',
# '1a'): such a piece stays as it was, since it never becomes a row (Pather 2026 p7's '2' of a fraction). It is matched
# against the text Rust reads, `printed_text` ('2' + '5' printed flush is '25')
RUST_LOCATOR_RE = re.compile(r"^\s*(?:\d{1,3}[oO]?|\d{1,4}[ab*][0-9liI|]{0,3})\s*$")


def _math_letter(c):
    o = ord(c)
    return 0x1D400 <= o <= 0x1D7FF or 0x391 <= o <= 0x3C9 or o in (0x3D1, 0x3D5, 0x3D6, 0x3F0, 0x3F1, 0x3F5)


def _math_font_share(b, font_styles):
    """The share of a block's characters MuPDF sets in a math font (TeX's CMMI/CMSY/CMEX, Cambria Math, Symbol,
    MT Extra, …): MuPDF's lines centred in the block."""
    n = m = 0
    for s in (font_styles or {}).get(b.page, ()):
        cx, cy = (s[0] + s[2]) / 2, (s[1] + s[3]) / 2
        if not (b.x0 - 1 <= cx <= b.x1 + 1 and b.y0 - 1 <= cy <= b.y1 + 1):
            continue
        for sp in (s[9] if len(s) > 9 else ()):
            k = len(sp[4].strip())
            n += k
            m += k * bool(MATH_FONT_RE.search(sp[0]))
    return m / n if n else 0.0


def prose_words(text):
    """The words of running text in `text`: words of three letters or more in lower case, or of four or more with a
    capital first ('where', 'and', 'Journal', 'Number'), that no formula prints (not 'max', 'exp', 'otherwise'; an
    acronym, 'SMA', 'MSE', or a variable with its subscript joined, 'Zij', is a formula's)."""
    out = []
    for tok in text.split():
        m = NATIVE_EQ_PROSE_RE.match(tok)
        if m and m.group(1).lower() not in NATIVE_EQ_NAMES:
            out.append(tok)
    return out


def formula_signals(b, font_styles=None):
    """(prose words, relation sign, big operator, math-font share, math-letter share, one-letter tokens) of a block."""
    t = b.text()
    chars = [c for c in t if not c.isspace()]
    toks = t.split()
    return (prose_words(t), bool(NATIVE_EQ_RELATION_RE.search(t)), any(c in NATIVE_EQ_BIG for c in t),
            _math_font_share(b, font_styles), sum(map(_math_letter, chars)) / len(chars) if chars else 0.0,
            sum(1 for w in toks if len(w) == 1 and w.isalpha()))


def is_display_formula(b, font_styles=None):
    """A text block that is a display formula set as the PDF's text: no word of running text in it, and a formula's
    evidence — mostly a math font or mathematical letters, a big operator (∑ ∫ √), or a relation sign with a
    one-letter variable ('𝑋 𝑡 > 𝑋 𝑚 if 𝑋 𝑠 > 𝑋 𝑐', Mathema 2026 p5; 'f ( x ) =', Gómez-Poveda 2016 p7; 'Γ ⊢ T TYPE',
    North 2019). A letter-spaced title ('A P P E N D I C E S'), a row of a table's numbers or a sentence's end
    ('0.25, β = 1.4 and δ = 1 or 2.') is none."""
    t = b.text().strip()
    toks = t.split()
    if (not toks or len(toks) > NATIVE_EQ_MAX_TOKENS or not any(unicodedata.category(c)[0] in "LN" for c in t)
            or NATIVE_EQ_NOT_RE.search(t)):
        return False
    prose, rel, big, font, letters, one = formula_signals(b, font_styles)
    if prose:
        return False
    if font >= NATIVE_EQ_MATH_FONT or letters >= NATIVE_EQ_MATH_LETTERS or big:
        return True
    # a relation alone: with two one-letter variables, or one and an operation ('f ( x ) =', 'x = a + b'); never a
    # table's note or a statistic ('* p < .05. ** p < .01.', 'F(1, 38) = 4.2, p = .04')
    return (rel and (one >= 2 or (one >= 1 and bool(NATIVE_EQ_ARITH_RE.search(t))))
            and not NATIVE_EQ_STAT_RE.search(t) and not t.startswith(tuple(NOTE_MARKS)))


def _set_in_a_letter_font(b, font_styles):
    """Does MuPDF set the block in fonts of letters and digits only? Unknown without its font lines: no."""
    fonts = {sp[0] for s in (font_styles or {}).get(b.page, ())
             if b.x0 - 1 <= (s[0] + s[2]) / 2 <= b.x1 + 1 and b.y0 - 1 <= (s[1] + s[3]) / 2 <= b.y1 + 1
             for sp in (s[9] if len(s) > 9 else ()) if sp[4].strip()}
    return bool(fonts) and not any(SIGN_FONT_RE.search(f) for f in fonts)


def _unmark_labels(blocks, was, font_styles, stats):
    """The labels of a drawing ('P1' … 'P9' at the corners of a net) are no equations: on a page whose `Equation`
    blocks are all a letter with its index, set in a font of letters, each one with no other text within LABEL_GAP
    gets the kind it had (`was`: {id(block): kind}). One real formula on the page, or one sign of a formula's font, and
    the page stays as it is: a lone letter there can be a limit or a numerator of that formula."""
    pages = defaultdict(list)
    for b in blocks:
        if b.kind == "Equation":
            pages[b.page].append(b)
    labels = {id(b) for eqs in pages.values()
              if all(id(b) in was and LABEL_RE.match(b.text().strip()) and _set_in_a_letter_font(b, font_styles)
                     for b in eqs) for b in eqs}
    for b in blocks:
        if id(b) not in labels:
            continue
        near = any(max(o.x0 - b.x1, b.x0 - o.x1, o.y0 - b.y1, b.y0 - o.y1) < LABEL_GAP for o in blocks
                   if o.page == b.page and o.lines and id(o) not in labels and not LABEL_RE.match(o.text().strip())
                   and not RUST_LOCATOR_RE.match(o.printed_text()))
        if not near:
            b.kind = was[id(b)]
            stats["native_equation_labels_left_as_text"] += 1


def mark_native_equations(blocks, font_styles=None, unmerged=None, stats=None):
    """Display formulas left as the PDF's text are `Equation` blocks (role `equation`), not body text: the
    formulas the equation pass never recorded, and those it recorded and did not merge (LaTeX pdflatex cannot draw,
    prose read into the LaTeX). A text or list block (or a heading by its size alone) is one when it reads as a formula
    (`is_display_formula`); a text or list block also when it lies in the box of an equation the pass recorded and did
    not merge (`unmerged`: {page0: [box]}) with no word of running text in it, or at most two with a relation, a big
    operator or a math font (a variable written as a word: 'yci'). Then the formula's own pieces around it: an equation number on its own ('(3)') level
    with an equation, and a short piece without running text that touches an equation's box (a fraction's
    denominator '2 , 2', a bracket's row '⎡ℎ11 ℎ12 ℎ13 ⎤'). The block keeps its words and their order (its markup is
    the text, never LaTeX); nothing is dropped. At last the labels of a drawing go back (`_unmark_labels`). Returns the blocks; `stats` counts each way."""
    stats = stats if stats is not None else Counter()
    unmerged = unmerged or {}

    def inside(b, box):
        area = max(1e-6, (b.x1 - b.x0) * (b.y1 - b.y0))
        return (max(0.0, min(b.x1, box[2]) - max(b.x0, box[0])) * max(0.0, min(b.y1, box[3]) - max(b.y0, box[1]))
                >= 0.5 * area)

    text_kinds = ("Text", "ListItem")
    was = {id(b): b.kind for b in blocks if b.kind in text_kinds + ("SectionHeader",)}
    for b in blocks:
        # a heading by its size alone may be a formula set large ('˜ = −RT ∗ t', Jogeshwar 2021 p5)
        if b.kind not in text_kinds + ("SectionHeader",) or not b.lines or RUST_LOCATOR_RE.match(b.printed_text()):
            continue
        if is_display_formula(b, font_styles):
            b.kind, b.html = "Equation", None
            stats["native_equation_blocks"] += 1
        elif b.kind != "SectionHeader" and any(inside(b, box) for box in unmerged.get(b.page, ())) \
                and any(unicodedata.category(c)[0] in "LN" for c in b.text()):
            # the pass saw an equation here: a formula's variable written as a word ('yci', 'positioni', Gavas 2021,
            # Gómez-Poveda 2016) is no running text, so two such words are allowed with a formula's evidence
            prose, rel, big, font, _letters, _one = formula_signals(b, font_styles)
            if not prose or (len(prose) <= NATIVE_EQ_BOX_WORDS and (rel or big or font >= NATIVE_EQ_MATH_FONT)):
                b.kind, b.html = "Equation", None
                stats["native_equation_blocks_in_unmerged_box"] += 1
    # the formula's own pieces, along the run: a number level with an equation, a short piece touching one
    grew = True
    while grew:
        grew = False
        eqs = defaultdict(list)
        for b in blocks:
            if b.kind == "Equation":
                eqs[b.page].append(b.bbox)
        for b in blocks:
            if (b.kind not in text_kinds or not b.lines or not eqs.get(b.page)
                    or RUST_LOCATOR_RE.match(b.printed_text())):
                continue
            t = b.text().strip()
            mid = (b.y0 + b.y1) / 2
            if NATIVE_EQ_TAG_RE.match(t):
                if any(e[1] - 2 <= mid <= e[3] + 2 for e in eqs[b.page]):
                    b.kind, b.html = "Equation", None
                    stats["native_equation_numbers"] += 1
                    grew = True
                continue
            if (len(t.split()) <= NATIVE_EQ_PIECE_TOKENS and not prose_words(t)
                    and any(unicodedata.category(c)[0] in "LN" for c in t)
                    and any(b.x0 <= e[2] + 2 and e[0] - 2 <= b.x1 and b.y0 <= e[3] + 2 and e[1] - 2 <= b.y1
                            for e in eqs[b.page])):
                b.kind, b.html = "Equation", None
                stats["native_equation_pieces"] += 1
                grew = True
    _unmark_labels(blocks, was, font_styles, stats)
    return blocks


def native_equation_rows(blocks):
    """The `Equation` blocks set as the PDF's text that the store keeps as rows: a letter or a digit in them (Rust's
    `has_content`), and not a page or Bekker number (Rust's `extract_locators` takes those out)."""
    return sum(1 for b in blocks if b.kind == "Equation" and b.html is None
               and not RUST_LOCATOR_RE.match(b.printed_text())
               and any(unicodedata.category(c)[0] in "LN" for c in b.text()))
