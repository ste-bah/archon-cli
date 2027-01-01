"""Labels of a drawing beside the formulas that the reader marks as equations.

Runs with pytest or with the standard library alone, and needs neither poppler nor PyMuPDF: the blocks and the font
lines are made here, as the readers deliver them.

  python scripts/tests/test_pdf_native_figure_labels.py
"""

import importlib
import importlib.util
import unittest
from pathlib import Path

SIDECAR = Path(__file__).resolve().parents[1] / "archon_pdf_native_sidecar.py"


def load_package():
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return [importlib.import_module(f"archon_pdf_native.{name}") for name in ("native_equations", "model")]


native_equations, model = load_package()


class Page:
    """The blocks of one page and MuPDF's font lines under them."""

    def __init__(self):
        self.blocks, self.styles = [], []

    def add(self, text, x, y, font="CMMI10", kind="Text"):
        b = model.RawBlock(0)
        x0 = x
        for word in text.split():
            b.add_word(word, x, y, x + 5 * len(word), y + 10, 10, 0)
            x += 5 * len(word) + 3
        b.kind = kind
        self.blocks.append(b)
        span = (font, 10, False, False, text)
        self.styles.append((x0, y, x - 3, y + 10, font, 10, False, False, "", [span]))
        return b

    def kinds(self):
        native_equations.mark_native_equations(self.blocks, {0: self.styles})
        return [b.kind for b in self.blocks]


class FigureLabels(unittest.TestCase):
    def test_the_labels_of_a_drawing_are_no_equations(self):
        page = Page()
        for i, (x, y) in enumerate(((100, 60), (53, 82), (130, 99), (87, 116))):
            page.add(f"P{i + 1}", x, y)
        page.add("P *", 180, 140)
        self.assertEqual(page.kinds(), ["Text"] * 5)

    def test_a_label_keeps_the_kind_it_had(self):
        page = Page()
        page.add("A", 100, 60, kind="ListItem")
        page.add("The points lie on a circle", 100, 200, font="CMR10")
        self.assertEqual(page.kinds(), ["ListItem", "Text"])

    def test_a_one_letter_equation_with_its_number_stays(self):
        page = Page()
        page.add("E", 300, 100)
        page.add("(3)", 500, 100, font="CMR10")
        page.add("P1", 100, 400)
        self.assertEqual(page.kinds(), ["Equation", "Equation", "Equation"])

    def test_the_pieces_of_a_formula_stay(self):
        # the limit of a sum on a page with the formula it belongs to
        page = Page()
        page.add("x = a + b", 300, 100)
        page.add("n", 300, 60)
        self.assertEqual(page.kinds(), ["Equation", "Equation"])
        # an integral sign arrives as a letter of the extension font; its limit is no label
        page = Page()
        page.add("Z", 300, 100, font="CMEX10")
        page.add("b", 310, 90)
        self.assertEqual(page.kinds(), ["Equation", "Equation"])
        # the numerator right above the rest of its fraction, which is in a block of text
        page = Page()
        page.add("x", 300, 100)
        page.add("is the first term of the fraction", 250, 112, font="CMR10")
        self.assertEqual(page.kinds(), ["Equation", "Text"])


if __name__ == "__main__":
    unittest.main()
