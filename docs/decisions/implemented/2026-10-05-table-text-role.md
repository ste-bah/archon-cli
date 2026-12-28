# Implemented: text of an unrecognized table has a role of its own, `table-text`

- **Status:** Implemented
- **Date:** 2026-10-05
- **Area:** native PDF extraction — [`scripts/archon_pdf_native/text_kinds.py`](../../../scripts/archon_pdf_native/text_kinds.py) (`mark_table_text`); the paragraph layer — [`paragraphs_sections.rs`](../../../crates/archon-knowledge/src/paragraphs_sections.rs) (`ROLES`), [`annotations.rs`](../../../crates/archon-knowledge/src/annotations.rs) (`ANNOTATABLE_ROLES`)
- **User-facing page:** [paragraph roles](../../ingestion/paragraphs.md#roles)

## The decision

Two kinds of text get the block kind `TableText` and the role `table-text`:

- text in the box of a table that the extraction refused because its cells hold paragraphs;
- table text set sideways on a page of sideways text.

Before, both were `FigureText` with the role `figure-text`, like the labels of a figure and the lines of a code
listing. Those keep it. Words, order and boxes do not change, and every rule of the paragraph builder treats
the two roles alike. The difference is for the readers of the layer: an annotation can be imported for a
`table-text` paragraph and not for a `figure-text` one.

The builder stops on a role that is not in `ROLES`, so a new role cannot appear unseen.

## Why

A value printed only in such a table, for example in a systematic review's table of included studies, could not be
annotated. To an annotator the value was not in the paper.

## What was measured

On 499 PDFs of journal papers, with this change alone:

- 866 blocks in 41 PDFs changed from `FigureText` to `TableText`, and nothing else in the extraction did.
- The paragraph layer kept its 120,018 rows and their ids. 828 rows, with 15,146 words, changed from `figure-text`
  to `table-text`, which leaves 9,258 of 10,086 `figure-text` rows. Tables and figures were identical.
- 50 of the changed rows were compared with the page: 49 were table text, and one was a table's caption.

Many blocks are short: 364 of the 866 have fewer than 4 words, such as row labels (`Methods`), test names, codes
(`NA`) and single values. An annotator that skips rows under 4 words still reads 498 of the 828 rows (60.1 %) and
14,520 of their 15,146 words (95.9 %). Archon does not set such a floor.

## What was turned down

- **Keep `figure-text` and annotate the rows that lie in a table's box.** The role would go on meaning three things,
  and every reader would need the boxes to tell a table's text from a figure's or from code.
- **Leave the text out and count it.** The values would still be missing.
