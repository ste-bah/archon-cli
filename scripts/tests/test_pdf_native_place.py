"""Where the installers put the Python environment of the optional PDF engine: in the archon folder of the person who
runs archon, whichever folder the script is started in. An environment in that folder is not run, not even by
`--check`. The installer runs with a scratch home, as a dry run, and with stand-ins for `sudo`'s root."""
import os
import pwd
import re
import shlex
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/install-system-deps.sh"
WINDOWS = ROOT / "scripts/install-system-deps.ps1"


@unittest.skipUnless(sys.platform.startswith("linux"), "the Linux branch of the installer")
class Place(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.tmp = Path(folder.name).resolve()
        self.home = self.tmp / "a home"
        self.project = self.tmp / "project"
        self.bin = self.tmp / "bin"
        for made in (self.home, self.project, self.bin):
            made.mkdir()

    def program(self, path, body):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"#!/bin/sh\n{body}\n", encoding="utf-8")
        path.chmod(0o755)

    def run_script(self, *options, **variables):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("ARCHON_", "SUDO_"))}
        env.update(HOME=str(self.home), PATH=f"{self.bin}{os.pathsep}{env['PATH']}", **variables)
        return subprocess.run(["bash", str(SCRIPT), *options], capture_output=True, text=True, timeout=120,
                              cwd=self.project, env=env)

    def as_root_for(self, user, getent):
        self.program(self.bin / "id", "echo 0")
        self.program(self.bin / "getent", getent)
        return self.run_script("--dry-run", "--with-pdf-native", SUDO_USER=user)

    def test_the_environment_belongs_in_the_user_s_archon_folder(self):
        out = self.run_script("--dry-run", "--with-pdf-native")
        venv = f"{self.home}/.archon/venv-native"
        self.assertIn(f"-m venv {venv}\n", out.stdout, out.stderr)
        self.assertIn(f"{venv}/bin/python -m pip install -r", out.stdout)
        self.assertNotIn(str(self.project), out.stdout)

    def test_an_installation_keeps_a_home_with_a_space_in_one_piece(self):
        # Nothing of the system is touched: the package managers, `sudo` and `curl` are stand-ins, and so is the
        # Python that makes the environment, whose own Python only notes what it is asked for.
        for name in ("apt-get", "dnf", "pacman", "zypper", "apk", "sudo"):
            self.program(self.bin / name, "exit 0")
        self.program(self.bin / "curl", "exit 1")
        notes = self.tmp / "notes"
        inner = f"#!/bin/sh\necho \"$@\" >> '{notes}'\n"
        self.program(self.bin / "python3", f"""[ "$1 $2" = "-m venv" ] || exit 0
mkdir -p "$3/bin" && printf '%s' {shlex.quote(inner)} > "$3/bin/python" && chmod 755 "$3/bin/python\"""")
        out = self.run_script("--no-rust", "--with-pdf-native")
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)
        self.assertTrue((self.home / ".archon/venv-native/bin/python").is_file(), out.stdout + out.stderr)
        self.assertIn("-m pip install -r", notes.read_text(encoding="utf-8"))
        self.assertEqual(list(self.project.iterdir()), [])

    def test_the_variable_names_another_folder(self):
        other = self.tmp / "other"
        out = self.run_script("--dry-run", "--with-pdf-native", ARCHON_PDF_NATIVE_VENV=str(other))
        self.assertIn(f"-m venv {other}\n", out.stdout, out.stderr)

    def test_a_check_runs_nothing_of_the_current_folder_and_says_so(self):
        mark = self.tmp / "mark"
        old = self.project / ".archon/venv-native"
        self.program(old / "bin/python", f"echo ran >> '{mark}'")
        for options in (("--check",), ("--check", "--with-pdf-native")):
            with self.subTest(options):
                out = self.run_script(*options)
                self.assertFalse(mark.exists(), out.stdout + out.stderr)
                self.assertIn(f"{old} is not used", out.stderr)
                self.assertIn(f"{self.home}/.archon/venv-native", out.stderr)

    def test_under_sudo_it_is_the_caller_s_folder_and_belongs_to_the_caller(self):
        caller = self.tmp / "the caller"
        caller.mkdir()
        out = self.as_root_for("caller", f"echo 'caller:x:1:1::{caller}:/bin/sh'")
        self.assertIn(f"-m venv {caller}/.archon/venv-native\n", out.stdout, out.stderr)
        self.assertIn(f"chown -R caller {caller}/.archon\n", out.stdout)

    def test_so_it_is_on_a_system_without_getent(self):
        out = self.as_root_for("nobody", "exit 127")
        home = pwd.getpwnam("nobody").pw_dir
        self.assertIn(f"-m venv {home}/.archon/venv-native\n", out.stdout, out.stderr)


class Texts(unittest.TestCase):
    def test_no_installer_names_the_workspace_as_the_place(self):
        for path in (SCRIPT, WINDOWS):
            with self.subTest(path.name):
                text = path.read_text(encoding="utf-8").replace("\r\n", "\n")
                self.assertNotRegex(text, r"from the workspace|from the\n# workspace|under the current directory")

    def test_the_windows_installer_uses_the_user_s_profile(self):
        text = WINDOWS.read_text(encoding="utf-8")
        place = re.search(r"^\$PdfNativeVenv = .*$", text, re.M).group()
        self.assertIn(r"Join-Path $env:USERPROFILE '.archon\venv-native'", place)
        self.assertNotIn("Get-Location", place)


if __name__ == "__main__":
    unittest.main()
