"""What the checks in this folder share: running `archon`, reading its document list, and reading a PDF
with poppler's `pdftotext`. Nothing here writes to a store.

The checks run the built `archon` the way a user does and parse what it prints, so they stand outside
the code they check. `archon` finds its store from the folder it runs in (or ARCHON_DOCS_DB_PATH), and
`docs list` prints each source path as it was given at ingest. Run the checks from the folder the
ingest ran in, so that the store and any relative path resolve.

Exit codes of every check:
  0  it looked at something and found nothing wrong
  1  it found a problem, or there was nothing to look at
  2  it could not be made: wrong arguments, a missing file, or archon or pdftotext missing or failing
"""
import argparse
import json
import os
import re
import subprocess
import sys
from functools import lru_cache
from pathlib import Path
from typing import NamedTuple

# A raw glyph code: a C0 control other than tab, newline and carriage return, DEL, or a private-use code
# point. `pdftotext` prints one where a font's character map is broken ('\x15' for '='). The native
# extractor stores the character it repaired the code to, so the page and the store differ there.
RAW_CODE = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-]")

LIST_HEADER = re.compile(r"(\d+) document\(s\):")
LIST_ROW = re.compile(r"  (doc-[0-9a-f-]{36})  ([A-Za-z]+)  (.*)  \[([0-9a-f]*)\]")


class CheckError(Exception):
    """The check could not be made (exit code 2)."""


class ArchonFailed(CheckError):
    """`archon` ran and exited with an error."""


class Document(NamedTuple):
    id: str
    status: str
    path: str   # as given at ingest

    @property
    def name(self):
        return Path(self.path).name


# What the file of a program ends with, in the order it is looked for.
ENDINGS = (".exe", ".cmd", ".bat") if sys.platform == "win32" else ("",)


def on_the_path(name):
    """The full path of the program `name` on the PATH, never one in the current folder: the checks run in the
    folder of an ingest, and on Windows `subprocess` and `shutil.which` search that first for a bare name. A relative
    path is refused for the same reason. A batch file, such as a package manager's wrapper, is not started: Windows
    gives its arguments to cmd.exe, which runs parts of some texts as commands, and a quote can hold any text."""
    if Path(name).is_absolute():
        places = [name]
    elif os.path.dirname(name):
        raise CheckError(f"cannot run {name}: it is a relative path, so each folder could put a program of its own "
                         "there. Write the full path")
    else:
        folders = os.environ.get("PATH", "").split(os.pathsep)
        places = [os.path.join(folder, name) for folder in folders if Path(folder).is_absolute()]
    for ending in ENDINGS:
        for place in places:
            path = place if place.lower().endswith(ending) else place + ending
            if not (os.path.isfile(path) and os.access(path, os.X_OK)):
                continue
            if ending in (".cmd", ".bat"):
                raise CheckError(f"cannot run {path}: it is a batch file, and Windows gives its arguments to cmd.exe, "
                                 "which can run parts of a quote as commands. Name the program it starts with its "
                                 "full path (for archon: --archon and the path of archon.exe)")
            return path
    if Path(name).is_absolute():
        return name   # the start says what is wrong with it
    raise CheckError(f"cannot run {name}: it is not on the PATH")


def run(*argv):
    """The program's standard output; CheckError when it cannot run or exits with an error."""
    argv = (on_the_path(argv[0]), *argv[1:])
    try:
        r = subprocess.run(argv, capture_output=True, text=True, encoding="utf-8", errors="replace")
    except OSError as e:
        raise CheckError(f"cannot run {argv[0]}: {e.strerror}") from e
    if r.returncode != 0:
        said = " ".join(r.stderr.split())[-300:]
        raise ArchonFailed(f"{' '.join(argv[:3])} exited {r.returncode}: {said}")
    return r.stdout


def json_lines(text):
    """The JSON objects of a JSONL text. Split on newlines only: `str.splitlines` also splits on
    characters such as U+2028, which JSON allows inside a string."""
    return [json.loads(line) for line in text.split("\n") if line.startswith("{")]


class Archon:
    def __init__(self, binary="archon"):
        self.binary = binary
        self._blocks = {}

    def run(self, *args):
        return run(self.binary, *args)

    def documents(self):
        """Every document of the store, in the order of source paths. Document ids are minted at ingest,
        so a seeded draw over the order of ids would change with every ingest of the same files."""
        out = self.run("docs", "list")
        if "No documents ingested." in out:
            return []
        lines = iter(out.split("\n"))
        total = next((int(m.group(1)) for m in map(LIST_HEADER.fullmatch, lines) if m), None)
        rows = [m for m in map(LIST_ROW.fullmatch, lines) if m]
        if total is None or len(rows) != total:
            raise CheckError(f"cannot read `{self.binary} docs list`: it announces {total} document(s) and "
                             f"{len(rows)} line(s) of it read as one")
        rows.sort(key=lambda m: (m.group(3), m.group(4), m.group(1)))
        return [Document(*m.group(1, 2, 3)) for m in rows]

    def ingested_pdfs(self, names_file=None):
        """The Ingested PDF documents, or those whose file names `names_file` lists: one a line, anything
        after a tab ignored, '#' starts a comment line. A listed name the store does not have is an error."""
        docs = [d for d in self.documents() if d.status == "Ingested" and d.name.lower().endswith(".pdf")]
        if names_file is None:
            return docs
        listed = {line.split("\t")[0].strip() for line in read_text(names_file).split("\n")
                  if line.strip() and not line.startswith("#")}
        absent = sorted(listed - {d.name for d in docs})
        if absent:
            raise CheckError(f"{names_file} lists {len(absent)} name(s) that are no Ingested PDF of the store: "
                             + ", ".join(absent))
        return [d for d in docs if d.name in listed]

    def paragraphs(self, doc_id):
        """`corpus-index dump-paragraphs`: the document's paragraph rows. archon fails when there is none."""
        return json_lines(self.run("corpus-index", "dump-paragraphs", "--doc", doc_id))

    def blocks(self, doc_id):
        """`corpus-index dump-blocks`: the document's layout blocks and sentences, read once a process."""
        if doc_id not in self._blocks:
            self._blocks[doc_id] = json_lines(self.run("corpus-index", "dump-blocks", "--doc", doc_id))
        return self._blocks[doc_id]


def read_text(path):
    try:
        return Path(path).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as e:
        raise CheckError(f"cannot read {path}: {e}") from e


def source_pdf(doc):
    """The document's source PDF; an error when it is not where the ingest found it."""
    path = Path(doc.path)
    if not path.is_file():
        raise CheckError(f"the source PDF {doc.path} is not there: run this from the folder the ingest ran in")
    return path


@lru_cache(maxsize=None)
def page_texts(pdf):
    """The text of each page of `pdf`, from one run of `pdftotext` (it ends every page with a form feed)."""
    return run("pdftotext", "-enc", "UTF-8", str(pdf), "-").split("\f")[:-1]


def positive_int(text):
    n = int(text)
    if n < 1:
        raise argparse.ArgumentTypeError("must be 1 or more: a check of nothing is not a pass")
    return n


def share(text):
    x = float(text)
    if not 0 < x <= 1:
        raise argparse.ArgumentTypeError("must be above 0 and at most 1")
    return x


def arguments(doc):
    """An argument parser with the options every check has. `doc` is the script's docstring."""
    ap = argparse.ArgumentParser(description=doc + "\n" + __doc__[__doc__.index("Exit codes"):],
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--archon", default="archon", metavar="PATH",
                    help="the archon binary (default: the one on the PATH)")
    return ap


def exit_with(main):
    """Run a check's `main` and exit with its code."""
    try:
        sys.exit(main())
    except CheckError as e:
        print(f"ERROR: {e}", file=sys.stderr)
        sys.exit(2)
