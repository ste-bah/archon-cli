"""What the tests of the ingestion checks stand on: PDFs written here, and a stand-in for `archon`.

The stand-in is a Python program that answers the commands the checks run, from a JSON file the test
wrote. What it prints has the form the real binary prints; a test plants a fault by changing that JSON
or the PDF. The PDFs are read by the real `pdftotext`, which the tests need on the PATH.
"""
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CHECKS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(CHECKS))

SIZE, LEADING, LEFT, HEIGHT = 10, 14, 72, 792

ARCHON = '''#!{python}
import json, sys
store = json.load(open({store!r}, encoding="utf-8"))
argv = sys.argv[1:]
sys.stdout.reconfigure(encoding="utf-8")
def rows(kind):
    doc = next((d for d in store if d["id"] == argv[argv.index("--doc") + 1]), None)
    if not doc or not doc[kind]:
        sys.exit("Error: no " + kind + " for this document")
    return doc[kind]
if argv == ["docs", "list"]:
    print(str(len(store)) + " document(s):" if store else "No documents ingested.")
    for d in store:
        print("  " + d["id"] + "  " + d["status"] + "  " + d["path"] + "  [" + d["hash"][:12] + "]")
elif argv[:2] == ["docs", "inspect"]:
    d = next(d for d in store if d["id"] == argv[2])
    print("=== Document ===\\n  ID:           " + d["id"] + "\\n  Content Hash: " + d["hash"])
elif argv[:2] == ["docs", "verify-quote"]:
    found = [loc for loc in rows("locations") if loc["source_span"] == " ".join(argv[2].split())]
    print(json.dumps({{"locations": found}}))
elif argv[:2] == ["corpus-index", "dump-paragraphs"]:
    for r in rows("paragraphs"):
        print(json.dumps(r, ensure_ascii=False))
elif argv[:2] == ["corpus-index", "dump-blocks"]:
    for r in rows("blocks"):
        print(json.dumps(r, ensure_ascii=False))
else:
    sys.exit("Error: the stand-in does not know " + repr(argv))
'''


def sha256(data):
    return hashlib.sha256(data if isinstance(data, bytes) else data.encode("utf-8")).hexdigest()


def write_pdf(path, pages, left=LEFT):
    """A PDF with one page for each list of lines, in 10 point Helvetica. 'LATEX' is set as TeX sets its logo: a small,
    raised A pulled over the foot of the L."""
    objects = ["<< /Type /Catalog /Pages 2 0 R >>", "",
               "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"]
    kids = []
    for lines in pages:
        text = "".join(f"1 0 0 1 {left} {HEIGHT - top(i) - SIZE} Tm ({escape(line).replace('LATEX', LOGO)}) Tj\n"
                       for i, line in enumerate(lines))
        stream = f"BT /F1 {SIZE} Tf\n{text}ET"
        objects.append(f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream")
        objects.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 {HEIGHT}] /Contents {len(objects)} 0 R "
                       "/Resources << /Font << /F1 3 0 R >> >> >>")
        kids.append(f"{len(objects)} 0 R")
    objects[1] = f"<< /Type /Pages /Kids [{' '.join(kids)}] /Count {len(kids)} >>"
    out, offsets = "%PDF-1.4\n", []
    for i, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n{body}\nendobj\n"
    table = "".join(f"{o:010d} 00000 n \n" for o in offsets)
    size = len(objects) + 1
    Path(path).write_bytes((f"{out}xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n"
                            f"<< /Size {size} /Root 1 0 R >>\nstartxref\n{len(out)}\n%%EOF\n").encode("latin-1"))


LOGO = f"L) Tj 2.2 Ts /F1 7 Tf [510 (A)] TJ 0 Ts /F1 {SIZE} Tf [150 (T) 166 (E) 125 (X)] TJ ("


def escape(line):
    return line.replace("\\", r"\\").replace("(", r"\(").replace(")", r"\)")


def top(i):
    """The top of line `i` of a page, in points from the page's top."""
    return 72 + i * LEADING


# two pages of three sentences; every sentence is two lines, and no two are alike
PAGES = [
    ["The first survey was posted to every household in the valley during a",
     "cold week of spring. Each answer came back with a short note about the",
     "harvest and the state of the mill road. Nobody had expected the river",
     "gauge to be read by the school children every single morning."],
    ["A second survey followed in the autumn and asked about the winter",
     "stores of grain. The clerk copied every figure into a ledger that is kept",
     "in the town hall today. Three of the pages were lost when the roof of the",
     "hall leaked during a long storm."],
]


def document(number, path, pages=PAGES, status="Ingested"):
    """The stand-in's record of one ingested PDF: each page is one chunk with one block."""
    doc_id = f"doc-00000000-0000-0000-0000-{number:012d}"
    doc = {"id": doc_id, "status": status, "path": str(path), "hash": sha256(Path(path).read_bytes()),
           "paragraphs": [], "blocks": [], "locations": []}
    for p, lines in enumerate(pages, 1):
        text, chunk = " ".join(lines), f"chunk-{number}-{p}"
        box = [LEFT, top(0), 540, top(len(lines))]
        doc["blocks"].append({"kind": "block", "chunk_id": chunk, "block_idx": 0, "char_start": 0,
                              "char_end": len(text.encode("utf-8")), "page": p, "slice": text,
                              **dict(zip(("x0", "y0", "x1", "y1"), box))})
        doc["paragraphs"].append({"para_id": f"para-{number}-{p}", "document_id": doc_id, "page": p, "role": "body",
                                  "bbox": json.dumps(box), "section_path": "1 Surveys", "text_sha256": sha256(text),
                                  "slice_sha256": sha256(text), "derivation_version": "paragraphs-v1"})
        start = 0
        for sentence in text.replace(". ", ".\n").split("\n"):
            end = start + len(sentence.encode("utf-8"))
            doc["blocks"].append({"kind": "sentence", "chunk_id": chunk, "byte_start": start, "byte_end": end,
                                  "page": p})
            doc["locations"].append({"source_span": sentence, "verdict": "exact", "steps_over": [],
                                     "fragments": [{"page": p, "bbox": box}]})
            start = end + 1
    return doc


class CheckCase(unittest.TestCase):
    """A temporary folder with a stand-in `archon` and a way to run a check against it."""
    script = None

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)

    def pdf(self, name, pages=PAGES, **how):
        path = self.dir / name
        path.parent.mkdir(parents=True, exist_ok=True)
        write_pdf(path, pages, **how)
        return path

    def file(self, name, text):
        path = self.dir / name
        path.write_text(text, encoding="utf-8")
        return str(path)

    def check(self, store, *args, code):
        """Run the check on a store of these documents; assert its exit code and return what it printed."""
        listing, archon = self.dir / "store.json", self.dir / "archon"
        listing.write_text(json.dumps(store), encoding="utf-8")
        archon.write_text(ARCHON.format(python=sys.executable, store=str(listing)), encoding="utf-8")
        archon.chmod(0o755)
        return self.run_script("--archon", str(archon), *args, code=code)

    def run_script(self, *args, code):
        r = subprocess.run([sys.executable, str(CHECKS / self.script), *args], cwd=self.dir, capture_output=True,
                           text=True, encoding="utf-8", timeout=120)
        self.assertEqual(r.returncode, code, f"\nstdout:\n{r.stdout}\nstderr:\n{r.stderr}")
        return r.stdout + r.stderr
