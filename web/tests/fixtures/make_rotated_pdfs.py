#!/usr/bin/env python3
"""Write the two rotated PDF fixtures of the web tests. Standard library only, same bytes every run.

    python3 make_rotated_pdfs.py <folder>

`rotated-90.pdf` is one letter page (media box 0 0 612 792) shown at /Rotate 90.
`rotated-cropped.pdf` has three pages at /Rotate 90, 180 and 270, each with a media box offset
from the origin (-30 -20 642 812) and a crop box inside it (10 25 600 770). Every page has a text
layer of plain Helvetica lines and no image, so the PDF tools read it as born-digital. Everything
in them is invented.
"""

import sys
from pathlib import Path

PAGES = [
    (
        "Notes on an Invented Footbridge",
        [
            "A small footbridge crosses an invented stream behind a school.",
            "Its deck is made of oak planks laid across two steel beams.",
            "In wet weather the planks swell and the gaps between them close.",
            "In dry weather the gaps open again by about two millimetres.",
            "A caretaker walks over the bridge every morning and listens",
            "for loose planks. A loose plank knocks when it is stepped on.",
        ],
    ),
    (
        "Second Page: the Handrail",
        [
            "The handrail is a round steel tube painted green.",
            "Children hold it on the way to the playing field.",
            "The paint wears through where most hands touch the rail.",
            "Each spring the worn places are cleaned and painted again.",
        ],
    ),
    (
        "Third Page: the Stream",
        [
            "The stream is shallow for most of the year.",
            "After a storm it rises close to the underside of the deck.",
            "A post beside the bank is marked in steps of ten centimetres,",
            "so the caretaker can write down how high the water came.",
        ],
    ),
]


def escape(line: str) -> str:
    return line.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")


def text(font: str, size: int, x: int, y: int, line: str) -> str:
    return f"BT /{font} {size} Tf {x} {y} Td ({escape(line)}) Tj ET\n"


def page(title: str, lines: list[str]) -> str:
    out = text("F2", 18, 72, 720, title)
    return out + "".join(text("F1", 11, 72, 690 - 16 * i, line) for i, line in enumerate(lines))


def pdf(title: str, pages: list[tuple[str, int]], media: str, crop: str | None) -> bytes:
    kids = " ".join(f"{5 + 2 * i} 0 R" for i in range(len(pages)))
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Kids [{kids}] /Count {len(pages)} >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>",
    ]
    boxes = f"/MediaBox [{media}]" + (f" /CropBox [{crop}]" if crop else "")
    for i, (content, rotate) in enumerate(pages):
        objects.append(
            f"<< /Type /Page /Parent 2 0 R {boxes} /Rotate {rotate} /Resources "
            f"<< /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {6 + 2 * i} 0 R >>"
        )
        objects.append(f"<< /Length {len(content)} >>\nstream\n{content}endstream")
    objects.append(f"<< /Title ({escape(title)}) >>")
    info = len(objects)
    out, offsets = b"%PDF-1.4\n", []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n{body}\nendobj\n".encode("ascii")
    xref = len(out)
    table = "".join(f"{offset:010} 00000 n \n" for offset in offsets)
    size = len(objects) + 1
    tail = (
        f"xref\n0 {size}\n0000000000 65535 f \n{table}"
        f"trailer\n<< /Size {size} /Root 1 0 R /Info {info} 0 R >>\n"
    )
    return out + f"{tail}startxref\n{xref}\n%%EOF\n".encode("ascii")


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit("usage: make_rotated_pdfs.py <folder>")
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    first = page(*PAGES[0])
    (folder / "rotated-90.pdf").write_bytes(
        pdf("rotated-90: one page of invented text at /Rotate 90", [(first, 90)], "0 0 612 792", None)
    )
    three = [(page(*p), rotate) for p, rotate in zip(PAGES, [90, 180, 270])]
    (folder / "rotated-cropped.pdf").write_bytes(
        pdf(
            "rotated-cropped: invented text at /Rotate 90, 180 and 270, media box offset, crop box inside",
            three,
            "-30 -20 642 812",
            "10 25 600 770",
        )
    )


if __name__ == "__main__":
    main()
