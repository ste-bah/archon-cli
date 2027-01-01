"""Reading archon's document list, and the arguments every check has."""
import argparse
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from stand_in import PAGES, CheckCase, document

import store_reader
from store_reader import Archon, CheckError

ID = "doc-00000000-0000-0000-0000-00000000000"
LISTING = f"""3 document(s):
  {ID}1  Ingested  papers/Zeta, A - two  spaces [draft].pdf  [aaaaaaaaaaaa]
  {ID}2  Failed  papers/Beta.pdf  [bbbbbbbbbbbb]
  {ID}3  Ingested  notes/alpha.md  [cccccccccccc]
"""


def documents(listing):
    with mock.patch.object(store_reader, "run", return_value=listing):
        return Archon().documents()


class DocumentList(unittest.TestCase):
    def test_paths_are_read_whole_and_put_in_order(self):
        self.assertEqual([(d.id[-1], d.status, d.path) for d in documents(LISTING)],
                         [("3", "Ingested", "notes/alpha.md"), ("2", "Failed", "papers/Beta.pdf"),
                          ("1", "Ingested", "papers/Zeta, A - two  spaces [draft].pdf")])

    def test_an_empty_store_has_no_documents(self):
        self.assertEqual(documents("No documents ingested.\n"), [])

    def test_a_list_that_cannot_be_read_is_an_error(self):
        for listing in ("", LISTING.replace("3 doc", "4 doc"), LISTING.replace("  Failed  ", " | Failed | ")):
            with self.subTest(listing=listing), self.assertRaisesRegex(CheckError, "cannot read"):
                documents(listing)

    def test_only_ingested_pdfs_are_drawn_from(self):
        with mock.patch.object(store_reader, "run", return_value=LISTING):
            self.assertEqual([d.id[-1] for d in Archon().ingested_pdfs()], ["1"])


class WhichProgram(unittest.TestCase):
    def test_one_in_the_current_folder_is_never_run(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        name = "archon.exe" if os.name == "nt" else "archon"
        planted, installed = (Path(folder.name) / place / name for place in ("project", "tools"))
        for path in (planted, installed):
            path.parent.mkdir()
            path.write_text("#!/bin/sh\necho ran\n", encoding="utf-8")
            path.chmod(0o755)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(planted.parent)
        with mock.patch.dict(os.environ, {"PATH": "."}), self.assertRaisesRegex(CheckError, "not on the PATH"):
            store_reader.run("archon", "docs", "list")
        with mock.patch.dict(os.environ, {"PATH": os.pathsep.join([".", str(installed.parent)])}):
            self.assertEqual(store_reader.on_the_path("archon"), str(installed))
            for relative in ("./archon", "project/archon"):
                with self.assertRaisesRegex(CheckError, "relative path.*Write the full path"):
                    store_reader.on_the_path(relative)

    def test_a_batch_file_is_named_and_not_started(self):
        """The endings of Windows, tried on every system: a batch file on the PATH is found, and said to be one."""
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        wrapper = Path(folder.name) / "archon.bat"
        wrapper.write_text("@archon.exe %*\n", encoding="utf-8")
        wrapper.chmod(0o755)
        with mock.patch.dict(os.environ, {"PATH": folder.name}), \
                mock.patch.object(store_reader, "ENDINGS", (".exe", ".cmd", ".bat")):
            for named in ("archon", "archon.bat", str(wrapper)):
                with self.assertRaises(CheckError) as caught:
                    store_reader.on_the_path(named)
                for said in (str(wrapper), "cmd.exe", "archon.exe", "--archon"):
                    self.assertIn(said, str(caught.exception))
            installed = wrapper.with_suffix(".exe")
            installed.write_text("", encoding="utf-8")
            installed.chmod(0o755)
            self.assertEqual(store_reader.on_the_path("archon"), str(installed))


class Arguments(unittest.TestCase):
    def test_a_check_of_nothing_cannot_be_asked_for(self):
        for convert, text in ((store_reader.positive_int, "0"), (store_reader.share, "0"), (store_reader.share, "1.1")):
            with self.subTest(text=text), self.assertRaises(argparse.ArgumentTypeError):
                convert(text)


class EveryCheck(CheckCase):
    """What the three checks that draw from PDFs have in common."""
    checks = {"random_sentence_check.py": [], "locate_roundtrip.py": [], "audit_paragraphs.py": ["--sample", "5"]}

    def test_an_empty_store_fails(self):
        for self.script, args in self.checks.items():
            with self.subTest(script=self.script):
                self.assertIn("FAIL: no Ingested PDF", self.check([], *args, code=1))

    def test_a_listed_file_that_is_not_in_the_store_is_an_error(self):
        store = [document(1, self.pdf("a.pdf"))]
        names = self.file("names.txt", "# chosen\na.pdf\tnote\nb.pdf\n")
        for self.script, args in self.checks.items():
            with self.subTest(script=self.script):
                self.assertIn("no Ingested PDF of the store: b.pdf", self.check(store, *args, "--docs", names, code=2))

    def test_a_missing_archon_is_an_error(self):
        for self.script, args in self.checks.items():
            with self.subTest(script=self.script):
                self.assertIn("cannot run no-such-archon", self.run_script("--archon", "no-such-archon", *args, code=2))

    def test_a_moved_source_pdf_is_an_error(self):
        path = self.pdf("a.pdf", PAGES)
        store = [document(1, path)]
        path.unlink()
        for self.script in ("random_sentence_check.py", "locate_roundtrip.py"):
            with self.subTest(script=self.script):
                self.assertIn("a.pdf is not there", self.check(store, code=2))

    def test_help_gives_the_exit_codes(self):
        for self.script in [*self.checks, "reconcile.py"]:
            with self.subTest(script=self.script):
                self.assertIn("Exit codes", self.run_script("--help", code=0))


if __name__ == "__main__":
    unittest.main()
