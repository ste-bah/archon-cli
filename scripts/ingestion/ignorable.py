"""Characters that matching ignores: the soft hyphen, the zero-width space, non-joiner and joiner, the
word joiner and the BOM. Some publishers print zero-width spaces inside their DOIs, and `pdftotext`
keeps them, so the same DOI does not always have them in the same places in two readings of a page.

Whitespace right after a soft hyphen or a zero-width space is ignored too: it is the line break the PDF
took at the break opportunity that character marks. Whitespace before one is a word space and stays.

The same rule in Rust is `IGNORABLE` and `matched_chars` in crates/archon-docs/src/retrieval_query.rs;
tests/test_locate.py compares the two lists of characters.
"""

# written as code points: the characters themselves are invisible in source
IGNORABLE = "".join(map(chr, (0x00AD, 0x200B, 0x200C, 0x200D, 0x2060, 0xFEFF)))
BREAKS = chr(0x00AD) + chr(0x200B)


def fold_ignorable(s):
    """`s` as matching reads it."""
    if not any(c in s for c in IGNORABLE):
        return s
    out, after_break = [], False
    for c in s:
        if c in IGNORABLE:
            after_break = after_break or c in BREAKS
            continue
        if after_break and c.isspace():
            continue
        after_break = False
        out.append(c)
    return "".join(out)
