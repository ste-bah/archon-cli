"""The reader of `pdftotext -tsv` (the tsv and hybrid engines read their words through it): which pdftotext it
starts, one that prints more warnings than a pipe holds, one that fails, and one that still runs when the sidecar is
stopped.

Runs with pytest or with the standard library alone, and needs neither poppler nor PyMuPDF: the pdftotext here is
a Python script, started in its place.

  python scripts/tests/test_pdf_native_tsv_reader.py
"""

import importlib
import importlib.util
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

SIDECAR = Path(__file__).resolve().parents[1] / "archon_pdf_native_sidecar.py"
LIMIT = 30   # seconds; the stand-in needs well under one

# Warnings before and between the words, 1 MiB each time: a pipe holds 64 KiB on Linux, less on Windows.
STAND_IN = r'''
import sys
warnings = b"Syntax Warning: Mismatch between font type and embedded font file\n" * 16000
def say(text):
    sys.stdout.buffer.write(text.encode("utf-8"))
    sys.stdout.buffer.flush()
def warn():
    sys.stderr.buffer.write(warnings)
    sys.stderr.buffer.flush()
warn()
if "no-header.pdf" in sys.argv and "-tsv" in sys.argv:
    sys.stderr.buffer.write(b"Syntax Error: Couldn't read xref table\nthe last words of pdftotext\n")
    sys.exit(1)
if "-tsv" in sys.argv:
    say("level\tpage_num\tpar_num\tblock_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n")
    say("1\t1\t0\t0\t0\t0\t0\t0\t612\t792\t-1\t###PAGE###\n")
    say("5\t1\t0\t0\t0\t0\t72\t100\t30\t10\t100\tSome\n")
    warn()
    say("5\t1\t0\t0\t0\t1\t105\t100\t30\t10\t100\twords\n")
else:
    say("Some words\n\f")
if "broken.pdf" in sys.argv:
    sys.stderr.buffer.write(b"Syntax Error: the last words of pdftotext\n")
    sys.exit(1)
'''


def load_tsv():
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return importlib.import_module("archon_pdf_native.tsv")


tsv = load_tsv()


class ManyWarnings(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.stand_in = Path(folder.name) / "pdftotext.py"
        self.stand_in.write_text(STAND_IN, encoding="utf-8")
        self.stand_in.chmod(0o755)

    def read(self, pdf, runs=2, **how):
        """`extract_tsv` with the stand-in as pdftotext: what it returned or raised, within LIMIT seconds. It is
        started `runs` times: once for the word boxes and, unless that fails, once for the spacing."""
        started, result = [], {}
        popen = subprocess.Popen

        def start(command, **options):
            self.assertEqual(command[0], str(self.stand_in))
            started.append(popen([sys.executable, str(self.stand_in), *command[1:]], **options))
            return started[-1]

        def work():
            try:
                result["value"] = tsv.extract_tsv(pdf, **how)   # started by hand: found by the variable
            except Exception as e:  # noqa: BLE001 — handed to the test
                result["error"] = e

        named = {tsv.PDFTOTEXT_ENV: str(self.stand_in)}
        with mock.patch.object(subprocess, "Popen", start), mock.patch.dict(os.environ, named):
            reader = threading.Thread(target=work, daemon=True)
            reader.start()
            reader.join(LIMIT)
            hung = reader.is_alive()
            for process in started:   # a stand-in that still waits for a reader ends here, and the reader with it
                if process.poll() is None:
                    process.kill()
            reader.join(LIMIT)
        self.assertFalse(hung, f"the reader still waits after {LIMIT} s: pdftotext blocks on its warnings")
        self.assertEqual(len(started), runs)
        return result

    def test_the_words_are_read_past_more_warnings_than_a_pipe_holds(self):
        pages, blocks = self.read("some.pdf")["value"]
        self.assertEqual(pages, {0: (612.0, 792.0)})
        self.assertEqual([b.lines for b in blocks], [[(0, ["Some", "words"])]])

    def test_so_are_they_the_way_the_hybrid_engine_reads_them(self):
        """With table regions and a repair of the lines."""
        sink = []
        _pages, blocks = self.read("some.pdf", regions={0: [((100, 90, 140, 120), sink)]}, repair=list)["value"]
        self.assertEqual([b.lines for b in blocks], [[(0, ["Some"])]])
        self.assertEqual([word[-1] for word in sink], ["words"])

    def test_a_pdftotext_that_fails_is_an_error_with_its_last_words(self):
        for pdf in ("broken.pdf", "no-header.pdf"):   # one fails after its words, one before it prints any
            with self.subTest(pdf):
                error = self.read(pdf, runs=1).get("error")
                self.assertIsInstance(error, RuntimeError, error)
                self.assertIn("exited 1", str(error))
                self.assertTrue(str(error).endswith("the last words of pdftotext"), str(error)[-80:])
                # and not the megabyte of warnings before them
                self.assertLess(len(str(error)), 2000)


class WhichPdftotext(unittest.TestCase):
    """A sidecar started by hand finds pdftotext as archon does: never in the current folder, which `subprocess` and
    `shutil.which` search first on Windows."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.project, self.tools = Path(folder.name) / "project", Path(folder.name) / "my töols 文"
        for made in (self.project, self.tools):
            made.mkdir()
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.project)

    def program(self, path):
        path.write_text("", encoding="utf-8")
        path.chmod(0o755)
        return str(path)

    def find(self, *folders, named="", exe=""):
        env = {"PATH": os.pathsep.join(map(str, folders)), tsv.PDFTOTEXT_ENV: named}
        with mock.patch.dict(os.environ, env), mock.patch.object(tsv, "EXE", exe):
            return tsv.find_pdftotext()

    def test_one_in_the_current_folder_is_never_found(self):
        self.program(self.project / "pdftotext")
        self.program(self.project / "pdftotext.exe")
        for exe in ("", ".exe"):
            with self.subTest(exe=exe):
                found, why = self.find("", ".", os.path.join("..", "project"), exe=exe)
                self.assertIsNone(found)
                self.assertIn("not on PATH", why)
                installed = self.program(self.tools / f"pdftotext{exe}")
                self.assertEqual(self.find("", ".", self.tools, exe=exe), (installed, None))

    def test_where_programs_have_a_suffix_a_file_without_it_is_none(self):
        self.program(self.tools / "pdftotext")
        self.assertIsNone(self.find(self.tools, exe=".exe")[0])
        installed = self.program(self.tools / "pdftotext.exe")
        self.assertEqual(self.find(f'"{self.tools}"', exe=".exe"), (installed, None), "a quoted entry, as there")
        for named in (installed, str(self.tools / "pdftotext"), "pdftotext", "pdftotext.exe"):
            with self.subTest(named):
                self.assertEqual(self.find(self.tools, named=named, exe=".exe"), (installed, None))

    def test_the_variable_wins_and_is_never_passed_over(self):
        self.program(self.tools / "pdftotext")
        other = self.program(self.tools / "pdftotext-24")
        self.assertEqual(self.find(self.tools, named=other), (other, None))
        self.assertEqual(self.find(self.tools, named="pdftotext-24"), (other, None))
        gone = str(self.tools / "gone")
        found, why = self.find(self.tools, named=gone)
        self.assertIsNone(found)
        self.assertIn(f"{tsv.PDFTOTEXT_ENV} names {gone}", why)

    def test_a_relative_path_in_the_variable_is_refused(self):
        self.program(self.project / "pdftotext")
        for named in (os.path.join(".", "pdftotext"), os.path.join("..", "project", "pdftotext")):
            with self.subTest(named):
                found, why = self.find(self.tools, named=named)
                self.assertIsNone(found)
                self.assertIn("Write the full path.", why)

    def test_without_one_the_sidecar_ends_with_the_error_for_a_missing_dependency(self):
        self.program(self.project / "pdftotext")
        env = {**os.environ, "PATH": ".", tsv.PDFTOTEXT_ENV: ""}
        run = subprocess.run([sys.executable, str(SIDECAR), "some.pdf"], capture_output=True, encoding="utf-8", env=env,
                             timeout=LIMIT, check=False)
        self.assertEqual(run.returncode, 4, run.stderr)
        self.assertIn("missing dependency: pdftotext", run.stderr)


# A sidecar that reads a PDF through a pdftotext that never ends: it prints nothing and waits.
SIDECAR_RUN = r'''
import sys
sys.path.insert(0, sys.argv[1])
from archon_pdf_native import tsv
tsv.extract_tsv("some.pdf", pdftotext_bin=sys.argv[2])
'''


@unittest.skipUnless(sys.platform == "linux", "only Linux ends a process with its parent")
class TheSidecarIsStopped(unittest.TestCase):
    def test_pdftotext_ends_with_it(self):
        with tempfile.TemporaryDirectory() as folder:
            pid_file = Path(folder) / "pid"
            stand_in = Path(folder) / "pdftotext"
            stand_in.write_text(f"#!/bin/sh\necho $$ > '{pid_file}.new'\nmv '{pid_file}.new' '{pid_file}'\n"
                                f"exec sleep {10 * LIMIT}\n")
            stand_in.chmod(0o755)
            sidecar = subprocess.Popen([sys.executable, "-c", SIDECAR_RUN, str(SIDECAR.parent), str(stand_in)])
            self.addCleanup(sidecar.wait)
            self.addCleanup(sidecar.kill)
            self.wait_for(pid_file.exists, "pdftotext was not started")
            child = int(pid_file.read_text())
            self.assertTrue(runs(child))
            sidecar.kill()   # as archon does after its time limit; the sidecar can do nothing more
            sidecar.wait()
            try:
                self.wait_for(lambda: not runs(child), "pdftotext still runs after the sidecar was stopped")
            finally:
                if runs(child):
                    os.kill(child, signal.SIGKILL)

    def wait_for(self, done, otherwise):
        end = time.monotonic() + LIMIT / 3
        while not done():
            if time.monotonic() > end:
                self.fail(otherwise)
            time.sleep(0.02)


def runs(pid):
    """Whether the process runs; one that has ended and waits to be collected does not."""
    try:
        return Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0] != "Z"
    except FileNotFoundError:
        return False


if __name__ == "__main__":
    unittest.main()
