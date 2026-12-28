#!/usr/bin/env python3
"""Write the two papers of the store-1.9.3 fixture. Standard library only, same bytes every run.

    python3 make_papers.py <folder>

`garden-survey.pdf` has two pages: a title, headings, body paragraphs and one ruled table with a
caption. `meeting-notes.txt` is plain text. Everything in them is invented.
"""

import sys
from pathlib import Path

TITLE = "A Survey of Four Roof Gardens"

INTRO = [
    "Roof gardens keep rain water for some hours after a storm. This survey",
    "measured four invented gardens over one invented summer. Each garden had",
    "a layer of soil, a drain and a small weather station beside the door.",
]
METHOD = [
    "Every morning a volunteer read the rain gauge and weighed one tray of",
    "soil. The tray was dried in an oven and weighed again. The difference",
    "between the two weights is the water that the soil had kept.",
]
RESULT = [
    "The garden with the deepest soil kept the most water. Moss kept more",
    "water than grass at the same depth. The oldest garden drained slowly",
    "because leaves had closed part of its drain.",
]
CLOSING = [
    "A deeper layer of soil is the simplest way to keep more water. A roof",
    "has to carry the weight of the wet soil, so an engineer should check",
    "the building before the garden is made deeper.",
]
TABLE = [
    ["Garden", "Depth in cm", "Water kept in mm"],
    ["North", "8", "11"],
    ["South", "12", "17"],
    ["East", "15", "22"],
    ["West", "6", "9"],
]

NOTES = """Meeting notes of the roof garden group

The group met in the library. Seven members came. The minutes of the last meeting were accepted.

The pump on the north roof needs a new filter. Two members will buy the filter and fit it before the
first frost. The old filter goes to the workshop.

The group will plant thyme and sedum in spring. Both plants need little water and little soil.
"""


def text(font: str, size: int, x: int, y: int, line: str) -> str:
    return f"BT /{font} {size} Tf {x} {y} Td ({line}) Tj ET\n"


def paragraph(y: int, lines: list[str]) -> str:
    return "".join(text("F1", 11, 72, y - 14 * i, line) for i, line in enumerate(lines))


def page_one() -> str:
    return (
        text("F2", 18, 72, 730, TITLE)
        + text("F2", 14, 72, 690, "1 Introduction")
        + paragraph(665, INTRO)
        + text("F2", 14, 72, 600, "2 Method")
        + paragraph(575, METHOD)
    )


def page_two() -> str:
    xs, top, row = [72, 192, 312, 462], 600, 20
    bottom = top - row * len(TABLE)
    out = text("F2", 14, 72, 730, "3 Results") + paragraph(705, RESULT)
    out += text("F1", 10, 72, 612, "Table 1. Soil depth and water kept in each garden.")
    for i in range(len(TABLE) + 1):
        out += f"{xs[0]} {top - row * i} m {xs[-1]} {top - row * i} l S\n"
    for x in xs:
        out += f"{x} {top} m {x} {bottom} l S\n"
    for r, cells in enumerate(TABLE):
        for c, cell in enumerate(cells):
            out += text("F1", 10, xs[c] + 6, top - row * r - 14, cell)
    return out + text("F2", 14, 72, 450, "4 Conclusion") + paragraph(425, CLOSING)


def pdf(pages: list[str]) -> bytes:
    kids = " ".join(f"{5 + 2 * i} 0 R" for i in range(len(pages)))
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Kids [{kids}] /Count {len(pages)} >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>",
    ]
    for i, content in enumerate(pages):
        objects.append(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources "
            f"<< /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {6 + 2 * i} 0 R >>"
        )
        objects.append(f"<< /Length {len(content)} >>\nstream\n{content}endstream")
    out, offsets = b"%PDF-1.4\n", []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n{body}\nendobj\n".encode("ascii")
    xref = len(out)
    table = "".join(f"{offset:010} 00000 n \n" for offset in offsets)
    size = len(objects) + 1
    tail = f"xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<< /Size {size} /Root 1 0 R >>\n"
    return out + f"{tail}startxref\n{xref}\n%%EOF\n".encode("ascii")


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit("usage: make_papers.py <folder>")
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "garden-survey.pdf").write_bytes(pdf([page_one(), page_two()]))
    (folder / "meeting-notes.txt").write_bytes(NOTES.encode("ascii"))


if __name__ == "__main__":
    main()
