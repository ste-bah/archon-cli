"""random_sentence_check.py: sentences of the PDFs looked up in the store."""
import random
import unittest
from unittest import mock

from stand_in import PAGES, CheckCase, document

import random_sentence_check as check
from store_reader import Document

# the sentence of page 1 that follows another and is long enough to be drawn
DRAWN = "Each answer came back with a short note about the harvest and the state of the mill road."


class RandomSentences(CheckCase):
    script = "random_sentence_check.py"

    def setUp(self):
        super().setUp()
        self.path = self.pdf("a.pdf")
        self.store = [document(1, self.path)]

    def location(self):
        return next(loc for loc in self.store[0]["locations"] if loc["source_span"] == DRAWN)

    def test_a_faithful_store_passes(self):
        out = self.check(self.store, "--n", "12", code=0)
        self.assertIn("PASS: 12/12 good (12 exact, 0 stepped), 0.95 needed", out)
        self.assertIn(f"p1: exact on p1 | {DRAWN[:70]}", out)

    def test_each_fault_of_one_stored_sentence_turns_the_check_red(self):
        faults = {"fuzzy on p1": {"verdict": "fuzzy"},
                  "exact on p2": {"fragments": [{"page": 2, "bbox": [0, 0, 1, 1]}]},
                  "exact on p1, no box": {"fragments": [{"page": 1, "bbox": None}]},
                  "not found": {"source_span": "The text was lost."}}
        for said, fault in faults.items():
            with self.subTest(said=said):
                self.store = [document(1, self.path)]
                self.location().update(fault)
                out = self.check(self.store, "--n", "12", code=1)
                self.assertIn(f"BAD a.pdf p1: {said} | {DRAWN[:70]}", out)
                self.assertRegex(out, r"FAIL: \d+/12 good")

    def test_a_stepped_match_is_good_and_counted_apart(self):
        self.location().update(verdict="stepped", steps_over=[
            {"page": 1, "tags": ["4", "5"], "bbox": [72, 90, 300, 110]},
            {"page": 1, "tags": [], "bbox": [72, 120, 300, 140]}])
        out = self.check(self.store, "--n", "12", code=0)
        self.assertIn("stepped on p1, stepping over (4), (5) on p1; unnumbered [72, 120, 300, 140] on p1", out)
        self.assertRegex(out, r"PASS: 12/12 good \(\d+ exact, [1-9]\d* stepped\)")

    def test_min_is_the_share_needed(self):
        self.location().update(verdict="fuzzy")
        self.assertIn("0.10 needed", self.check(self.store, "--n", "12", "--min", "0.1", code=0))

    def test_a_pdf_without_sentences_fails(self):
        out = self.check([document(1, self.pdf("b.pdf", [["Plate 1"]]))], code=1)
        self.assertIn("FAIL: only 0 of 60 sentences could be drawn from 1 PDF(s)", out)

    def test_an_answer_without_a_verdict_is_an_error(self):
        for loc in self.store[0]["locations"]:
            del loc["verdict"]
        self.assertIn("cannot read verify-quote's answer", self.check(self.store, code=2))


class Draw(unittest.TestCase):
    def draw(self, pages):
        with mock.patch.object(check, "page_texts", return_value=pages), mock.patch.object(check, "source_pdf"):
            return check.draw([Document("doc-1", "Ingested", "a.pdf")], 3, random.Random(1))

    def test_a_sentence_on_two_pages_is_not_drawn(self):
        page = "\n".join(PAGES[0])
        self.assertEqual(len(self.draw([page])[0]), 3)
        draws, again = self.draw([page, page])
        self.assertEqual((draws, again["on more than one page"]), ([], 60))

    def test_a_sentence_with_a_raw_glyph_code_is_not_drawn(self):
        page = "\n".join(PAGES[0]).replace("short note", "short\x15note").replace("Nobody", "nobody")
        draws, again = self.draw([page])
        self.assertEqual((draws, again["raw glyph code"]), ([], 60))

    def test_text_around_a_number_on_a_line_of_its_own_is_not_drawn(self):
        # the number of a code line in the margin, which `pdftotext` sets between the text and the code
        listing = ("The macro is short. First we redefine the command itself so that it opens a group:\n"
                   "{}\n\\def\\marginpar of the class, which closes the group again after the note is set.\n")
        draws, again = self.draw([listing.format("in line 41 of")])
        self.assertEqual((len(draws), again["a number alone on its line"]), (3, 0))
        for number in ("41", " 41 ", "\n41\n"):
            with self.subTest(number=number):
                draws, again = self.draw([listing.format(number)])
                self.assertEqual((draws, again["a number alone on its line"]), ([], 60))

    def test_text_that_runs_into_a_new_paragraph_is_not_drawn(self):
        # a heading, a caption or a table has no full stop, so the text after it looks like the same sentence
        page = ("The form is short. Please send the filled form to the clerk of the mill by post or by messenger{}"
                "he survey of the valley was read aloud to everybody in the town hall on the first day of spring.\n")
        reason = "runs into a new paragraph"
        for gap, drawn in (("\n\nT", 0), ("\n \n  T", 0), ("\n\n\nÉ", 0),
                           ("\nT", 3), ("\n\nt", 3), ("\n\n(2)\n\nt", 3)):
            with self.subTest(gap=gap):
                draws, again = self.draw([page.format(gap)])
                self.assertEqual((len(draws), again[reason]), (drawn, 0 if drawn else 60))


if __name__ == "__main__":
    unittest.main()
