"""Broken glyph maps: the glyph-name and encoding tables."""

from __future__ import annotations

import re


# A glyph whose font has no ToUnicode map and no glyph name poppler knows comes out as its raw
# code: a C0 control ('=' as \x15 in MathematicalPi-One) or a private-use code point (σ as U+F073
# in a symbolic TrueType Symbol font). Tab, newline and carriage return are real text.
BAD_GLYPH = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-]")

# Adobe Symbol encoding, 0x20-0xFE (a symbolic TrueType font exposes code c as U+F000 + c)
SYMBOL_ENCODING = dict(zip(range(0x20, 0x41), map(ord, " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅")))
SYMBOL_ENCODING.update(zip(range(0x41, 0x5B), [0x391, 0x392, 0x3A7, 0x394, 0x395, 0x3A6, 0x393, 0x397, 0x399, 0x3D1, 0x39A, 0x39B,
                                               0x39C, 0x39D, 0x39F, 0x3A0, 0x398, 0x3A1, 0x3A3, 0x3A4, 0x3A5, 0x3C2, 0x3A9, 0x39E,
                                               0x3A8, 0x396]))
SYMBOL_ENCODING.update({0x5B: 0x5B, 0x5C: 0x2234, 0x5D: 0x5D, 0x5E: 0x22A5, 0x5F: 0x5F})
SYMBOL_ENCODING.update(zip(range(0x61, 0x7B), [0x3B1, 0x3B2, 0x3C7, 0x3B4, 0x3B5, 0x3C6, 0x3B3, 0x3B7, 0x3B9, 0x3D5, 0x3BA, 0x3BB,
                                               0x3BC, 0x3BD, 0x3BF, 0x3C0, 0x3B8, 0x3C1, 0x3C3, 0x3C4, 0x3C5, 0x3D6, 0x3C9, 0x3BE,
                                               0x3C8, 0x3B6]))
SYMBOL_ENCODING.update({0x7B: 0x7B, 0x7C: 0x7C, 0x7D: 0x7D, 0x7E: 0x223C})
SYMBOL_ENCODING.update(zip(range(0xA1, 0xF0), [
    0x3D2, 0x2032, 0x2264, 0x2044, 0x221E, 0x192, 0x2663, 0x2666, 0x2665, 0x2660, 0x2194, 0x2190, 0x2191, 0x2192, 0x2193,
    0xB0, 0xB1, 0x2033, 0x2265, 0xD7, 0x221D, 0x2202, 0x2022, 0xF7, 0x2260, 0x2261, 0x2248, 0x2026, 0x23D0, 0x23AF, 0x21B5,
    0x2135, 0x2111, 0x211C, 0x2118, 0x2297, 0x2295, 0x2205, 0x2229, 0x222A, 0x2283, 0x2287, 0x2284, 0x2282, 0x2286, 0x2208, 0x2209,
    0x2220, 0x2207, 0xAE, 0xA9, 0x2122, 0x220F, 0x221A, 0x22C5, 0xAC, 0x2227, 0x2228, 0x21D4, 0x21D0, 0x21D1, 0x21D2, 0x21D3,
    0x25CA, 0x27E8, 0xAE, 0xA9, 0x2122, 0x2211, 0x239B, 0x239C, 0x239D, 0x23A1, 0x23A2, 0x23A3, 0x23A7, 0x23A8, 0x23A9, 0x23AA]))
SYMBOL_ENCODING.update(zip(range(0xF1, 0xFF), [0x27E9, 0x222B, 0x2320, 0x23AE, 0x2321, 0x239E, 0x239F, 0x23A0, 0x23A4, 0x23A5,
                                               0x23A6, 0x23AB, 0x23AC, 0x23AD]))
# Adobe's corporate-use code points for the Symbol and TeX extension pieces, whatever the font
ADOBE_PUA = dict(zip(range(0xF8E6, 0xF8FF), [0x23D0, 0x23AF, 0xAE, 0xA9, 0x2122, 0x239B, 0x239C, 0x239D, 0x23A1, 0x23A2,
                                              0x23A3, 0x23A7, 0x23A8, 0x23A9, 0x23AA, 0x23AE, 0x239E, 0x239F, 0x23A0, 0x23A4,
                                              0x23A5, 0x23A6, 0x23AB, 0x23AC, 0x23AD]))
# TeX's sized variants reduce to their base glyph ('summationdisplay' → ∑, 'parenleftBig' → '(')
TEX_SIZE = re.compile(r"(?<=[a-z])(?:big|Big|bigg|Bigg|text|display|wide|wider|widest)$")
GLYPH_EXTRA = {"vextendsingle": "∣", "vextenddouble": "‖", "squaresmallsolid": "▪", "contintegral": "∮",
               "tilde": "˜", "hat": "ˆ", "unionmulti": "⨄", "unionsq": "⨆", "circledot": "⨀", "circleplus": "⨁",
               "circlemultiply": "⨂", "coproduct": "∐", "nequal": "≠", "radicalbt": "√"}
# the glyph list gives the increment and ohm signs for Delta and Omega; in text they are the letters
GLYPH_GREEK = {0x2206: 0x394, 0x2126: 0x3A9}
# names that say nothing about the glyph (a subset's own numbering)
MEANINGLESS_GLYPH = re.compile(r"(?:glyph|cid|gid|index|[A-Za-z])?\d+|\.notdef|\.null")
# the standard Macintosh glyph order (TrueType post table format 1)
MAC_GLYPH_ORDER = (
    ".notdef .null nonmarkingreturn space exclam quotedbl numbersign dollar percent ampersand quotesingle parenleft "
    "parenright asterisk plus comma hyphen period slash zero one two three four five six seven eight nine colon semicolon "
    "less equal greater question at A B C D E F G H I J K L M N O P Q R S T U V W X Y Z bracketleft backslash bracketright "
    "asciicircum underscore grave a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright asciitilde "
    "Adieresis Aring Ccedilla Eacute Ntilde Odieresis Udieresis aacute agrave acircumflex adieresis atilde aring ccedilla "
    "eacute egrave ecircumflex edieresis iacute igrave icircumflex idieresis ntilde oacute ograve ocircumflex odieresis "
    "otilde uacute ugrave ucircumflex udieresis dagger degree cent sterling section bullet paragraph germandbls registered "
    "copyright trademark acute dieresis notequal AE Oslash infinity plusminus lessequal greaterequal yen mu partialdiff "
    "summation product pi integral ordfeminine ordmasculine Omega ae oslash questiondown exclamdown logicalnot radical "
    "florin approxequal Delta guillemotleft guillemotright ellipsis nonbreakingspace Agrave Atilde Otilde OE oe endash "
    "emdash quotedblleft quotedblright quoteleft quoteright divide lozenge ydieresis Ydieresis fraction currency "
    "guilsinglleft guilsinglright fi fl daggerdbl periodcentered quotesinglbase quotedblbase perthousand Acircumflex "
    "Ecircumflex Aacute Edieresis Egrave Iacute Icircumflex Idieresis Igrave Oacute Ocircumflex apple Ograve Uacute "
    "Ucircumflex Ugrave dotlessi circumflex tilde macron breve dotaccent ring cedilla hungarumlaut ogonek caron Lslash "
    "lslash Scaron scaron Zcaron zcaron brokenbar Eth eth Yacute yacute Thorn thorn minus multiply onesuperior twosuperior "
    "threesuperior onehalf onequarter threequarters franc Gbreve gbreve Idotaccent Scedilla scedilla Cacute cacute Ccaron "
    "ccaron dcroat").split()
# Glyphs whose names or CIDs mean nothing, keyed by font family (matched as a suffix of the font
# name, so Elsevier's per-document prefixes 'CxpdnvAdvP4C4E74' match 'AdvP4C4E74') and by the
# glyph's /Differences name, 'cid<n>' in a CID font, 'code<n>' in a simple font without one,
# 'u<XXXX>' for a private-use code point. Every entry was checked against a PDF crop.
GLYPH_TABLE = {
    # Linotype Mathematical Pi (APA journals): the program's own glyph numbers, and the H-names
    ("MathematicalPi-One", "21"): "=", ("MathematicalPi-One", "19"): "×", ("MathematicalPi-One", "14"): ">",
    ("MathematicalPi-One", "17"): "+", ("MathematicalPi-One", "18"): "−", ("MathematicalPi-One", "H11005"): "=",
    ("MathematicalPi-Four", "17"): "+",
    # Elsevier's Advent fonts: Cnn names, whatever code a document gives them
    ("AdvP4C4E74", "C0"): "−", ("AdvP4C4E74", "C2"): "×", ("AdvP4C4E74", "C3"): "*", ("AdvP4C4E74", "C6"): "±",
    ("AdvP4C4E74", "C14"): "°", ("AdvP4C4E74", "C15"): "•", ("AdvP4C4E74", "C21"): "≥", ("AdvP4C4E74", "C24"): "~",
    ("AdvP4C4E74", "C138"): "]",
    ("AdvP4C4E59", "C10"): "Ω", ("AdvP4C4E59", "C19"): "´", ("AdvP4C4E59", "C20"): "ˇ", ("AdvP4C4E59", "C22"): "s",
    ("AdvP4C4E51", "C11"): "α", ("AdvP4C4E51", "C13"): "γ", ("AdvP4C4E51", "C20"): "κ", ("AdvP4C4E51", "C22"): "μ",
    ("AdvP4C4E51", "C28"): "τ",
    ("AdvP4C4E46", "C0"): "(", ("AdvP4C4E46", "C1"): ")",
    ("AdvBMa1", "C1"): "–", ("AdvBMa1", "C30"): "=", ("AdvPSSym", "C211"): "©", ("AdvMacMthSyN", "C0"): "−",
    # STIX calligraphic capitals in the private-use area, alphabetical from U+E22D
    ("STIXMathCalligraphy-Regu", "uE22D"): "𝒜", ("STIXMathCalligraphy-Regu", "uE238"): "ℒ",
    ("STIXMathCalligraphy-Regu", "uE239"): "ℳ", ("STIXMathCalligraphy-Regu", "uE23A"): "𝒩",
    ("STIXMathCalligraphy-Regu", "uE23F"): "𝒮",
    # Calibri's 'ti' ligature; Minion Pro's space in ACM papers; Wingdings' and wasy's check marks
    ("Calibri", "g415"): "ti", ("Calibri-Bold", "g415"): "ti",
    ("MinionPro-Regular", "1"): " ", ("MinionPro-Regular", "code1"): " ",
    ("Wingdings-Regular", "uF0FC"): "✓", ("wasy6", "checked"): "✓",
    # TeX extension pieces with private names
    ("MT2EXA", "SOH"): ")", ("txex-bar", "barex"): "|",
    # MDPI's 'check for updates' badge (Source Sans glyph ids, a = gid 28)
    ("SourceSansRoman-Regular", "gid00030"): "c", ("SourceSansRoman-Regular", "gid00035"): "h",
    ("SourceSansRoman-Regular", "gid00032"): "e", ("SourceSansRoman-Regular", "gid00038"): "k",
    ("SourceSansRoman-Regular", "gid00001"): " ", ("SourceSansRoman-Regular", "gid00033"): "f",
    ("SourceSansRoman-Regular", "gid00042"): "o", ("SourceSansRoman-Regular", "gid00045"): "r",
    ("SourceSansRoman.613wght", "gid00001"): " ",
    ("SourceSansRoman-Bold", "gid00048"): "u", ("SourceSansRoman-Bold", "gid00043"): "p",
    ("SourceSansRoman-Bold", "gid00031"): "d", ("SourceSansRoman-Bold", "gid00028"): "a",
    ("SourceSansRoman-Bold", "gid00047"): "t", ("SourceSansRoman-Bold", "gid00032"): "e",
    ("SourceSansRoman-Bold", "gid00046"): "s",
    # keys under the 5-character threshold, each crop read again in every document it
    # occurs in.
    ("AdvBMa1", "C27"): "+", ("AdvBMa1", "C29"): "×", ("AdvDM5", "C21"): ">", ("AdvMacMthSyN", "C138"): "]",
    ("AdvP4C4E40", "C10"): "Ω", ("AdvP4C4E46", "C2"): "[", ("AdvP4C4E46", "C8"): "{", ("AdvP4C4E46", "C9"): "}",
    ("AdvP4C4E46", "C18"): "(", ("AdvP4C4E46", "C19"): ")", ("AdvP4C4E51", "C12"): "β", ("AdvP4C4E51", "C15"): "ϵ",
    ("AdvP4C4E5E", "C23"): "å", ("AdvP4C4E74", "C1"): "·", ("AdvP4C4E74", "C20"): "≤", ("AdvPSSym", "C210"): "®",
    ("AdvPS_TINR", "C143"): "ë", ("AdvPS_TINR", "C216"): "é", ("AdvPS_TINR", "C252"): "ü",
    ("Calibri", "g332"): "ft", ("Calibri", "g425"): "tt", ("Calibri", "g427"): "tti", ("Calibri-Bold", "g425"): "tt",
    ("Cambria", "g976"): "f", ("F67", "a31"): "ffl", ("CIDFont+F8", "uF0B7"): "•",
    # MathType's extension font names its pieces after control characters (Gao 2025)
    ("MT2EXA", "STX"): "[", ("MT2EXA", "ETX"): "]", ("MT2EXA", "DLE"): "(", ("MT2EXA", "DC1"): ")",
    ("MT2EXA", "DC2"): "(", ("MT2EXA", "DC3"): ")", ("MT2EXA", "DC4"): "[", ("MT2EXA", "NAK"): "]",
    ("MathPackTen", "afii9835"): "θ", ("MathematicalPi-One", "H11021"): "<", ("MinionMathSymbols", "equals"): "=",
    ("MinionPro-Regular", "27"): ":", ("MinionPro-Regular", "code27"): ":",
    ("STIXMathCalligraphy-Regu", "uE230"): "𝒟", ("STIXMathCalligraphy-Regu", "uE232"): "ℱ",
    ("Wingdings", "envelopeback"): "✉",
}


def glyph_char(name):
    """The character a glyph name stands for: the Adobe Glyph List (MuPDF's), with TeX's sized
    variants reduced to their base and a few TeX names the list lacks; None when unknown or when
    the name is a bare number ('C22', 'glyph00086'). A name is also read up to its first period, as
    the Adobe Glyph List specification says (txexs 'summationtext.1' is ∑)."""
    import pymupdf  # noqa: PLC0415 — the hybrid engine has it
    if not name or MEANINGLESS_GLYPH.fullmatch(name):
        return None
    base = name.split(".", 1)[0]
    for n in dict.fromkeys((name, TEX_SIZE.sub("", name), re.sub(r"(?<=[A-Za-z])1$", "", name),
                            base, TEX_SIZE.sub("", base))):
        if not n or MEANINGLESS_GLYPH.fullmatch(n):
            continue
        if n in GLYPH_EXTRA:
            return GLYPH_EXTRA[n]
        u = pymupdf.mupdf.fz_unicode_from_glyph_name(n)
        if _plain_char(u):
            return chr(GLYPH_GREEK.get(u, u))
    return None


def map_adobe_pieces(text):
    """`text` with Adobe's extension pieces (U+F8E6-F8FE) read by code alone, and the code points
    mapped: their meaning does not depend on the font."""
    codes = [ord(c) for c in text if ord(c) in ADOBE_PUA]
    if not codes:
        return text, []
    return "".join(chr(ADOBE_PUA.get(ord(c), ord(c))) for c in text), codes


def _plain_char(u):
    """A code point that is real text: not a control, private use, U+FFFD or a noncharacter."""
    return u >= 0x20 and not 0x7F <= u < 0xA0 and not 0xE000 <= u <= 0xF8FF and u != 0xFFFD and u & 0xFFFE != 0xFFFE


def _pdf_differences(doc, xref):
    """code -> glyph name from a font dictionary's /Encoding /Differences."""
    try:
        kind, val = doc.xref_get_key(xref, "Encoding")
        if kind == "xref":
            val = doc.xref_object(int(val.split()[0]))
    except Exception:  # noqa: BLE001
        return {}
    m = re.search(r"/Differences\s*\[(.*?)\]", val or "", re.S)
    out, code = {}, 0
    for tok in re.findall(r"\d+|/[^\s/\[\]()<>]+", m.group(1) if m else ""):
        if tok[0] == "/":
            out[code] = tok[1:]
            code += 1
        else:
            code = int(tok)
    return out


def font_characters(doc, xref):
    """The characters the glyph names of a font stand for: the names of its /Differences and, when the font is in the
    PDF, those of its program."""
    import pymupdf  # noqa: PLC0415
    names = set(_pdf_differences(doc, xref).values())
    try:
        buf = doc.extract_font(xref)[3]
        program = pymupdf.Font(fontbuffer=buf) if buf else None
        names.update(pymupdf.mupdf.fz_get_glyph_name2(program.this, gid) for gid in range(program.glyph_count if program else 0))
    except Exception:  # noqa: BLE001, S110 — a font program that cannot be read names nothing
        pass
    return {c for c in map(glyph_char, names) if c}


def _pair_word(text, inside):
    """Poppler's characters of one word paired with MuPDF's characters in its box (ordered along
    the text direction): every character when the counts meet (MuPDF's spaces dropped if that is
    what makes them meet), else the bad characters alone when those counts meet. Returns
    (pairs, whole_word) or (None, False)."""
    solid = [c for c in inside if c[1] != 32]
    for seq in (inside, solid):
        if len(seq) == len(text):
            return list(zip(range(len(text)), seq)), True
    bad_at = [i for i, ch in enumerate(text) if BAD_GLYPH.match(ch)]
    bad_chars = {text[i] for i in bad_at}
    mu = [c for c in inside if not _plain_char(c[1]) or chr(c[1]) in bad_chars]
    if bad_at and len(mu) == len(bad_at):
        return list(zip(bad_at, mu)), False
    return None, False


def _decode_standard_order(text):
    """A word from a TrueType font without a text map, read through the standard glyph order
    (glyph id = code: '8QVHHQ' → 'Unseen'); None when a code falls outside it."""
    out = []
    for ch in text:
        n = ord(ch)
        c = " " if n == 3 else (glyph_char(MAC_GLYPH_ORDER[n]) if 3 < n < len(MAC_GLYPH_ORDER) else None)
        if c is None:
            return None
        out.append(c)
    return "".join(out)
