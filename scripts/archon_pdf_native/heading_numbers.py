"""A section's number that the reader delivers as a block of its own goes back to its heading."""

from __future__ import annotations

import re

from .common import _block_from_lines
from .heading_styles import is_section_name


# a section's number: '8', '3.2', 'A', 'A.1', 'IV', each with or without a stop. Not three digits: a page or a year
SECTION_NUMBER_RE = re.compile(r"^(?:\d{1,2}(?:\.\d{1,2}){0,3}|[A-Z](?:\.\d{1,2}){0,3}|[IVX]{1,5})\.?$", re.ASCII)
# the space between a section's number and its title, in heights of their words: a quad and less (0.6 to 1.3) in nearly
# every PDF measured. Entries of a contents page stand further from their numbers (2 and more)
NUMBER_GAP = (0.6, 1.5)
HEADING_OVER_BODY = 1.15    # `classify`: a short line set this much larger than the body is a heading
SAME_HEIGHT = 0.03          # words of one font and size differ by no more than rounding
MAX_TITLE_WORDS = 11        # the paragraph layer reads a line of 12 words at most as a heading, the number among them
_SHARED_NAME_RE = re.compile(r"(?i)^(?:references?|reference list|bibliography|literature cited|works cited|abstract|summary)$")


def _all_capitals(title):
    letters = [c for c in title if c.isalpha()]
    return len(letters) >= 4 and sum(c.isupper() for c in letters) >= 0.8 * len(letters)


def _takes_number(title, number):
    """Whether the paragraph layer (`numbered_depth`, `looks_like_title`) still reads the title as a heading with its
    number in front: it opens with a capital, has a word of three letters, and has no other number inside ('5 Yes 3 No'
    is a table's row). The reference list and the abstract are known by their names, which a letter or a Roman numeral
    in front would hide."""
    words = title.split()
    return (title[:1].isupper() and len(words) <= MAX_TITLE_WORDS and re.search(r"[^\W\d_]{3}", title) is not None
            and not any(w.isdigit() for w in words[:-1])
            and (number[0].isdigit() or not _SHARED_NAME_RE.match(title)))


def _on_one_line(a, b):
    return min(a[3], b[3]) - max(a[1], b[1]) >= 0.6 * min(a[3] - a[1], b[3] - b[1])


def join_heading_numbers(blocks, body_size, stats):
    """The blocks, in their order, with each section number that is a block of its own put before the title that begins
    on its line. Without it the ingest takes a lone '8' for the page's printed number and leaves it out of the text,
    and a lone '3.2' is a paragraph of its own. The number is one word, the title the nearest block to its right, the
    two NUMBER_GAP apart, and nothing stands nearer to the number on its left. The title is

    - a `SectionHeader`, and the number is set larger than the body too: a page's number, a footnote's mark, a line's
      number, a table's cell or a piece of an equation is not;
    - a heading with its level, from the outline or the font, and the number is larger than the body or as high as it; or
    - a line of the body's size that reads as a heading by its words alone, in capitals or a section's usual name
      ('Introduction'), the number of the same height, with text above and below them on the page: at the edge of the
      page it may be a running head, and the number the page's."""
    by_page = {}
    for b in blocks:
        if b.lines and b.kind != "Table":
            by_page.setdefault(b.page, []).append(b)
    taken, joined = set(), {}
    for page_blocks in by_page.values():
        firsts = [(b, b.line_geoms()[0]) for b in page_blocks]
        for num in page_blocks:
            text = num.text().strip()
            if num.kind not in ("Text", "SectionHeader") or num.word_count() != 1 or not SECTION_NUMBER_RE.match(text):
                continue
            size = num.median_size()
            right = [(g[2][0], i) for i, (b, g) in enumerate(firsts)
                     if b is not num and g[2][0] >= num.x1 and _on_one_line(num.bbox, g[2])]
            if not right:
                continue
            title, (_key, _words, line, sizes) = firsts[min(right)[1]]
            title_size = sorted(sizes)[len(sizes) // 2]
            gap = line[0] - num.x1
            if id(title) in joined or not NUMBER_GAP[0] <= gap / max(size, title_size) <= NUMBER_GAP[1]:
                continue
            words = title.text().strip()
            if SECTION_NUMBER_RE.match(words.split()[0]) and words[0].isdigit():    # it has its number
                continue
            large, alike = size > HEADING_OVER_BODY * body_size, abs(size - title_size) <= SAME_HEIGHT * title_size
            if title.kind.startswith("Heading"):
                fits = (large or alike) and (text[0].isdigit() or not _SHARED_NAME_RE.match(words))
            elif title.kind == "SectionHeader":
                fits = large and _takes_number(words, text)
            else:
                fits = (title.kind == "Text" and alike and _takes_number(words, text) and _reads_as_heading(words, text)
                        and any(o.y1 <= line[1] for o in page_blocks) and any(o.y0 >= title.y1 for o in page_blocks))
            if not fits:
                continue
            if any(g[2][2] <= num.x0 and num.x0 - g[2][2] < gap and _on_one_line(num.bbox, g[2])
                   for o in page_blocks if o is not num for g in o.line_geoms()):
                continue
            whole = _block_from_lines(num.page, num.line_geoms() + title.line_geoms())
            whole.kind = title.kind
            joined[id(title)] = whole
            taken.add(id(num))
    stats["heading_numbers_joined"] += len(joined)
    return [joined.get(id(b), b) for b in blocks if id(b) not in taken]


def _reads_as_heading(title, number):
    return _all_capitals(title) or (number[0].isdigit() and is_section_name(title))
