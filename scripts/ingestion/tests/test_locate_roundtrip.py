"""locate_roundtrip.py: stored sentences cut back out of their PDFs."""
import unittest

from stand_in import PAGES, CheckCase, document

import locate_roundtrip as check


class RoundTrip(CheckCase):
    script = "locate_roundtrip.py"

    def setUp(self):
        super().setUp()
        self.path = self.pdf("a.pdf")
        self.store = [document(1, self.path)]

    def test_a_faithful_store_passes(self):
        out = self.check(self.store, "--n", "20", code=0)
        self.assertIn("20 sentences (6 different) from 1 of 1 PDF(s); across a page break, drawn again: 0", out)
        self.assertIn("PASS: 20/20 exact, 0.96 needed", out)

    def test_a_word_set_into_the_one_before_it_is_no_fault(self):
        # `pdftotext` gives the logo's raised A as a word of its own that starts inside the L
        pages = [["Every page of the report was set in LATEX by the clerk of the mill,",
                  "and LATEX numbered the tables. The LATEX files went to the printer."]]
        store = [document(1, self.pdf("logo.pdf", pages), pages)]
        self.assertIn("PASS: 20/20 exact", self.check(store, "--n", "20", code=0))

    def test_a_stored_word_that_is_not_on_the_page_turns_the_check_red(self):
        block = self.store[0]["blocks"][0]
        block["slice"] = block["slice"].replace("household", "farmstead")
        out = self.check(self.store, "--n", "20", code=1)
        self.assertIn("the span's text is not among the", out)
        self.assertRegex(out, r"FAIL: 1\d/20 exact")

    def test_a_block_in_the_wrong_place_turns_the_check_red(self):
        self.store[0]["blocks"][0].update(y0=600, y1=650)
        self.assertRegex(self.check(self.store, "--n", "20", code=1), r"FAIL: \d+/20 exact")

    def test_a_box_that_reads_other_words_is_a_problem(self):
        box = {"bbox": [72, 72, 400, 84], "words": PAGES[0][0].split()}
        place = {"pdf": str(self.path), "page": 1, "text": PAGES[0][0], "boxes": [box]}
        self.assertEqual(check.problems(place), [])
        self.assertIn("reads", check.problems({**place, "boxes": [{**box, "bbox": [72, 86, 400, 98]}]})[0])
        self.assertIn("the boxes read", check.problems({**place, "text": PAGES[0][0] + " week"})[0])

    def test_letters_of_a_word_beside_the_box_are_not_its_text(self):
        # a font with tall boxes: the box of the second line reaches into the first, whose words have their middle
        # at 79.4, and `pdftotext` reads every glyph the box touches
        def said(top, words):
            return check.problems({"pdf": str(self.path), "page": 1, "text": " ".join(words),
                                   "boxes": [{"bbox": [72, top, 200, 98], "words": words}]})
        second = "cold week of spring. Each".split()
        self.assertIn("survey", " ".join(check.crop(self.path, 1, [72, 81, 200, 98])))
        self.assertEqual(said(81, second), [])
        self.assertIn("survey", said(76, second)[0], "a box over the first line covers its words")
        self.assertIn("reads", said(81, "cold week of autumn. Each".split())[0])
        self.assertIn("reads", said(81, "cold week of spring. Each answer".split())[0])
        self.assertIn("reads", said(81, "cold week of spring.".split())[0])

    def test_sentences_over_a_page_break_are_not_drawn(self):
        for doc in self.store:
            first, second = [b for b in doc["blocks"] if b["kind"] == "block"]
            end = first["char_end"]
            second.update(chunk_id=first["chunk_id"], char_start=end + 1, char_end=end + 1 + second["char_end"])
            doc["blocks"] = [first, second, {"kind": "sentence", "chunk_id": first["chunk_id"],
                                             "byte_start": end - 30, "byte_end": end + 30, "page": 1}]
        out = self.check(self.store, "--n", "5", code=1)
        self.assertIn("across a page break, drawn again: 30", out)
        self.assertIn("FAIL: only 0 of 5 sentences could be drawn", out)


class Comparison(unittest.TestCase):
    def test_hyphens_at_line_ends(self):
        cases = [("dem- onstrate", "demonstrate", True),
                 ("within- and between-subject", "within- and between-subject", True),
                 ("We dem- onstrate within- and between", "We demonstrate within- and between", True),
                 ("video- based", "video-based", True),
                 ("video- based", "video based", False),
                 ("a b-", "a b", False),
                 ("We dem- onstrate", "We demonstrate it", False)]
        for cropped, stored, want in cases:
            with self.subTest(cropped=cropped, stored=stored):
                self.assertEqual(check.joins_to(cropped.split(), stored.split()), want)

    def test_spaces_and_raw_codes(self):
        self.assertTrue(check.same_span(["(o", "c", ")."], ["(oc)."]))
        self.assertTrue(check.same_span(["(n", "\x15", "31),"], ["(n", "=", "31),"]))
        self.assertFalse(check.same_span(["(n", "\x15", "31),"], ["(n", "=", "32),"]))

    def test_the_crop_stays_clear_of_the_lines_above_and_below(self):
        self.assertEqual(check.crop_rectangle([72.4, 100.4, 200.2, 110.6]), (72, 101, 129, 9))
        self.assertEqual(check.crop_rectangle([72.4, 100.4, 200.2, 103.6]), (72, 100, 129, 4),
                         "a flat box is kept whole")
        self.assertEqual(check.crop_rectangle([100.4, 72.4, 110.6, 200.2]), (101, 71, 9, 131), "vertical text")


if __name__ == "__main__":
    unittest.main()
