"""A section's number that the reader delivers as a block of its own: it goes back to its heading, and no other lone
number does.

Runs with pytest or with the standard library alone, and needs neither poppler nor PyMuPDF: the blocks are made here,
as the readers deliver them, and go through the whole pipeline.

  python scripts/tests/test_pdf_native_heading_numbers.py
"""

import contextlib
import html
import importlib
import importlib.util
import io
import re
import unittest
from collections import Counter
from pathlib import Path

SIDECAR = Path(__file__).resolve().parents[1] / "archon_pdf_native_sidecar.py"
BODY, LARGE = 9.0, 13.0    # heights of the words


def load_package():
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return [importlib.import_module(f"archon_pdf_native.{name}") for name in ("output", "model")]


output, model = load_package()


def block(x, y, size, *lines):
    """A block at (x, y): its lines of words, each `size` high and half as wide per character."""
    b = model.RawBlock(0)
    for i, line in enumerate(lines):
        at = x
        for word in line.split():
            width = 0.5 * size * len(word)
            b.add_word(word, at, y + 1.2 * size * i, at + width, y + 1.2 * size * i + size, size, i)
            at += width + 0.3 * size
    return b


def prose(x, y):
    return block(x, y, BODY, "The text of the section runs on over the width of", "its column and it ends here with a full stop.")


def after(b, size, gap=1.2):
    """Where a title begins whose number is `b`, `gap` heights further right."""
    return b.x1 + gap * size


class HeadingNumbers(unittest.TestCase):
    def leaves(self, blocks, engine="tsv", outline=None):
        """[(kind, text)] of the page, with prose above and below the blocks."""
        around = [prose(72, 100), prose(72, 130), *blocks, prose(72, 500), prose(72, 530)]
        with contextlib.redirect_stderr(io.StringIO()):
            tree = output.run_pipeline({0: (612.0, 792.0)}, around, engine, outline=outline)
        return [(b["block_type"], html.unescape(re.sub(r"<[^>]*>", "", b["html"]))) for b in tree["children"][0]["children"]]

    def numbered(self, number, *title, size=LARGE, title_size=None, gap=1.2, x=72, **kwargs):
        num = block(x, 300, size, number)
        return self.leaves([num, block(after(num, size, gap), 300, title_size or size, *title)], **kwargs)

    def stays(self, leaves, number):
        self.assertIn(number, [text for _kind, text in leaves], leaves)

    def test_a_number_before_a_heading_is_part_of_it(self):
        for number in ("8", "8.", "12", "3.2", "3.2.1", "A", "A.1", "IV", "IV."):
            leaves = self.numbered(number, "Methods and Materials")
            self.assertIn(("SectionHeader", f"{number} Methods and Materials"), leaves)
            self.assertNotIn(number, [text for _kind, text in leaves])

    def test_a_title_over_two_lines_keeps_its_number(self):
        leaves = self.numbered("8", "CCS CONCEPTS AND USER-DEFINED", "KEYWORDS")
        self.assertIn(("SectionHeader", "8 CCS CONCEPTS AND USER-DEFINED KEYWORDS"), leaves)

    def test_the_number_may_come_after_its_title_or_with_a_block_between(self):
        num = block(330, 300, LARGE, "3")
        title = block(after(num, LARGE), 300, LARGE, "Modifications")
        for order in ([title, num], [num, block(330, 340, BODY, "A short paragraph of some words."), title]):
            self.assertIn(("SectionHeader", "3 Modifications"), self.leaves(order))

    def test_a_number_in_another_font_than_its_title(self):
        # the box of a title in another font, or with a lowered letter, is not the number's
        self.assertIn(("SectionHeader", "2.1 Driver for TEX"), self.numbered("2.1", "Driver for TEX", title_size=LARGE * 0.8))

    def test_a_heading_of_the_bodys_size_takes_a_number_of_its_size(self):
        self.assertIn(("Text", "2 TEMPLATE OVERVIEW"), self.numbered("2", "TEMPLATE OVERVIEW", size=BODY))
        self.assertIn(("Text", "I. INTRODUCTION"), self.numbered("I.", "INTRODUCTION", size=BODY))
        self.assertIn(("Text", "1 Introduction"), self.numbered("1", "Introduction", size=BODY))

    def test_a_number_of_the_bodys_size_beside_a_larger_heading_stays_apart(self):
        # a page's number, a line's number in the margin, a footnote's mark, the last word of the column on the left
        for size in (BODY, BODY * 0.7):
            num = block(72, 302, size, "8")
            self.stays(self.leaves([num, block(after(num, LARGE), 300, LARGE, "Methods and Materials")]), "8")

    def test_a_number_above_or_below_a_heading_stays_apart(self):
        for y in (280, 320):
            self.stays(self.leaves([block(72, y, LARGE, "8"), block(88, 300, LARGE, "Methods and Materials")]), "8")

    def test_a_number_before_text_that_is_no_heading_stays_apart(self):
        # a table's row, a numbered line of code or of a manuscript, a piece of an equation
        for text in ("Yes and no", "return the value of x", "x + y", "The line of a manuscript goes on to its end."):
            self.stays(self.numbered("8", text, size=BODY), "8")

    def test_a_number_far_from_the_title_stays_apart(self):
        # a contents page, a table's columns, the other column of the page
        self.stays(self.numbered("8", "Methods and Materials", gap=2.2), "8")
        self.stays(self.numbered("8", "Methods and Materials", gap=6), "8")
        self.stays(self.numbered("8", "Methods and Materials", gap=0.3), "8")

    def test_a_number_nearer_to_what_stands_before_it_stays_apart(self):
        # the end of the left column's line, and the heading of the right column at its height
        left = block(72, 300, LARGE, "Answer")
        num = block(left.x1 + 8, 300, LARGE, "8")
        self.stays(self.leaves([left, num, block(after(num, LARGE), 300, LARGE, "Methods and Materials")]), "8")

    def test_a_title_that_has_its_number_takes_no_other(self):
        for engine, outline in (("tsv", None), ("hybrid", [(1, "Latin Modern fonts", 1)])):
            self.stays(self.numbered("1", "4 Latin Modern fonts", engine=engine, outline=outline), "1")

    def test_a_number_at_the_edge_of_the_page_before_a_line_of_the_bodys_size_stays_apart(self):
        # a running head or foot beside the page's number, or beside its section's
        numbers = importlib.import_module("archon_pdf_native.heading_numbers")
        for y, joins in ((50, 0), (200, 1), (600, 0)):
            num = block(72, y, BODY, "12")
            blocks = [prose(72, 100), num, block(after(num, BODY), y, BODY, "TEMPLATE OVERVIEW"), prose(72, 500)]
            for b in blocks:
                b.kind = "Text"
            self.assertEqual(len(numbers.join_heading_numbers(blocks, BODY, Counter())), 4 - joins, y)

    def test_what_is_no_section_number_stays_apart(self):
        # the last is a line number of a listing in Devanagari digits, whose words are higher than the text
        for number in ("128", "1998", "3.2.1.4.5", "B2", "(8)", "x", "\u0967\u0967"):
            self.stays(self.numbered(number, "Methods and Materials"), number)

    def test_a_title_that_its_number_would_hide_from_the_paragraph_layer_stays_as_it_is(self):
        # with a number in front these lines are read as a table's row or a list's item, and no heading would be left
        for number, title in (("2", "calculator"), ("2", "Version 3 for beginners"), ("2", "Word " * 12), ("VI", "REFERENCES"),
                              ("A", "Bibliography")):
            leaves = self.numbered(number, title)
            self.stays(leaves, number)
            self.assertIn(title.strip(), [text for _kind, text in leaves])
        self.assertIn(("SectionHeader", "6 REFERENCES"), self.numbered("6", "REFERENCES"))

    def test_a_heading_the_outline_names_takes_its_number_whatever_its_first_letter(self):
        # the outline decides that the line is a heading, and the paragraph layer takes its level as set
        leaves = self.numbered("2.5", "calculator", engine="hybrid", outline=[(1, "calculator", 1)])
        self.assertIn(("Heading1", "2.5 calculator"), leaves)


if __name__ == "__main__":
    unittest.main()
