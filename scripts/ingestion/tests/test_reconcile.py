"""reconcile.py: a list of file hashes against the store, in both directions."""
import unittest

from stand_in import CheckCase, document, sha256


class Reconcile(CheckCase):
    script = "reconcile.py"

    def setUp(self):
        super().setUp()
        self.paths = [self.pdf(f"papers/{name}.pdf", [[f"The text of paper {name}."]]) for name in "abc"]
        self.store = [document(i, p) for i, p in enumerate(self.paths)]
        self.rows = [f"{sha256(p.read_bytes())}\tpapers/{p.name}" for p in self.paths]

    def manifest(self, rows=None, header="sha256\tfilename"):
        return self.file("manifest.tsv", "\n".join([header, *(self.rows if rows is None else rows)]) + "\n")

    def test_a_complete_store_passes(self):
        out = self.check(self.store, self.manifest(), code=0)
        self.assertIn("manifest lines: 3; documents in the store: 3; matched: 3; problems: 0", out)

    def test_a_changed_hash_is_reported_from_both_sides(self):
        self.rows[1] = "0" * 64 + "\tpapers/b.pdf"
        out = self.check(self.store, self.manifest(), code=1)
        self.assertIn("in the manifest but not Ingested: b.pdf", out)
        self.assertRegex(out, r"in the store but not in the manifest: \S+/b\.pdf")
        self.assertIn("matched: 2; problems: 2", out)

    def test_a_document_that_failed_to_ingest_is_reported(self):
        self.store[2]["status"] = "Failed"
        out = self.check(self.store, self.manifest(), code=1)
        self.assertIn("not Ingested (Failed)", out)
        self.assertIn("in the manifest but not Ingested: c.pdf", out)

    def test_other_problems_one_at_a_time(self):
        twice = [*self.store, {**self.store[0], "id": "doc-00000000-0000-0000-0000-000000000009"}]
        cases = [(twice, self.rows, "two Ingested documents with one sha256"),
                 (self.store, [*self.rows, self.rows[0]], "two manifest lines with one sha256: a.pdf and a.pdf"),
                 (self.store, [self.rows[0].replace("a.pdf", "z.pdf"), *self.rows[1:]], "file names differ")]
        for store, rows, problem in cases:
            with self.subTest(problem=problem):
                out = self.check(store, self.manifest(rows), code=1)
                self.assertIn(problem, out)
                self.assertIn("problems: 1", out)

    def test_under_leaves_other_folders_out(self):
        self.store.append(document(7, self.pdf("papers-old/d.pdf")))
        self.assertIn("papers-old", self.check(self.store, self.manifest(), code=1))
        self.assertIn("documents in the store: 3", self.check(self.store, self.manifest(), "--under", "papers", code=0))

    def test_nothing_to_compare_fails(self):
        self.assertIn("lists no file", self.check(self.store, self.manifest([]), code=1))
        self.assertIn("the store has no document", self.check([], self.manifest(), code=1))
        self.assertIn("no document under", self.check(self.store, self.manifest(), "--under", "elsewhere", code=1))

    def test_a_manifest_that_cannot_be_read_is_an_error(self):
        self.assertIn("no column sha256", self.check(self.store, self.manifest(header="hash\tfilename"), code=2))
        self.assertIn(":2 does not hold a sha256", self.check(self.store, self.manifest(["abc\ta.pdf"]), code=2))
        self.assertIn("cannot read", self.check(self.store, "no-such-manifest.tsv", code=2))


if __name__ == "__main__":
    unittest.main()
