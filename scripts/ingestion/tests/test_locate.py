"""locate.py: matching a stored span with the words of a page, and the boxes it gives."""
import json
import re
import unittest
from pathlib import Path

from stand_in import LEFT, PAGES, CheckCase, document, top

import locate
from ignorable import IGNORABLE, fold_ignorable

Z = chr(0x200B)   # the zero-width space, as a code point: the character is invisible in source
RETRIEVAL_QUERY = Path(__file__).resolve().parents[3] / "crates/archon-docs/src/retrieval_query.rs"


def match(stored, page):
    return locate.match_words(stored, [{"text": t} for t in page])


class Matching(unittest.TestCase):
    def test_cases(self):
        cases = {
            "plain words": (["b", "c"], ["a", "b", "c"], [1, 2]),
            "another word": (["a", "c"], ["a", "b"], None),
            "a ligature in the store": (["is", "de\ufb01ned"], ["is", "defined"], [0, 1]),
            "a ligature on the page, across a hyphen": (["reflective"], ["x", "re-", "\ufb02ective"], [1, 2]),
            "folding does not match another word": (["de\ufb01ned"], ["refined"], None),
            "an entity in the store": (["R&amp;D"], ["R&D"], [0]),
            "a line-end hyphen": (["analysis"], ["analy-", "sis"], [0, 1]),
            "a subscript printed as a word of its own": (["(oc)."], ["(o", "c", ")."], [0, 1, 2]),
            "a raw code for one character": (["(n", "=", "31),"], ["(n", "\x15", "31),"], [0, 1, 2]),
            "a raw code for a space": (["ACM", "Reference"], ["ACM\x01Reference"], [0]),
            "a raw code for an accent": (["Jaušovec", "&"], ["Jau\x02", "sovec", "&"], [0, 1, 2]),
            "an accent that is a word of its own": (["Scheffé-tests"], ["Scheff", "\x02e", "-tests"], [0, 1, 2]),
            "zero-width spaces in other places": ([f"doi.{Z}org/{Z}10"], [f"{Z}doi.org/{Z}{Z}10"], [0]),
            "a word of zero-width characters only": (["see", "below"], ["see", Z, "below"], [0, 2]),
            "another number after a zero-width space": ([f"10.{Z}1007"], ["10.1008"], None),
        }
        for name, (stored, page, want) in cases.items():
            with self.subTest(name):
                self.assertEqual(match(stored, page), want)

    def test_a_raw_code_stands_for_at_most_two_characters(self):
        self.assertTrue(locate.same("Cogni\x02ve", "Cognitive"))
        self.assertTrue(locate.same("\uf073", "σ"))
        self.assertFalse(locate.same("\x15", "abc"))
        self.assertFalse(locate.same("x\x15y", "x=z"))
        self.assertFalse(locate.same("Cafe", "Café"), "accents are compared where there is no raw code")

    def test_the_ignorable_characters_are_the_ones_archon_ignores(self):
        source = RETRIEVAL_QUERY.read_text(encoding="utf-8")
        listed = re.search(r"const IGNORABLE: \[char; \d+\] = \[(.*?)\]", source, re.S).group(1)
        self.assertEqual([chr(int(h, 16)) for h in re.findall(r"\\u\{([0-9A-Fa-f]+)\}", listed)], list(IGNORABLE))
        self.assertEqual(fold_ignorable(f"10.{Z} 1007 {Z}x"), "10.1007 x")


class Boxes(unittest.TestCase):
    def boxes(self, *words):
        return [b["words"] for b in locate.line_boxes([dict(zip(("x0", "y0", "x1", "y1", "text"), w)) for w in words])]

    def test_a_word_set_into_the_one_before_it_stays_on_its_line(self):
        # the words of TeX's logo as `pdftotext` boxes them in 10 point: the A starts 3.6 points inside the L
        self.assertEqual(self.boxes((72, 100, 88, 108.9, "for"), (91.4, 100, 97.6, 108.9, "L"), (94, 100, 100.5, 106.2, "A"),
                                    (99.1, 102.1, 117, 111, "TEX")), [["for", "L", "A", "TEX"]])

    def test_the_next_line_is_a_box_of_its_own(self):
        # one word a line, in boxes tall enough to overlap: straight below, and a little to the right
        self.assertEqual(self.boxes((72, 100, 110, 114, "harvest"), (72, 110, 100, 124, "mill"), (78, 120, 99, 134, "road")),
                         [["harvest"], ["mill"], ["road"]])


class Spans(CheckCase):
    script = "locate.py"

    def setUp(self):
        super().setUp()
        self.store = [document(1, self.pdf("a.pdf"))]
        self.text = " ".join(PAGES[0])

    def locate(self, start, end, *more, code=0):
        return self.check(self.store, "--doc", self.store[0]["id"], "--chunk", "chunk-1-1",
                          "--start", str(start), "--end", str(end), *more, code=code)

    def test_a_sentence_over_two_lines_has_two_boxes(self):
        start = self.text.index("Each answer")
        place = json.loads(self.locate(start, self.text.index(" Nobody"), "--json"))
        self.assertEqual((place["page"], place["rotation"], place["match_scope"]), (1, 0, "blocks"))
        self.assertEqual([" ".join(b["words"]) for b in place["boxes"]],
                         ["Each answer came back with a short note about the",
                          "harvest and the state of the mill road."])
        second = place["boxes"][1]["bbox"]
        self.assertAlmostEqual(second[0], LEFT, delta=1)
        self.assertAlmostEqual(second[1], top(2), delta=4)
        self.assertLess(second[3] - second[1], 14)

    def test_a_span_without_a_place_is_an_error(self):
        self.assertIn("empty span", self.locate(5, 5, code=1))
        self.assertIn("no layout block", self.locate(5000, 5010, code=1))
        self.store[0]["blocks"][0]["slice"] = self.text.replace("survey", "census")
        self.assertIn("the span's text is not among the", self.locate(0, 40, code=1))

    def test_a_span_inside_a_character_or_over_two_pages_is_refused(self):
        block = {"kind": "block", "chunk_id": "c", "block_idx": 0, "char_start": 0, "char_end": 5, "page": 1,
                 "slice": "café"}
        with self.assertRaisesRegex(locate.LocateError, "not on a character boundary"):
            locate.span_text([block], "c", 0, 4)
        with self.assertRaises(locate.PageBreak):
            locate.span_text([block, {**block, "char_start": 6, "char_end": 11, "page": 2}], "c", 0, 11)


if __name__ == "__main__":
    unittest.main()
