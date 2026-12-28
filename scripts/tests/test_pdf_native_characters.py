"""The pymupdf engine's characters where a font does not give them: lone surrogates, unmapped glyphs, the codes of
Type 3 glyphs, noncharacters, letters MuPDF cuts to 16 bits, and the presentation forms U+FB00 to U+FDFF, in the layout
model's pass over a page (the hybrid engine too) as well.

Runs with pytest or with the standard library alone:

  python -m pytest scripts/tests/test_pdf_native_characters.py -q
  python scripts/tests/test_pdf_native_characters.py

The interpreter needs the pymupdf engine's packages (PyMuPDF, pymupdf-layout, pymupdf4llm, onnxruntime).
Each PDF is written here, by hand, into a temporary directory. Its fonts are named and not embedded, but for one
whose glyph names are in the font program only; what matters are their character maps and their glyph names.
"""

import contextlib
import importlib
import importlib.util
import io
import json
import re
import subprocess
import sys
import tempfile
import unicodedata
import unittest
from collections import Counter
from pathlib import Path
from unittest import mock

SIDECAR = Path(__file__).resolve().parents[1] / "archon_pdf_native_sidecar.py"
SURROGATE = re.compile("[\ud800-\udfff]")
# the Latin ligatures and the Hebrew and Arabic presentation forms that Unicode has assigned
FORMS = [chr(code) for code in range(0xFB00, 0xFE00) if unicodedata.category(chr(code)) != "Cn"]


def load_package():
    spec = importlib.util.spec_from_file_location("archon_pdf_native_sidecar", SIDECAR)
    entry = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(entry)
    entry.load_package()
    return [importlib.import_module(f"archon_pdf_native.{name}")
            for name in ("output", "model", "mupdf_layout", "mupdf_chars", "engines")]


output, model, layout, mupdf_chars, engines = load_package()


def to_unicode(entries, code_bytes):
    """A ToUnicode map: {code: UTF-16 code units in hex}."""
    pairs = "".join(f"<{code:0{2 * code_bytes}X}> <{units}>\n" for code, units in entries.items())
    body = ("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapType 2 def /CMapName /T def\n"
            f"1 begincodespacerange <{'00' * code_bytes}> <{'FF' * code_bytes}> endcodespacerange\n"
            f"{len(entries)} beginbfchar\n{pairs}endbfchar endcmap end end")
    return f"<< /Length {len(body)} >>\nstream\n{body}\nendstream"


def type1_font(name, names, program_number, height=500, ascent=900, descent=-200):
    """The two objects of an embedded Type 1 font, the second (its program) numbered `program_number`: one box of
    `height` per name, from code 65 on in the program's own encoding, which the font dictionary does not repeat."""
    def encrypted(data, key):
        out = bytearray()
        for byte in b"\0\0\0\0" + data:
            out.append(byte ^ (key >> 8))
            key = ((out[-1] + key) * 52845 + 22719) & 0xFFFF
        return bytes(out)

    clear = ("%!PS-AdobeFont-1.0: Boxes\n12 dict begin\n/FontName /Boxes def\n/PaintType 0 def\n/FontType 1 def\n"
             "/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding 256 array\n"
             "0 1 255 {1 index exch /.notdef put} for\n"
             + "".join(f"dup {65 + i} /{glyph} put\n" for i, glyph in enumerate(names))
             + "readonly def\n/FontBBox {0 0 600 %d} readonly def\ncurrentdict end\ncurrentfile eexec\n" % height).encode("ascii")
    # 0 600 hsbw, 100 0 rmoveto, 400 hlineto, height vlineto, -400 hlineto, closepath, endchar
    up = [247 + (height - 108) // 256, (height - 108) % 256]
    glyph = encrypted(bytes([139, 248, 236, 13, 239, 139, 21, 248, 36, 6, *up, 7, 252, 36, 6, 9, 14]), 4330)
    private = (b"dup /Private 6 dict dup begin\n/RD {string currentfile exch readstring pop} executeonly def\n"
               b"/ND {noaccess def} executeonly def\n/BlueValues [] def\n/password 5839 def\n"
               b"2 index /CharStrings %d dict dup begin\n" % (len(names) + 1)
               + b"".join(b"/%s %d RD %s ND\n" % (name.encode("ascii"), len(glyph), glyph) for name in (".notdef", *names))
               + b"end\nend\nreadonly put\nput\ndup /FontName get exch definefont pop\nmark currentfile closefile\n")
    private = encrypted(private, 55665)
    return [
        "<< /Type /Font /Subtype /Type1 /FirstChar 65 /LastChar 67 /Widths [600 600 600] "
        f"/BaseFont /{name} /FontDescriptor << /Type /FontDescriptor /FontName /{name} /Flags 4 /FontBBox [0 0 600 {height}] "
        f"/ItalicAngle 0 /Ascent {ascent} /Descent {descent} /CapHeight {height} /StemV 80 "
        f"/FontFile {program_number} 0 R >> >>",
        f"<< /Length {len(clear) + len(private)} /Length1 {len(clear)} /Length2 {len(private)} /Length3 0 >>\nstream\n"
        + (clear + private).decode("latin-1") + "\nendstream",
    ]


def write_pdf(path, lines):
    """One page with a line of text per item: plain ASCII in Helvetica (/F1), or operators of the caller's.
    /F2 is a simple font whose ToUnicode map holds halves of surrogate pairs and one whole pair;
    /F3 a simple font with glyph names and no map; /F4 a CID font without a map; /F5 the same with one;
    /F6 a simple font whose names are mathematical letters and Hangul, and /F7 one with 'Math' in its name;
    /F8 a Type 3 font; /F9 a simple font whose map names noncharacters, U+FFFD, a private-use character and Hangul;
    /F10 an embedded Type 1 font, whose glyph names are in its program only; /F11 another, low glyphs;
    /F12 a CID font that maps a, b and each character of FORMS at its own code."""
    content = ""
    for i, line in enumerate(lines):
        shown = line if line.startswith("/") else f"/F1 12 Tf ({line}) Tj"
        content += f"BT 72 {700 - 40 * i} Td {shown} ET\n"
    cid = ("<< /Type /Font /Subtype /Type0 /BaseFont /Made /Encoding /Identity-H /DescendantFonts [<< /Type /Font "
           "/Subtype /CIDFontType2 /BaseFont /Made /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) "
           "/Supplement 0 >> /DW 600 /FontDescriptor << /Type /FontDescriptor /FontName /Made /Flags 4 "
           "/FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 >> >>]")
    box = "600 0 0 0 600 500 d1 100 0 400 500 re f"
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font "
        "<< /F1 5 0 R /F2 6 0 R /F3 8 0 R /F4 9 0 R /F5 10 0 R /F6 12 0 R /F7 13 0 R /F8 14 0 R /F9 16 0 R "
        "/F10 18 0 R /F11 20 0 R /F12 22 0 R >> >> >>",
        f"<< /Length {len(content)} >>\nstream\n{content}endstream",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 7 0 R >>",
        to_unicode({0x41: "D800", 0x42: "DC65", 0x43: "D835", 0x44: "D835DC66", 0x61: "0061", 0x62: "0062"}, 1),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding << /Type /Encoding "
        "/Differences [1 /summationdisplay /fi1 /space1 65 /unheardof] >> >>",
        cid + " >>",
        cid + " /ToUnicode 11 0 R >>",
        to_unicode({0x0561: "0561", 1: "D718", 2: "D55C", 3: "AC00"}, 2),
        # A is U+1D718, B the syllable U+D55C, C and D the two characters whose low 16 bits are D49C, E U+1D11E
        "<< /Type /Font /Subtype /Type1 /BaseFont /Letters /Encoding << /Type /Encoding "
        "/Differences [65 /u1D718 /uniD55C /u1D49C /uniD49C /u1D11E] >> >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /LettersMath /Encoding << /Type /Encoding "
        "/Differences [65 /uniD718 /u1D465] >> >>",
        "<< /Type /Font /Subtype /Type3 /Name /F8 /FontBBox [0 0 600 500] /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 0 "
        "/LastChar 255 /Widths [" + "600 " * 256 + "] /Resources << >> /CharProcs << /a11 15 0 R /a27 15 0 R /a65 15 0 R "
        "/a132 15 0 R /a133 15 0 R /summationdisplay 15 0 R >> /Encoding << /Type /Encoding "
        "/Differences [11 /a11 20 /summationdisplay 27 /a27 65 /a65 132 /a132 /a133] >> >>",
        f"<< /Length {len(box)} >>\nstream\n{box}\nendstream",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 17 0 R >>",
        to_unicode({0x41: "FFFE", 0x42: "FFFF", 0x44: "FFFD", 0x45: "E010", 0x46: "D718",
                    0x61: "0061", 0x62: "0062"}, 1),
        *type1_font("ABCDEF+Boxes", ["u1D718", "summationdisplay", "unheardof"], 19),
        *type1_font("LowBoxes", ["unheardof"], 21, height=300, ascent=300, descent=0),
        cid + " /ToUnicode 23 0 R >>",
        to_unicode({ord(c): f"{ord(c):04X}" for c in ["a", "b", *FORMS]}, 2),
    ]
    out, offsets = b"%PDF-1.7\n", []
    for i, body in enumerate(objects):
        offsets.append(len(out))
        out += f"{i + 1} 0 obj\n{body}\nendobj\n".encode("latin-1")
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode("ascii")
    out += "".join(f"{offset:010} 00000 n \n" for offset in offsets).encode("ascii")
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode("ascii")
    Path(path).write_bytes(out)


@unittest.skipIf(layout.missing_dependency("pymupdf"), "the pymupdf engine's dependencies are not installed")
class PymupdfEngine(unittest.TestCase):
    def extract(self, *lines):
        """(the text of every block, stderr) of a one-page PDF with these lines."""
        with tempfile.TemporaryDirectory() as tmp:
            pdf = Path(tmp) / "characters.pdf"
            write_pdf(pdf, lines)
            run = subprocess.run([sys.executable, str(SIDECAR), str(pdf), "--engine", "pymupdf"],
                                 capture_output=True, encoding="utf-8", timeout=600, check=False)
        self.assertEqual(run.returncode, 0, run.stderr[-2000:])
        tree = json.loads(run.stdout)
        text = "\n".join(b["html"] for page in tree["children"] for b in page["children"])
        self.assertIsNone(SURROGATE.search(text), ascii(text))
        return text, run.stderr

    def test_a_lone_surrogate_is_dropped_and_counted(self):
        # A is mapped to a high half alone, B to a low half alone
        text, err = self.extract("Before the glyph", "/F2 12 Tf (aAb) Tj", "/F2 12 Tf (bBa) Tj")
        self.assertIn("Before the glyph", text)
        self.assertIn("ab", text)
        self.assertIn("ba", text)
        self.assertIn("lone surrogates dropped: 2", err)

    def test_a_surrogate_pair_in_two_characters_is_one_character(self):
        # C then B are the halves of U+1D465; D is mapped to the whole of U+1D466
        text, err = self.extract("The variables", "/F2 12 Tf (aCBDb) Tj")
        self.assertIn("a\U0001d465\U0001d466b", text)
        self.assertNotIn("lone surrogates", err)

    def test_halves_in_the_wrong_order_are_no_pair(self):
        text, err = self.extract("The variables", "/F2 12 Tf (aBCb) Tj")
        self.assertIn("ab", text)
        self.assertIn("lone surrogates dropped: 2", err)

    def test_a_glyph_without_a_mapping_is_never_a_letter(self):
        # the codes of three glyphs, which read as characters are Armenian, Tamil and Korean letters
        text, err = self.extract("Before the glyphs", "/F4 12 Tf <05610BF71197> Tj", "/F3 12 Tf (A) Tj")
        self.assertIn("���", text)
        self.assertEqual(text.count("�"), 4)
        self.assertNotRegex(text, "[԰-֏஀-௿ᄀ-ᇿ]")
        self.assertNotIn("<p>A</p>", text)
        self.assertIn("glyphs without a character mapping: 4, 4 left as U+FFFD", err)

    def test_a_mapped_letter_of_the_same_script_stays(self):
        text, err = self.extract("Before the letter", "/F5 12 Tf <0561> Tj")
        self.assertIn("ա", text)
        self.assertNotIn("without a character mapping", err)

    def test_a_glyph_the_repair_can_name_is_repaired(self):
        text, err = self.extract("A sum follows", "/F3 12 Tf (\\001) Tj")
        self.assertIn("∑", text)
        self.assertNotIn("�", text)
        self.assertIn("glyphs without a character mapping: 1, 0 left as U+FFFD", err)

    def test_a_glyph_named_in_the_font_program_is_repaired_whatever_its_code(self):
        # B and C of the embedded font: printable codes, which say nothing of the glyph
        text, err = self.extract("A sum follows", "/F10 12 Tf (BC) Tj")
        self.assertIn("∑�", text)
        self.assertIn("glyphs without a character mapping: 2, 1 left as U+FFFD", err)

    def test_a_glyph_is_never_repaired_to_the_character_drawn_over_it(self):
        # a low glyph without a character and a small plus sign inside its box, as a cancelled term has them
        text, err = self.extract("The cancelled sign", "/F11 12 Tf (A) Tj 2 0 Td /F1 4 Tf (+) Tj")
        self.assertEqual((text.count("�"), text.count("+")), (1, 1), text)
        self.assertIn("glyphs without a character mapping: 1, 1 left as U+FFFD; repaired: {}", err)

    def test_a_repaired_ligature_is_its_letters(self):
        text, _err = self.extract("The word", "/F1 12 Tf (of) Tj /F3 12 Tf (\\002) Tj /F1 12 Tf (ce) Tj")
        self.assertIn("office", text)

    def test_a_glyph_repaired_to_a_space_parts_the_words(self):
        text, _err = self.extract("Two words", "/F1 12 Tf (left) Tj /F3 12 Tf (\\003) Tj /F1 12 Tf (right) Tj")
        self.assertIn("left right", text)

    def test_a_letter_cut_to_16_bits_is_restored_by_the_glyph_name(self):
        # the name is in the font dictionary (A of /F6, E a musical sign), and in the font program alone (A of /F10)
        text, err = self.extract("The letters", "/F6 12 Tf (A) Tj", "/F6 12 Tf (E) Tj", "/F10 12 Tf (A) Tj")
        self.assertEqual(re.findall("[\U0001d100-\U0001d7ff]", text), ["\U0001d718", "\U0001d11e", "\U0001d718"])
        self.assertNotRegex(text, "[가-\ud7ff]")
        self.assertIn("math characters restored from 16-bit truncation: 3 ", err)

    def test_real_hangul_stays(self):
        # named in the font dictionary, in a font with 'Math' in its name too; given by the map of a CID font and of a
        # simple font; and a name of the same low 16 bits beside it does not decide
        text, err = self.extract("The syllables", "/F6 12 Tf (B) Tj", "/F7 12 Tf (A) Tj", "/F5 12 Tf <000100020003> Tj",
                                 "/F9 12 Tf (F) Tj", "/F6 12 Tf (D) Tj")
        self.assertEqual(re.findall("[가-\ud7ff]", text), list("한휘휘한가휘풜"))
        self.assertNotRegex(text, "[\U0001d100-\U0001d7ff]")
        self.assertIn("restored from 16-bit truncation: 0 ", err)

    def test_a_type_3_glyph_code_is_never_a_control_character(self):
        # MuPDF returns the code of a Type 3 glyph for its character; the names of 11, 27, 132 and 133 say nothing, and
        # 11, 27 and 133 are white space to Python: they vanished. The name of 20 does say what it is
        text, err = self.extract("Before the glyphs", "/F8 12 Tf (A\\013A\\033A\\204A\\205A) Tj", "/F8 12 Tf (A\\024A) Tj")
        self.assertIn("A�A�A�A�A", text)
        self.assertIn("A∑A", text)
        self.assertIn("control codes and noncharacters read as unmapped glyphs: 4\n", err)
        self.assertIn("glyphs without a character mapping: 5, 4 left as U+FFFD", err)

    def test_a_noncharacter_is_not_written_and_a_real_replacement_or_private_character_stays(self):
        text, err = self.extract("Before the glyphs", "/F9 12 Tf (aAaBb) Tj", "/F9 12 Tf (aDb) Tj", "/F9 12 Tf (aEb) Tj")
        self.assertIn("a�a�b", text)
        self.assertIn("a�b", text)
        self.assertIn("a\ue010b", text)
        self.assertIn("control codes and noncharacters read as unmapped glyphs: 2\n", err)

    def test_a_page_where_every_character_is_in_doubt(self):
        text, err = self.extract("/F8 12 Tf (\\013\\204\\013) Tj", "/F4 12 Tf <05610BF7> Tj", "/F9 12 Tf (AB) Tj")
        self.assertEqual(re.sub(r"<[^>]*>|\s", "", text), "�" * 7)
        self.assertIn("glyphs without a character mapping: 7, 7 left as U+FFFD", err)


    @staticmethod
    def forms(text):
        """The operators that set `text` in the font of the presentation forms."""
        return "/F12 12 Tf <" + "".join(f"{ord(c):04X}" for c in text) + "> Tj"

    def test_each_presentation_form_is_read(self):
        # the ornate parentheses of Arabic text, the Arabic pedagogical signs and the Hebrew point varika have no
        # other form; a ligature and a letter in one of its shapes are read as their letters
        lines = [self.forms("a" + "a".join(FORMS[i:i + 30]) + "a") for i in range(0, len(FORMS), 30)]
        read = re.sub(r"<[^>]*>|\s", "", self.extract(*lines[:12])[0] + self.extract(*lines[12:])[0])
        for c in FORMS:
            letters = "".join(unicodedata.normalize("NFKC", c).split())
            self.assertIn(f"a{letters}a", read, f"U+{ord(c):04X}")

    def test_a_ligature_reads_alike_beside_a_character_that_is_none(self):
        ligatures = "a\ufb00b\ufb01a\ufb02b\ufb03a\ufb04b\ufb05a\ufb06b"
        alone, _err = self.extract(self.forms(ligatures))
        beside, _err = self.extract(self.forms(ligatures), self.forms("a\ufd3eb\ufd3fa"))
        self.assertIn("<p>affbfiaflbffiafflbstastb</p>", alone)
        self.assertIn("affbfiaflbffiafflbstastb", beside)
        self.assertIn("a\ufd3eb\ufd3fa", beside)

    def test_a_table_that_keeps_the_layout_librarys_text_is_marked_too(self):
        # a table without a cell matrix, as the layout step hands it over: its text is not the engine's own
        table = ((60, 60, 300, 110), [["Term", "f\x0bx"], ["cut", "휘"]], None, 0)
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stderr(io.StringIO()) as err:
            pdf = Path(tmp) / "table.pdf"
            write_pdf(pdf, ["Covered by the table", "/F6 12 Tf (A) Tj"])
            with mock.patch.object(engines, "layout_tables", return_value={0: [table]}):
                _dims, blocks = engines.extract_pymupdf(str(pdf))
        self.assertEqual([b.html for b in blocks if b.kind == "Table"],
                         ["<table><tr><td>Term</td><td>f�x</td></tr><tr><td>cut</td><td>\U0001d718</td></tr></table>"])
        self.assertIn("control codes and noncharacters read as unmapped glyphs: 1\n", err.getvalue())


@unittest.skipIf(layout.missing_dependency("hybrid"), "the hybrid engine's dependencies are not installed")
class LayoutPass(unittest.TestCase):
    """The layout model's library reads the characters of a ruled table itself and raises on U+FD3E and U+FD3F."""
    WARNED = "pdf-native warning: "

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.pdf = Path(folder.name) / "ornate.pdf"

    def write(self, text, turned=False):
        """A ruled table with `text` in its first cell below a line of prose, or a page whose text runs upwards."""
        boxes = [f"70 {650 - 40 * row} {width} 40 re S" for row in range(3) for width in (150, 300)]
        rules = " ET 1 w " + " ".join(boxes) + " BT 72 560 Td "
        lines = ["Prose above the table", PymupdfEngine.forms(text) + rules + "/F1 12 Tf (below) Tj"]
        lines += ["/F1 12 Tf 150 %d Td (cell) Tj" % (40 * n) for n in range(2)]
        if turned:
            lines = [f"/F1 12 Tf 0 1 -1 0 {100 + 20 * n} 200 Tm (A line of running text that is turned) Tj" for n in range(8)]
        write_pdf(self.pdf, lines)

    def test_the_pdf_is_read_without_layout_tables_and_a_warning_names_it(self):
        self.write("a\ufd3eb\ufd3fa")
        for engine in ("hybrid", "pymupdf"):
            with self.subTest(engine):
                run = subprocess.run([sys.executable, str(SIDECAR), str(self.pdf), "--engine", engine],
                                     capture_output=True, encoding="utf-8", timeout=600, check=False)
                self.assertEqual(run.returncode, 0, run.stderr[-2000:])
                self.assertIn("Prose above the table", run.stdout)
                self.assertIn("a\ufd3eb\ufd3fa", run.stdout)
                warned = [line for line in run.stderr.split("\n") if line.startswith(self.WARNED)]
                self.assertEqual(len(warned), 1, run.stderr)
                self.assertIn(str(self.pdf), warned[0])
                self.assertIn("without layout tables", warned[0])

    def test_one_page_that_cannot_be_read_costs_the_other_pages_nothing(self):
        import pymupdf
        import pymupdf4llm
        with pymupdf.open() as pages:
            for text in ("ab", "a\ufd3eb\ufd3fa", "cd"):
                self.write(text)
                with pymupdf.open(self.pdf) as page:
                    pages.insert_pdf(page)
            pages.save(self.pdf.with_name("pages.pdf"))
        self.pdf = self.pdf.with_name("pages.pdf")
        grid = [["ab", "cell"], ["b", "cell"], ["c", "cell"]]

        def entries(library, doc, read=layout._layout_entries):
            """The real pass, for the fault, and a table on each page that it can read."""
            read(library, doc)
            return {n: [((72, 72, 300, 190), grid, None)] for n in range(len(doc))}, {0: [(1, 2, 3, 4)]}, 1

        with pymupdf.open(self.pdf) as doc, self.assertRaises(SystemError):
            entries(pymupdf4llm, doc)
        figures = {}
        with mock.patch.object(layout, "_layout_entries", entries), contextlib.redirect_stderr(io.StringIO()) as err:
            tables = layout.layout_tables(str(self.pdf), figures)
        self.assertEqual(sorted(tables), [0, 2])
        self.assertEqual([figures[n] for n in range(3)], [[[1, 2, 3, 4]], [], [[1, 2, 3, 4]]])
        warned = [line for line in err.getvalue().split("\n") if line.startswith(self.WARNED)]
        self.assertEqual(len(warned), 1, err.getvalue())
        self.assertIn(f"{self.WARNED}page 2 of {self.pdf}: read without layout tables", warned[0])

    def test_turned_pages_that_cannot_be_read_again_are_named(self):
        self.write("", turned=True)
        passes = []

        def entries(_library, doc):
            passes.append(len(doc))
            if len(passes) == 2:
                raise SystemError("returned a result with an exception set") from ValueError("chr() arg not in range")
            return {0: [((0, 0, 9, 9), [["a"], ["b"]], None)]}, {}, 0

        with mock.patch.object(layout, "_layout_entries", entries), contextlib.redirect_stderr(io.StringIO()) as err:
            self.assertEqual(layout.layout_tables(str(self.pdf)), {})
        self.assertEqual(passes, [1, 1])
        self.assertIn(f"{self.WARNED}page 1 of {self.pdf}: read without layout tables", err.getvalue())

    def test_of_several_turned_pages_the_one_that_cannot_be_read_is_named(self):
        import pymupdf
        with pymupdf.open() as pages:
            for turned in (False, True, False, True):
                self.write("ab", turned=turned)
                with pymupdf.open(self.pdf) as page:
                    pages.insert_pdf(page)
            pages.save(self.pdf.with_name("pages.pdf"))
        self.pdf = self.pdf.with_name("pages.pdf")
        passes = []

        def entries(_library, doc):
            """The whole document, the two turned pages together, then each of them: the second cannot be read."""
            passes.append(len(doc))
            if len(passes) in (2, 4):
                raise SystemError("returned a result with an exception set") from ValueError("chr() arg not in range")
            return {}, {}, 0

        with mock.patch.object(layout, "_layout_entries", entries), contextlib.redirect_stderr(io.StringIO()) as err:
            layout.layout_tables(str(self.pdf))
        self.assertEqual(passes, [4, 2, 1, 1])
        warned = [line for line in err.getvalue().split("\n") if line.startswith(self.WARNED)]
        self.assertEqual(len(warned), 1, err.getvalue())
        self.assertTrue(warned[0].startswith(f"{self.WARNED}page 4 of {self.pdf}: read without layout tables"), warned[0])

    def test_the_codec_s_own_error_for_a_character_is_the_same_fault(self):
        self.write("ab")
        error = SystemError("returned a result with an exception set")
        error.__cause__ = UnicodeEncodeError("utf-8", "\ud800", 0, 1, "surrogates not allowed")
        with mock.patch.object(layout, "_layout_entries", side_effect=error), \
                contextlib.redirect_stderr(io.StringIO()) as err:
            self.assertEqual(layout.layout_tables(str(self.pdf)), {})
        self.assertIn(f"{self.WARNED}{self.pdf}: read without layout tables", err.getvalue())

    def test_any_other_exception_stays_an_error(self):
        self.write("ab")
        other = [SystemError("returned a result with an exception set") for _ in range(3)]
        for error, cause in zip(other, (ValueError("bad rect"), ValueError("page not in document"), KeyError("a"))):
            error.__cause__ = cause
        for error in (ValueError("chr() arg"), RuntimeError("no"), SystemError("bad call"), MemoryError(), *other):
            with self.subTest(repr(error)), contextlib.redirect_stderr(io.StringIO()):
                with mock.patch.object(layout, "_layout_entries", side_effect=error), self.assertRaises(type(error)):
                    layout.layout_tables(str(self.pdf))


class CutLetters(unittest.TestCase):
    """Letters cut to 16 bits where no glyph name helps, and cells that keep another library's text, without fonts."""

    def test_a_font_whose_names_say_nothing_is_judged_by_its_own_name(self):
        stats = Counter()
        self.assertEqual([mupdf_chars.restore_math_char(c, "LibertineMathMI", stats) for c in "휘가x"],
                         ["\U0001d718", "가", "x"])
        self.assertEqual(mupdf_chars.restore_math_char("휘", "Batang", stats), "휘")
        self.assertEqual(stats, {"math_restored": 1, "hangul_left": 2})

    def test_a_cell_holds_no_control_character_and_no_noncharacter(self):
        stats = Counter()
        self.assertEqual(mupdf_chars.kept_cell("a\x0bb\x84\ufdd0\uffff\tc\n\ue010�휘", False, stats), "a�b���\tc\n\ue010�휘")
        self.assertEqual(stats["no_character"], 4)

    def test_cut_letters_are_restored_only_in_a_document_without_hangul(self):
        stats = Counter(math_restored=2)
        self.assertEqual(mupdf_chars.kept_cell("휘가", mupdf_chars.cells_hold_cut_letters(stats), stats), "\U0001d718가")
        for kept in "휘가":
            stats = Counter(math_restored=2)
            mupdf_chars.restore_math_char(kept, "Batang", stats)
            self.assertFalse(mupdf_chars.cells_hold_cut_letters(stats), kept)


class Tree(unittest.TestCase):
    def test_a_surrogate_from_any_other_source_is_not_written(self):
        # a table cell can hold the text of another library, which did not pass the engine's characters
        table = model.RawBlock(0)
        table.x0, table.y0, table.x1, table.y1 = 72, 72, 300, 120
        table.kind, table.html = "Table", "<table><tr><td>a\ud800b</td><td>𝑥</td><td>\ud835\udc66</td></tr></table>"
        with contextlib.redirect_stderr(io.StringIO()) as err:
            tree = output.to_marker_json({0: (612.0, 792.0)}, [table], 10.0)
        self.assertEqual(tree["children"][0]["children"][0]["html"],
                         "<table><tr><td>ab</td><td>\U0001d465</td><td>\U0001d466</td></tr></table>")
        self.assertEqual(err.getvalue(), "pdf-native: lone surrogates dropped from the markup: 1\n")


if __name__ == "__main__":
    unittest.main()
