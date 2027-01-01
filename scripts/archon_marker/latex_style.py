"""LaTeX set in the PDF's style: Greek, bold, italic and upright letters as the paper prints them."""

import re

from .equation_boxes import (
    bare_spots, base_font, BLACKBOARD_FONT, DOUBLE_STRUCK, _italic_span, _LETTER_RUN, OPERATORS, SYMBOL_FONT,
)


# lowercase Greek commands and the characters a PDF may print for them (either form of ε, θ, π, ρ, σ, φ; μ or µ)
GREEK_LOWER = {"alpha": "α", "beta": "β", "gamma": "γ", "delta": "δ", "epsilon": "ϵε", "varepsilon": "εϵ", "zeta": "ζ",
               "eta": "η", "theta": "θϑ", "vartheta": "ϑθ", "iota": "ι", "kappa": "κϰ", "lambda": "λ", "mu": "μµ", "nu": "ν",
               "xi": "ξ", "pi": "πϖ", "varpi": "ϖπ", "rho": "ρϱ", "varrho": "ϱρ", "sigma": "σς", "varsigma": "ςσ", "tau": "τ",
               "upsilon": "υ", "phi": "ϕφ", "varphi": "φϕ", "chi": "χ", "psi": "ψ", "omega": "ω"}
BOLD_FONT = re.compile(r"Bold|CMBX|-Bd\b|Black|Heavy|Semibold|Demi|-Medi|Bol\b", re.I)


def _bold_span(s):
    return ("bold" in (s.get("formats") or ()) or bool(BOLD_FONT.search(base_font(s["font"])))
            or (s.get("weight") or 0) >= 600)


def _upright_cmd(pieces):
    """\\mathbf when every upright span that sets the letters is bold (Chen 2022's subscript t of W_t),
    else \\mathrm."""
    return "mathbf" if pieces and all(_bold_span(s) for s in pieces) else "mathrm"


def rewrite_latex(latex, spans, numbers=(), italic_face=None):
    """The recognizer's LaTeX set in the PDF's style, from the spans inside the trimmed box
    ({text, font, size, formats}) and the '(n)' equation numbers there. Returns (latex, rewrites, notes).
      - \\mathbb{X} where the PDF has no double-struck letter and no blackboard font: \\mathrm{X} when
        the PDF sets X upright, X when it sets it italic; kept (and noted) when X is not in the box.
      - A letter run the PDF sets upright (not an italic face, not drawn slanted: `_italic_span`), and
        the LaTeX leaves as bare maths letters, is wrapped in \\mathrm{} ('MSE', 'pixels'). Sala 2019
        slants a regular font: its runs are italic on the page, as the LaTeX has them. Text the
        recognizer read as prose is not rewritten: `prose_runs` on the text before this call decides.
      - \\mathbf{X} where the box has no bold X (Chen 2022's I, U, W in CMR10): \\mathrm{X} when the
        PDF sets X upright, X when only italic.
      - A single letter the PDF sets only upright in the box (never italic there), and the LaTeX leaves
        bare, becomes \\mathrm{X} (Chen 2022's expectation E; Chen 2023's L and r, all upright in
        MinionPro-Regular). `italic_face` False keeps single letters as they are and notes them: the
        call passes it when the glyph slant could not be read, as a slanted regular font (Sala 2019)
        then looks upright. Letters the PDF sets in a bold upright face get \\mathbf{} instead.
      - A number followed by a word keeps its space: '25.698\\ \\mathrm{pixels}'.
      - A lowercase Greek letter the PDF sets only upright becomes upgreek's upright form (\\omega →
        \\upomega: Chen 2023's ω, MinionPro-Regular), on the same condition as single letters.
      - An equation number in the box that the LaTeX lacks is added as \\tag{n} (one number only)."""
    rewrites, notes = [], []
    text_spans = [s for s in spans if not SYMBOL_FONT.search(base_font(s["font"]))]
    genuine_bb = any(DOUBLE_STRUCK.search(s["text"]) or BLACKBOARD_FONT.search(base_font(s["font"])) for s in spans)

    def styles_of(letter):
        pat = re.compile(r"(?<![A-Za-z])" + re.escape(letter) + r"(?![A-Za-z])")
        return {("italic" if _italic_span(s) else "upright") for s in text_spans if pat.search(s["text"])}

    if not genuine_bb:
        def bb(m):
            letter, st = m.group(1), styles_of(m.group(1))
            if "upright" in st:
                new = r"\mathrm{" + letter + "}"
            elif st == {"italic"}:
                new = letter
            else:
                notes.append({"kind": "mathbb-letter-not-in-box", "letter": letter})
                return m.group(0)
            rewrites.append({"kind": "mathbb", "from": m.group(0), "to": new})
            return new
        latex = re.sub(r"\\mathbb\s*\{\s*([A-Za-z])\s*\}", bb, latex)

    def bold(m):
        # \mathbf{X} where the paper has no bold X in the box: its upright face, or italic
        letter = m.group(1)
        pat = re.compile(r"(?<![A-Za-z])" + re.escape(letter) + r"(?![A-Za-z])")
        pieces = [s for s in text_spans if pat.search(s["text"])]
        if not pieces:
            notes.append({"kind": "mathbf-letter-not-in-box", "letter": letter})
            return m.group(0)
        if any(_bold_span(s) for s in pieces):
            return m.group(0)
        new = r"\mathrm{" + letter + "}" if any(not _italic_span(s) for s in pieces) else letter
        rewrites.append({"kind": "mathbf", "from": m.group(0), "to": new})
        return new
    latex = re.sub(r"\\mathbf\s*\{\s*([A-Za-z])\s*\}", bold, latex)
    has_italic = italic_face if italic_face is not None else any(
        _italic_span(s) and re.search(r"[A-Za-z]", s["text"]) for s in text_spans)
    runs = sorted({w for s in text_spans if not _italic_span(s) for w in _LETTER_RUN.findall(s["text"])},
                  key=lambda w: (-len(w), w))
    for w in runs:
        spots = bare_spots(w, latex)
        if not spots or (w in OPERATORS and re.search(r"\\" + w + r"(?![A-Za-z])", latex)):
            continue
        cmd = _upright_cmd([s for s in text_spans if not _italic_span(s) and w in _LETTER_RUN.findall(s["text"])])
        for s in reversed(spots):
            latex = latex[:s] + "\\" + cmd + "{" + w + "}" + latex[s + len(w):]
        rewrites.append({"kind": cmd, "from": w, "to": "\\" + cmd + "{" + w + "}", "count": len(spots)})
    # single letters the PDF sets only upright in this box (Chen 2022's expectation E, URWPalladioL-Roma)
    single = re.compile(r"(?<![A-Za-z])([A-Za-z])(?![A-Za-z])")
    up = {m.group(1) for s in text_spans if not _italic_span(s) for m in single.finditer(s["text"])}
    it = {m.group(1) for s in text_spans if _italic_span(s) for m in single.finditer(s["text"])}
    for letter in sorted(up - it):
        spots = bare_spots(letter, latex)
        if not spots:
            continue
        if not has_italic:
            notes.append({"kind": "upright-letter-left-no-italic-face", "letter": letter})
            continue
        cmd = _upright_cmd([s for s in text_spans if not _italic_span(s)
                            and any(m.group(1) == letter for m in single.finditer(s["text"]))])
        for s in reversed(spots):
            latex = latex[:s] + "\\" + cmd + "{" + letter + "}" + latex[s + 1:]
        rewrites.append({"kind": cmd + "-letter", "from": letter, "to": "\\" + cmd + "{" + letter + "}", "count": len(spots)})
    # a number and a word keep the space the paper prints: maths mode drops a plain space ('25.698pixels')
    spaced = re.sub(r"(\d)[ \t]+(\\(?:mathrm|mathbf|operatorname)\{[A-Za-z]{2}|[A-Za-z]{2})", r"\1\\ \2", latex)
    if spaced != latex:
        rewrites.append({"kind": "space", "count": len(re.findall(r"\d\\ ", spaced)) - len(re.findall(r"\d\\ ", latex))})
        latex = spaced
    # lowercase Greek the PDF sets only upright (Chen 2023's ω in MinionPro-Regular): LaTeX's \omega is always
    # italic, so it becomes upgreek's \upomega; on the same condition as letters
    for name, chars in GREEK_LOWER.items():
        spots = [m for m in re.finditer(r"\\" + name + r"(?![A-Za-z])", latex)]
        if not spots:
            continue
        pieces = [s for s in text_spans if any(ch in s["text"] for ch in chars)]
        if not pieces or any(_italic_span(s) for s in pieces):
            continue
        if not has_italic:
            notes.append({"kind": "upright-greek-left-no-italic-face", "letter": name})
            continue
        latex = re.sub(r"\\" + name + r"(?![A-Za-z])", lambda m: "\\up" + name, latex)
        rewrites.append({"kind": "upgreek", "from": "\\" + name, "to": "\\up" + name, "count": len(spots)})
    missing = [n for n in dict.fromkeys(numbers)
               if not re.search(r"\\tag\s*\{\s*" + re.escape(n) + r"\s*\}|\(\s*" + re.escape(n) + r"\s*\)", latex)]
    has_number = re.search(r"\\tag\s*\{|\(\s*\d{1,3}[a-z]?\s*\)\s*$", latex.strip())
    if len(missing) == 1 and not has_number:
        latex = latex.rstrip() + r" \tag{" + missing[0] + "}"
        rewrites.append({"kind": "tag", "to": r"\tag{" + missing[0] + "}"})
    elif missing:
        notes.append({"kind": "numbers-not-in-latex", "numbers": missing})
    return latex, rewrites, notes
