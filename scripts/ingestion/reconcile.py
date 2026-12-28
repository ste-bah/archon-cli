#!/usr/bin/env python3
"""Compare a list of file hashes with the documents in an archon store, in both directions.

The manifest is a tab-separated file with a header line and at least the columns `sha256` and
`filename`, one line for each file that should have been ingested. The check passes when every line has
exactly one Ingested document with that content hash and that file name, and every document of the store
is on a line. It reads `archon docs list` and `archon docs inspect <id>`, not what the ingest reported.

  (printf 'sha256\\tfilename\\n'; sha256sum papers/*.pdf | sed 's/  /\\t/') > manifest.tsv
  archon docs ingest papers
  reconcile.py manifest.tsv

Only the last part of `filename` is compared. Use --under when the store also holds other documents.
"""
import csv
import io
import os
import re
from pathlib import Path

from store_reader import Archon, CheckError, arguments, exit_with, read_text


def read_manifest(path):
    """[(sha256, file name)] of the manifest's lines."""
    rows = csv.DictReader(io.StringIO(read_text(path)), delimiter="\t", quoting=csv.QUOTE_NONE)
    missing = {"sha256", "filename"} - set(rows.fieldnames or [])
    if missing:
        raise CheckError(f"{path} has no column {' and no column '.join(sorted(missing))} in its header line")
    out = []
    for i, row in enumerate(rows, 2):
        sha, name = (row["sha256"] or "").strip().lower(), (row["filename"] or "").strip()
        if not re.fullmatch(r"[0-9a-f]{64}", sha) or not name:
            raise CheckError(f"{path}:{i} does not hold a sha256 and a file name")
        out.append((sha, Path(name).name))
    return out


def is_under(path, folder):
    path, folder = os.path.abspath(path), os.path.abspath(folder)
    return os.path.commonpath([path, folder]) == folder


def content_hash(archon, doc):
    m = re.search(r"^  Content Hash: +([0-9a-f]{64})$", archon.run("docs", "inspect", doc.id), re.M)
    if not m:
        raise CheckError(f"`docs inspect {doc.id}` prints no content hash")
    return m.group(1)


def compare(manifest, stored):
    """(how many lines have their document, the problems). `stored` is [(Document, content hash)]; the
    hash is None for a document that is not Ingested."""
    problems, wanted, found = [], {}, {}
    for sha, name in manifest:
        if sha in wanted:
            problems.append(f"two manifest lines with one sha256: {wanted[sha]} and {name}")
        else:
            wanted[sha] = name
    for doc, sha in stored:
        if sha is None:
            problems.append(f"not Ingested ({doc.status}): {doc.path}")
        elif sha not in wanted:
            problems.append(f"in the store but not in the manifest: {doc.path}")
        elif sha in found:
            problems.append(f"two Ingested documents with one sha256: {found[sha]} and {doc.path}")
        else:
            found[sha] = doc.path
            if doc.name != wanted[sha]:
                problems.append(f"file names differ for {sha[:12]}: {wanted[sha]} in the manifest, "
                                f"{doc.path} in the store")
    problems += [f"in the manifest but not Ingested: {name}" for sha, name in wanted.items() if sha not in found]
    return len(found), problems


def main():
    ap = arguments(__doc__)
    ap.add_argument("manifest", help="the tab-separated list of files")
    ap.add_argument("--under", metavar="DIR", help="compare only the documents whose source path is under DIR")
    a = ap.parse_args()
    archon = Archon(a.archon)
    manifest = read_manifest(a.manifest)
    if not manifest:
        print(f"FAIL: {a.manifest} lists no file")
        return 1
    docs = archon.documents()
    if a.under:
        docs = [d for d in docs if is_under(d.path, a.under)]
    if not docs:
        print("FAIL: the store has no document" + (f" under {a.under}" if a.under else ""))
        return 1
    stored = [(d, content_hash(archon, d) if d.status == "Ingested" else None) for d in docs]
    matched, problems = compare(manifest, stored)
    print(f"manifest lines: {len(manifest)}; documents in the store: {len(docs)}; matched: {matched}; "
          f"problems: {len(problems)}")
    for p in problems:
        print(f"  {p}")
    print("FAIL" if problems else
          "PASS: every manifest line has its one Ingested document, and every document its line")
    return 1 if problems else 0


if __name__ == "__main__":
    exit_with(main)
