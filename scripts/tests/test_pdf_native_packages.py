"""The sidecar's Python packages: one file pins them, both installers and the CI job install from it, and the
installers do so only when they are asked to: the default engine needs none of them."""
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

NAME = "pdf-native-requirements.txt"
PACKAGES = {"pymupdf", "pymupdf-layout", "pymupdf4llm", "onnxruntime"}


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def dry_run(*options, **how):
    """What the Linux and macOS installer says it would do."""
    return subprocess.run(["bash", str(ROOT / "scripts/install-system-deps.sh"), "--dry-run", *options],
                          capture_output=True, text=True, timeout=120, cwd="/", **how)


class Packages(unittest.TestCase):
    def test_every_package_of_the_hybrid_engine_is_pinned(self):
        lines = [line for line in read(f"scripts/{NAME}").splitlines() if line and not line.startswith("#")]
        pinned = {m.group(1): m.group(2) for m in (re.match(r"([\w-]+)==([\d.]+)(?:;|$)", line) for line in lines) if m}
        self.assertEqual(set(pinned), PACKAGES)
        self.assertEqual(len({v for k, v in pinned.items() if k != "onnxruntime"}), 1,
                         "pymupdf-layout needs the pymupdf of its own version")
        self.assertEqual({re.match(r"[\w-]+", line).group() for line in lines}, PACKAGES)

    def test_nothing_installs_the_packages_by_name(self):
        for path in (".github/workflows/ci.yml", "scripts/install-system-deps.sh", "scripts/install-system-deps.ps1"):
            with self.subTest(path):
                installs = [line for line in read(path).splitlines() if "pip install" in line
                            and re.search(r"pymupdf|native", line, re.I) and "--upgrade pip" not in line]
                self.assertTrue(installs)
                for line in installs:
                    self.assertRegex(line, rf"-r \S*({NAME}|PdfNativeRequirements)")

    @unittest.skipUnless(sys.platform.startswith("linux"), "the dry run of the Linux installer")
    def test_the_installer_installs_from_the_file(self):
        out = dry_run("--with-pdf-native")
        self.assertRegex(out.stdout, rf"-m pip install -r {re.escape(str(ROOT))}/scripts/{NAME}", out.stderr)

    def assert_poppler_and_python_only(self, out):
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertRegex(out.stdout, r"(?m)^\[dry-run\] .*\bpoppler\S* .*\bpython3?\b")
        for other in ("pymupdf", "onnxruntime", NAME, "venv-native", "pip install"):
            self.assertNotIn(other, out.stdout.lower())

    @unittest.skipUnless(sys.platform.startswith("linux"), "the dry run of the Linux installer")
    def test_a_plain_install_brings_what_the_default_engine_needs_and_no_package(self):
        self.assert_poppler_and_python_only(dry_run())

    @unittest.skipUnless(sys.platform.startswith("linux"), "the script's macOS branch, run by stand-ins")
    def test_so_does_a_plain_install_on_macos(self):
        with tempfile.TemporaryDirectory() as folder:
            for name, body in (("uname", 'case "$1" in -m) echo arm64 ;; *) echo Darwin ;; esac'),
                               ("brew", "exit 1"), ("id", "echo 501")):
                stand_in = Path(folder) / name
                stand_in.write_text(f"#!/bin/sh\n{body}\n", encoding="utf-8")
                stand_in.chmod(0o755)
            out = dry_run(env={**os.environ, "PATH": f"{folder}{os.pathsep}{os.environ['PATH']}"})
        self.assertIn("[dry-run] brew install poppler", out.stdout, out.stderr)
        self.assert_poppler_and_python_only(out)

    def test_the_windows_installer_adds_the_packages_in_its_option_s_block_only(self):
        text = read("scripts/install-system-deps.ps1").replace("\r\n", "\n")
        table = re.search(r"^\$Packages = \[ordered\]@\{\n(.*?)^\}", text, re.S | re.M).group(1)
        self.assertIn("oschwartz10612.Poppler", table)
        self.assertIn("Python.Python.3", table)
        self.assertNotIn("pymupdf", table.lower())
        asked_for = "".join(re.findall(r"^if \(\$WithPdfNative\) \{\n.*?^\}", text, re.S | re.M))
        install = "-m pip install -r $PdfNativeRequirements"
        self.assertIn(install, asked_for)
        self.assertEqual(text.count(install), asked_for.count(install))

    def test_the_installers_name_the_licence_and_call_no_package_the_default_engine_s(self):
        for path, option in (("scripts/install-system-deps.sh", "--with-pdf-native"),
                             ("scripts/install-system-deps.ps1", "-WithPdfNative")):
            with self.subTest(path):
                text = read(path).replace("\r\n", "\n")
                head = text[:text.index("# Exit codes")]
                about = " ".join(line.lstrip("# ") for line in head[head.rindex(f"# {option} "):].splitlines())
                for said in ("optional `hybrid` engine", "installs PyMuPDF, pymupdf-layout", "AGPL-3.0"):
                    self.assertIn(said, about)
                self.assertNotRegex(text, r"default (PDF )?text engine \(`?hybrid|sidecar's default text\n# engine")


if __name__ == "__main__":
    unittest.main()
