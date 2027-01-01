"""audit_paragraphs.py: the hash, box, role and page of paragraph rows, their sections, and raw glyph codes."""
import json
import unittest

from stand_in import CheckCase, document


class Sample(CheckCase):
    script = "audit_paragraphs.py"

    def setUp(self):
        super().setUp()
        self.store = [document(1, self.pdf("a.pdf")), document(2, self.pdf("b.pdf"))]

    def test_a_faithful_store_passes(self):
        out = self.check(self.store, "--sample", "30", code=0)
        self.assertIn("30 paragraph rows (4 different) from 2 of 2 Ingested PDF(s); roles {'body': 30}", out)

    def test_each_fault_of_one_row_turns_the_check_red(self):
        faults = {"the recorded hash is not the hash of the text in the store": {"slice_sha256": "0" * 64},
                  "span outside the chunk": {"slice_error": "span outside the chunk"},
                  "bad box [300, 72, 72, 90]": {"bbox": "[300, 72, 72, 90]"},
                  "bad box [-50, 72, 72, 90]": {"bbox": "[-50, 72, 72, 90]"},
                  "bad box null": {"bbox": "null"},
                  "no role": {"role": ""},
                  "page 0": {"page": 0},
                  "no derivation version": {"derivation_version": ""}}
        for said, fault in faults.items():
            with self.subTest(said=said):
                store = [document(1, self.dir / "a.pdf"), document(2, self.dir / "b.pdf")]
                store[1]["paragraphs"][0].update(fault)
                out = self.check(store, "--sample", "30", code=1)
                self.assertIn(f"b.pdf para-2-1: {said}\nFAIL: 1 row(s) with a problem", out)

    def test_a_pdf_without_paragraph_rows_fails(self):
        self.store[0]["paragraphs"] = []
        for args in (["--sample", "30"], ["--sections"]):
            with self.subTest(args=args):
                self.assertRegex(self.check(self.store, *args, code=1), r"FAIL: no paragraph rows for \S+/a\.pdf")

    def test_the_share_of_paragraphs_with_a_section(self):
        self.assertIn("PASS: 4 of 4 body paragraphs", self.check(self.store, "--sections", code=0))
        self.store[0]["paragraphs"][0]["section_path"] = ""
        self.assertIn("FAIL: 3 of 4 body paragraphs", self.check(self.store, "--sections", code=1))
        self.assertIn("PASS: 3 of 4", self.check(self.store, "--sections", "--min", "0.75", code=0))

    def test_no_body_paragraph_fails(self):
        for doc in self.store:
            for row in doc["paragraphs"]:
                row["role"] = "caption"
        self.assertIn("FAIL: no body paragraph in 2", self.check(self.store, "--sections", code=1))


class RawCodes(CheckCase):
    script = "audit_paragraphs.py"

    def snapshot(self, *rows):
        return self.file("doc_paragraphs.jsonl", "".join(
            json.dumps({"document_id": d, "role": role, "text": text}, ensure_ascii=False) + "\n"
            for d, role, text in rows))

    def test_a_raw_code_in_a_body_row_turns_the_check_red(self):
        clean = ("doc-1", "body", "a tab\tand a line separator\u2028are text")
        self.assertIn("PASS", self.run_script("--raw-codes", self.snapshot(clean), code=0))
        for code in ("\x15", "\x7f", "\ue000", "\uf8ff"):
            with self.subTest(code=hex(ord(code))):
                snapshot = self.snapshot(clean, ("doc-2", "body", f"(n {code} 31)"))
                out = self.run_script("--raw-codes", snapshot, code=1)
                self.assertIn(f"U+{ord(code):04X} 1 time(s), first in doc-2", out)
                self.assertIn("FAIL: 1 body or abstract row(s) with a raw glyph code", out)
                accepted = self.file("accepted.txt", "doc-2\n")
                self.run_script("--raw-codes", snapshot, "--accept", accepted, code=0)

    def test_a_raw_code_in_a_caption_is_only_counted(self):
        out = self.run_script("--raw-codes", self.snapshot(("doc-1", "caption", "p \x15 .05")), code=0)
        self.assertIn("1 paragraph rows, 1 with a raw glyph code", out)

    def test_an_empty_snapshot_fails(self):
        self.assertIn("FAIL: no paragraph row", self.run_script("--raw-codes", self.snapshot(), code=1))


if __name__ == "__main__":
    unittest.main()
