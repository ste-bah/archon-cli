"""The engine of a sidecar started by hand, and what the default engine may need.

Runs with pytest or with the standard library alone, and needs neither poppler nor PyMuPDF: the text reader is
replaced by one that returns a fixed page.

  python scripts/tests/test_pdf_native_default_engine.py
"""

import contextlib
import importlib
import importlib.util
import io
import json
import sys
import unittest
from pathlib import Path
from unittest import mock

SIDECAR = Path(__file__).resolve().parents[1] / "archon_pdf_native_sidecar.py"
PACKAGES = ("pymupdf", "pymupdf.layout", "pymupdf4llm", "onnxruntime", "fitz")


def load_module(name):
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return importlib.import_module(f"archon_pdf_native.{name}")


command = load_module("main")
layout = load_module("mupdf_layout")


class DefaultEngine(unittest.TestCase):
    def start(self, *args):
        """The sidecar as `python archon_pdf_native_sidecar.py <args>` runs it: exit code, stdout, stderr."""
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(sys, "argv", [str(SIDECAR), *args]), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = command.main()
        return code, out.getvalue(), err.getvalue()

    def engine_asked_for(self, *args):
        asked = []

        def missing(engine):
            asked.append(engine)
            return "nothing is run in this test"

        with mock.patch.object(command, "missing_dependency", missing):
            code, _out, _err = self.start("some.pdf", *args)
        self.assertEqual(code, 4)
        return asked

    def test_without_an_engine_the_sidecar_runs_tsv(self):
        self.assertEqual(self.engine_asked_for(), ["tsv"])
        self.assertEqual(self.engine_asked_for("--engine", "auto"), ["tsv"])

    def test_a_named_engine_is_the_one_that_runs(self):
        for engine in ("tsv", "hybrid", "pymupdf"):
            with self.subTest(engine):
                self.assertEqual(self.engine_asked_for("--engine", engine), [engine])

    def test_the_default_engine_reads_a_pdf_on_a_python_without_the_packages(self):
        page = ({0: (612.0, 792.0)}, [])   # no block: what counts is that nothing asks for a package
        absent = {name: None for name in PACKAGES}   # `import` of a None entry raises ImportError
        with mock.patch.dict(sys.modules, absent), \
                mock.patch.object(layout, "find_pdftotext", lambda: ("/a/folder/pdftotext", None)), \
                mock.patch.object(command, "extract_tsv", lambda _pdf: page):
            code, out, err = self.start("some.pdf")
        self.assertEqual(code, 0, err)
        self.assertIn("pdf-native: engine=tsv", err)
        self.assertEqual(json.loads(out)["block_type"], "Document")

    def test_hybrid_on_a_python_without_the_packages_is_an_error_and_no_other_engine_runs(self):
        with mock.patch.object(layout, "find_spec", lambda _module: None), \
                mock.patch.object(layout, "find_pdftotext", lambda: ("/a/folder/pdftotext", None)), \
                mock.patch.object(command, "extract_tsv", side_effect=AssertionError("tsv ran")):
            code, out, err = self.start("some.pdf", "--engine", "hybrid")
        self.assertEqual((code, out), (4, ""))
        self.assertIn("pdf-native: missing dependency: pymupdf (not importable by", err)


if __name__ == "__main__":
    unittest.main()
