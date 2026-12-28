"""Running heads: what is dropped outside the top and bottom bands of the page, and what is not.

Runs with pytest or with the standard library alone, and needs neither poppler nor PyMuPDF: the blocks are made here,
as the readers deliver them.

  python scripts/tests/test_pdf_native_running_heads.py
"""

import contextlib
import html
import importlib
import importlib.util
import io
import re
import unittest
from pathlib import Path

SIDECAR = Path(__file__).resolve().parents[1] / "archon_pdf_native_sidecar.py"
W, H = 612.0, 792.0        # the bands: above y 47.5 and below y 728.6
HEAD, FOOT = 30, 750       # tops of a line inside them
BODY, LARGE = 9.0, 13.0    # heights of the words


def load_package():
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return [importlib.import_module(f"archon_pdf_native.{name}") for name in ("output", "postprocess", "model")]


output, postprocess, model = load_package()


def block(page, x, y, text, size=BODY):
    """One printed line at (x, y) of a page counted from 1, each word `size` high and half as wide per character."""
    b = model.RawBlock(page - 1)
    for word in text.split():
        b.add_word(word, x, y, x + 0.5 * size * len(word), y + size, size, 0)
        x += 0.5 * size * len(word) + 0.3 * size
    return b


def turned(page, x, y, text, size=BODY):
    """A line turned by a quarter, as on a page set across: its words stand above each other."""
    b = model.RawBlock(page - 1)
    for i, word in enumerate(text.split()):
        b.add_word(word, x, y, x + size, y + 0.5 * size * len(word), size, i)
        y += 0.5 * size * len(word) + 0.3 * size
    return b


def prose(page, y=600):
    """Two lines of text, not the same on any two pages."""
    word = "abcdefghijklmnopqrstuvwxyz"[page] * 4
    return [block(page, 72, 70, f"The {word} text of this page begins below its head."),
            block(page, 72, y + page, f"And the {word} text ends here, with a full stop.")]


class RunningHeads(unittest.TestCase):
    def kept(self, pages, blocks):
        """[(page, text)] of what is left of the blocks on a document of `pages` pages of prose."""
        dims = {p: (W, H) for p in range(pages)}
        around = [b for p in range(1, pages + 1) for b in prose(p)]
        left = postprocess.strip_running_heads(around + blocks, dims)
        ours = {id(b) for b in blocks}
        for b in around:
            self.assertIn(id(b), {id(o) for o in left}, b.text())
        return [(b.page + 1, b.text()) for b in left if id(b) in ours]

    # the band rule

    def test_a_head_of_digits_takes_no_number_from_the_body(self):
        heads = [block(p, 500, HEAD, f"3.{p}") for p in (2, 3, 4)]
        body = [block(2, 72, 300, "3.2", LARGE), block(3, 200, 330, "0.5"), block(3, 260, 330, "1.7"),
                block(4, 520, 410, "4.1")]          # a section's number, a table's values, an equation's number
        self.assertEqual(self.kept(6, heads + body), [(2, "3.2"), (3, "0.5"), (3, "1.7"), (4, "4.1")])

    def test_the_number_of_a_section_is_back_with_its_heading(self):
        blocks = [b for p in range(1, 5) for b in prose(p)] + [block(p, 500, HEAD, f"3.{p}") for p in (2, 3, 4)]
        number = block(2, 72, 300, "3.2", LARGE)
        blocks += [number, block(2, number.x1 + 1.2 * LARGE, 300, "Methods and Materials", LARGE)]
        with contextlib.redirect_stderr(io.StringIO()):
            tree = output.run_pipeline({p: (W, H) for p in range(4)}, blocks, "tsv")
        leaves = [(b["block_type"], html.unescape(re.sub(r"<[^>]*>", "", b["html"])))
                  for page in tree["children"] for b in page["children"]]
        self.assertIn(("SectionHeader", "3.2 Methods and Materials"), leaves)
        self.assertNotIn("3.3", [text for _kind, text in leaves])

    def test_a_heading_that_the_running_head_repeats_stays(self):
        heads = [block(p, 250, HEAD, "BASIC USAGE") for p in (3, 4, 5)]
        heads += [block(p, 250, HEAD, "4 Results") for p in (6, 7, 8)]
        body = [block(2, 72, 300, "Basic Usage", LARGE), block(5, 72, 400, "4 Results", LARGE)]
        self.assertEqual(self.kept(8, heads + body), [(2, "Basic Usage"), (5, "4 Results")])

    def test_a_head_at_the_rim_of_the_band_goes_on_every_page(self):
        # its letters reach higher on some pages: inside the band there, just below it on the others
        self.assertEqual(self.kept(9, [block(p, 250, 46.9 if p < 5 else 48.1, "Results") for p in range(2, 8)]), [])

    def test_a_publishers_mark_goes_and_the_pages_number_stays(self):
        blocks = [block(p, 500, FOOT, "1 3") for p in range(1, 5)] + [block(p, 72, FOOT, str(p)) for p in range(1, 5)]
        self.assertEqual(self.kept(4, blocks), [(p, str(p)) for p in range(1, 5)])

    def test_the_head_of_a_page_set_across_goes(self):
        feet = [block(p, 250, FOOT, f"Part B – Page {p} of 9") for p in range(1, 9)]
        self.assertEqual(self.kept(9, feet + [turned(9, 20, 250, "Part B – Page 9 of 9")]), [])
        # in the middle of the page a turned line is a label of a figure or a table
        self.assertEqual(len(self.kept(9, feet + [turned(9, 300, 250, "Part B – Page 9 of 9")])), 1)
        # a turned mark without a word in the margin is an axis's
        marks = [block(p, 250, FOOT, f"a {p}") for p in range(1, 5)]
        self.assertEqual(len(self.kept(9, marks + [turned(9, 20, 250, "a 1")])), 1)

    def test_a_short_text_at_one_height_on_half_of_the_pages_goes(self):
        # the author's name at the foot of every slide and in the bar beside the text
        foot = [block(p, 72, FOOT, "Author Name") for p in range(1, 7)]
        self.assertEqual(self.kept(6, foot + [block(p, 500, 300, "Author Name") for p in range(2, 6)]), [])
        # on fewer pages it is the text's
        self.assertEqual(len(self.kept(6, foot + [block(p, 500, 300, "Author Name") for p in (1, 4)])), 2)

    # the repeat rule

    def test_a_stamp_at_one_height_on_every_page_goes(self):
        stamps = [block(p, 72, 688, f"Downloaded by a library on 3 May 2021, page {p + 110}") for p in range(1, 7)]
        stamps += [turned(p, 20, 300, "Author Manuscript of 2021") for p in range(1, 7)]
        self.assertEqual(self.kept(6, stamps), [])

    def test_a_phrase_at_different_heights_stays(self):
        # a manual's 'Values for this option', a medicine in each chart, a change log's 'Fixed bugs.'
        phrases = [block(p, 72, 150 + 40 * p, "Values for this option:") for p in range(1, 7)]
        self.assertEqual(len(self.kept(6, phrases)), 6)

    def test_a_row_at_one_height_with_other_numbers_stays(self):
        rows = [block(p, 72, 300, f"N = {7 * p * p} healthy adults") for p in range(1, 7)]
        self.assertEqual(len(self.kept(6, rows)), 6)

    def test_the_papers_title_stays_when_it_is_also_the_running_head(self):
        # the left and the right pages' heads of a short paper: the title on two pages only, beside the one that all have
        name = "Proceedings of the Meeting, June 2021"
        heads = [block(p, 72 if p % 2 == 0 else 400, 63, name) for p in range(2, 7)]
        heads += [block(p, 72, 63, "The Title of the Paper") for p in (3, 5)]
        self.assertEqual(self.kept(6, [block(1, 150, 84, "The Title of the Paper", LARGE)] + heads),
                         [(1, "The Title of the Paper")])

    # a body line that reaches into the band with the form of a head or foot

    def test_a_line_of_the_body_in_the_band_stays(self):
        # the foot 'Section 7.1' at one height on four pages, and once a line of the text runs down to the band
        blocks = [block(p, 72, FOOT, f"Section 7.{p}") for p in (1, 2, 3, 4)]
        blocks += [block(6, 72, 735, "Section 8.9"), block(7, 72, 760, "Section 9.4")]
        self.assertEqual(self.kept(8, blocks), [(6, "Section 8.9"), (7, "Section 9.4")])

    def test_a_head_set_at_another_height_on_one_page_goes(self):
        # the first page of a paper has its head lower, with the same words; the numbers go with the pages
        blocks = [block(p, 72, HEAD, "Monthly Notices 12 (2020)") for p in (2, 3, 4)]
        blocks += [block(1, 72, HEAD + 10, "Monthly Notices 12 (2020)")]
        blocks += [block(p, 72, FOOT if p < 4 else FOOT + 12, f"Page {p} of 9") for p in (1, 2, 3, 4)]
        self.assertEqual(self.kept(8, blocks), [])

    def test_a_foot_keeps_its_place_on_a_page_of_another_size(self):
        blocks = [block(p, 72, FOOT, f"Section 7.{p * p}") for p in (1, 2, 3)]
        blocks += [block(4, 72, FOOT - 200, "Section 7.8")]
        dims = {**{p: (W, H) for p in range(8)}, 3: (H, H - 200)}
        self.assertEqual(postprocess.strip_running_heads(blocks, dims), [])


if __name__ == "__main__":
    unittest.main()
