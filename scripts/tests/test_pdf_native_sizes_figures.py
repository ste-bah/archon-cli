"""Block font sizes and figure placements in the native sidecar's JSON.

Runs with pytest or with the standard library alone:

  python -m pytest scripts/tests/test_pdf_native_sizes_figures.py -q
  python -m unittest scripts/tests/test_pdf_native_sizes_figures.py

The interpreter needs PyMuPDF (the sidecar's hybrid engine needs it too); the end-to-end cases also
run the hybrid and tsv engines, which need pdftotext, pymupdf-layout, pymupdf4llm and onnxruntime.
Each PDF is written by PyMuPDF into a temporary directory: no corpus file is read.
The JSON shape is documented in docs/ingestion/native-extraction.md.
"""

import importlib
import importlib.util
import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SIDECAR = Path(__file__).resolve().parents[1] / "archon_pdf_native_sidecar.py"


def load_sidecar():
    """The package's modules these tests call, loaded through the entry script as archon runs it."""
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return (importlib.import_module("archon_pdf_native.native_extras"),
            importlib.import_module("archon_pdf_native.mupdf_layout"))


sidecar, layout = load_sidecar()

try:
    import pymupdf
except ImportError:  # the whole file needs it: say so once, loudly
    pymupdf = None

HEADING = "Introduction to the method"
BODY = [
    "The body of this paper is set at ten points in a serif face.",
    "A second line of the same paragraph carries on at the same size.",
    "A third line closes the paragraph that the heading opens above.",
]


def pixmap(w, h):
    pix = pymupdf.Pixmap(pymupdf.csRGB, pymupdf.IRect(0, 0, w, h), False)
    pix.set_rect(pix.irect, (40, 90, 160))
    return pix


def write_pdf(path):
    """Page 1: an 18 pt heading, 10 pt body lines, a large figure and a small logo.
    Page 2: body text and no image at all. Page 3: /Rotate 90, one figure."""
    doc = pymupdf.open()
    p1 = doc.new_page(width=612, height=792)
    p1.insert_text((72, 90), HEADING, fontsize=18, fontname="hebo")
    for i, line in enumerate(BODY):
        p1.insert_text((72, 130 + 14 * i), line, fontsize=10, fontname="tiro")
    p1.insert_image(pymupdf.Rect(100, 250, 400, 500), pixmap=pixmap(60, 50))   # 16 % of the page: kept
    p1.insert_image(pymupdf.Rect(500, 40, 530, 70), pixmap=pixmap(8, 8))       # 0.2 %: skipped, reason kept
    p2 = doc.new_page(width=612, height=792)
    for i, line in enumerate(BODY):
        p2.insert_text((72, 100 + 14 * i), line, fontsize=10, fontname="tiro")
    p3 = doc.new_page(width=612, height=792)
    p3.insert_text((72, 100), "A turned page of text.", fontsize=12, fontname="tiro")
    p3.insert_image(pymupdf.Rect(100, 300, 300, 400), pixmap=pixmap(40, 20))   # 200 x 100 unrotated
    p3.set_rotation(90)
    doc.save(str(path))
    doc.close()


def text_box(path, page0, needle):
    """The displayed-frame box of the MuPDF text block holding `needle` (the stand-in for a sidecar block)."""
    with pymupdf.open(str(path)) as doc:
        for x0, y0, x1, y1, text, *_ in doc[page0].get_text("blocks"):
            if needle in text:
                return [round(x0, 2), round(y0, 2), round(x1, 2), round(y1, 2)]
    raise AssertionError(f"{needle!r} not on page {page0 + 1}")


def leaf(page0, kind, i, bbox):
    return {"block_type": kind, "id": f"/page/{page0}/{kind}/{i}", "html": "<p>x</p>", "bbox": bbox, "children": []}


def tree_of(pages):
    """A Marker-shaped tree: {page0: [leaf, ...]}."""
    return {"block_type": "Document", "children": [
        {"block_type": "Page", "id": f"/page/{p}/Page/{p}", "bbox": [0, 0, 612, 792], "children": kids}
        for p, kids in sorted(pages.items())]}


@unittest.skipIf(pymupdf is None, "PyMuPDF is not installed in this interpreter")
class SizesAndFigures(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.pdf = Path(cls.tmp.name) / "sizes-figures.pdf"
        write_pdf(cls.pdf)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_block_sizes_are_the_character_weighted_median_of_the_lines_inside(self):
        heading = leaf(0, "SectionHeader", 0, text_box(self.pdf, 0, "Introduction"))
        body = leaf(0, "Text", 1, text_box(self.pdf, 0, "body of this paper"))
        empty = leaf(0, "Text", 2, [300.0, 600.0, 500.0, 700.0])  # no text line has its centre here
        page2 = leaf(1, "Text", 0, text_box(self.pdf, 1, "body of this paper"))
        tree = tree_of({0: [heading, body, empty], 1: [page2], 2: []})
        extras = sidecar.attach_native_extras(tree, str(self.pdf))
        self.assertEqual(extras["version"], sidecar.NATIVE_EXTRAS_VERSION)
        self.assertEqual(extras["sizes"], "pymupdf-dict")
        self.assertEqual((heading["font_size"], heading["size_lines"]), (18.0, 1))
        self.assertEqual((body["font_size"], body["size_lines"]), (10.0, 3))
        self.assertEqual((page2["font_size"], page2["size_lines"]), (10.0, 3))
        # a block no line lands in has no size: null, never a guess
        self.assertIsNone(empty["font_size"])
        self.assertEqual(empty["size_lines"], 0)
        self.assertIs(tree["native_extras"], extras, "the extras ride on the tree's root")

    def test_a_line_without_a_readable_size_gives_a_null_size(self):
        lines = {0: [(10.0, 10.0, 50.0, 20.0, None, 12)]}
        self.assertEqual(sidecar.block_font_size(0, [0, 0, 100, 100], lines), (None, 0))
        lines[0].append((10.0, 30.0, 50.0, 40.0, 9.5, 4))
        self.assertEqual(sidecar.block_font_size(0, [0, 0, 100, 100], lines), (9.5, 1))
        self.assertFalse(sidecar.readable_size(0.0))
        self.assertFalse(sidecar.readable_size(float("nan")))
        self.assertFalse(sidecar.readable_size(None))
        self.assertTrue(sidecar.readable_size(10.0))

    def test_figure_placements_keep_every_placement_with_its_reason(self):
        rows = sidecar.figure_placements(str(self.pdf))
        p1 = [r for r in rows if r["page"] == 1]
        self.assertEqual(len(p1), 2, p1)
        kept = [r for r in p1 if r["skip"] is None]
        skipped = [r for r in p1 if r["skip"] is not None]
        self.assertEqual(len(kept), 1)
        self.assertEqual(kept[0]["bbox"], [100.0, 250.0, 400.0, 500.0])
        self.assertAlmostEqual(kept[0]["area_share"], 300 * 250 / (612 * 792), places=4)
        self.assertEqual(kept[0]["rotation"], 0)
        self.assertIn("< 2%", skipped[0]["skip"])
        # a page without figures has no placement and is no error
        self.assertEqual([r for r in rows if r["page"] == 2], [])

    def test_a_rotated_page_gives_its_placement_in_the_displayed_frame(self):
        p3 = [r for r in sidecar.figure_placements(str(self.pdf)) if r["page"] == 3]
        self.assertEqual(len(p3), 1)
        x0, y0, x1, y1 = p3[0]["bbox"]
        # 200 x 100 on the unrotated page is 100 wide and 200 tall as displayed (792 x 612)
        self.assertAlmostEqual(x1 - x0, 100.0, places=1)
        self.assertAlmostEqual(y1 - y0, 200.0, places=1)
        self.assertTrue(0 <= x0 < x1 <= 792 and 0 <= y0 < y1 <= 612, p3[0]["bbox"])
        self.assertEqual(p3[0]["rotation"], 90)

    def test_a_second_run_gives_the_same_extras(self):
        once = sidecar.attach_native_extras(tree_of({0: [], 1: [], 2: []}), str(self.pdf))
        twice = sidecar.attach_native_extras(tree_of({0: [], 1: [], 2: []}), str(self.pdf))
        self.assertEqual(json.dumps(once, sort_keys=True), json.dumps(twice, sort_keys=True))


def engine_ready(engine):
    return pymupdf is not None and shutil.which("pdftotext") and not layout.missing_dependency(engine)


def run_sidecar(pdf, engine):
    out = subprocess.run([sys.executable, str(SIDECAR), str(pdf), "--engine", engine],
                         capture_output=True, text=True, timeout=600, check=False)
    if out.returncode != 0:
        raise AssertionError(f"sidecar --engine {engine} exited {out.returncode}: {out.stderr[-2000:]}")
    return json.loads(out.stdout)


class EndToEnd(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.pdf = Path(cls.tmp.name) / "sizes-figures.pdf"
        if pymupdf is not None:
            write_pdf(cls.pdf)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    @unittest.skipUnless(engine_ready("hybrid"), "the hybrid engine's dependencies are not installed")
    def test_the_hybrid_engine_writes_sizes_on_every_leaf_and_the_placements_on_the_root(self):
        tree = run_sidecar(self.pdf, "hybrid")
        extras = tree["native_extras"]
        self.assertEqual(extras["version"], sidecar.NATIVE_EXTRAS_VERSION)
        leaves = [b for pg in tree["children"] for b in pg["children"]]
        self.assertTrue(leaves)
        for b in leaves:
            self.assertIn("font_size", b, b["id"])
            self.assertIn("size_lines", b, b["id"])
        sizes = {round(b["font_size"]) for b in leaves if b["font_size"] is not None}
        self.assertIn(18, sizes, leaves)
        self.assertIn(10, sizes, leaves)
        self.assertEqual(sorted({r["page"] for r in extras["figures"]}), [1, 3])
        self.assertEqual(sum(r["skip"] is None for r in extras["figures"]), 2)

    @unittest.skipUnless(engine_ready("tsv"), "pdftotext is not installed")
    def test_the_tsv_engine_writes_no_extras(self):
        # the tsv engine does not open PyMuPDF: its ingests keep `import-block-sizes`
        tree = run_sidecar(self.pdf, "tsv")
        self.assertNotIn("native_extras", tree)
        leaves = [b for pg in tree["children"] for b in pg["children"]]
        self.assertTrue(leaves)
        self.assertFalse(any("font_size" in b for b in leaves))


if __name__ == "__main__":
    unittest.main()
