"""Documents in which the reader marks a single heading by its style, or only headings that open a paragraph.

Runs with pytest or with the standard library alone, and needs neither poppler nor PyMuPDF: the blocks and the font
lines are made here, as the readers deliver them.

  python scripts/tests/test_pdf_native_lone_heading.py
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


def load_package():
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return [importlib.import_module(f"archon_pdf_native.{name}") for name in ("output", "references", "model")]


output, references, model = load_package()
DIMS = {0: (612.0, 792.0)}


def block(text, y, kind="Text", size=10):
    b, x = model.RawBlock(0), 72
    for word in text.split():
        b.add_word(word, x, y, x + 0.5 * size * len(word), y + size, size, 0)
        x += 0.5 * size * len(word) + 3
    b.kind = kind
    return b


class OnlyRunIns(unittest.TestCase):
    """Every heading opens its paragraph ('Method. We asked …'): there is no block that is a heading."""

    def test_the_reference_list_is_found_without_another_heading(self):
        blocks = [block("Method. We asked twenty people to read the text aloud.", 100, "RunIn1:7"),
                  block("References", 200),
                  block("[1] Smith, J. (2001). Reading aloud. Journal of Reading, 12, 1-20.", 220),
                  block("[2] Jones, K. (2003). Reading slowly. Journal of Reading, 14, 3-9.", 240)]
        out = references.mark_reference_lists(blocks, DIMS)
        self.assertEqual([b.kind for b in out][:2], ["RunIn1:7", "Heading1"])


class FoundByItsStyle(unittest.TestCase):
    """'References' in bold at the body's size is found by its style; '2 Usage' is set larger in another font."""

    TEXT = "The text of the section runs on over the width of its column and it ends here."

    def leaves(self, *headings):
        """[(kind, text)] of a page on which each of the `headings` (text, size, bold) stands over a paragraph."""
        blocks, styles, y = [], [], 100
        for text, size, bold in [("A line of the body opens the page, and it ends with a full stop.", 10, False), *headings]:
            for t, s, b in ((text, size, bold), (self.TEXT, 10, False)):
                blocks.append(block(t, y, None, s))
                font = "Times-Bold" if b else "Times-Roman"
                last = blocks[-1]
                styles.append((last.x0, last.y0, last.x1, last.y1, font, s, b, False, "", [(font, s, b, False, t)]))
                y += 3 * s
        with contextlib.redirect_stderr(io.StringIO()):
            tree = output.run_pipeline(DIMS, blocks, "hybrid", font_styles={0: styles})
        found = [(b["block_type"], html.unescape(re.sub(r"<[^>]*>", "", b["html"]))) for b in tree["children"][0]["children"]]
        return [x for x in found if x[1] in {h[0] for h in headings}]

    def test_the_larger_lines_stay_candidates_beside_a_lone_heading(self):
        self.assertEqual(self.leaves(("References", 10, True), ("How it is called", 14, False)),
                         [("Heading1", "References"), ("SectionHeader", "How it is called")])

    def test_two_headings_of_a_style_are_the_headings(self):
        self.assertEqual(self.leaves(("1 Method", 10, True), ("How it is called", 14, False), ("2 Results", 10, True)),
                         [("Heading1", "1 Method"), ("Text", "How it is called"), ("Heading1", "2 Results")])


if __name__ == "__main__":
    unittest.main()
