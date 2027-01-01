# Implemented: no equation recognition in the default run

- **Status:** Implemented
- **Date:** 2026-12-15 (decided on 2026-11-16)
- **Area:** native PDF extraction — [`scripts/archon_pdf_native/equations.py`](../../../scripts/archon_pdf_native/equations.py), [`native_equations.py`](../../../scripts/archon_pdf_native/native_equations.py)
- **User-facing page:** [environment variables](../../ingestion/native-extraction-environment.md)

## The decision

The native route does not turn equations into LaTeX. A display formula it recognizes as one keeps the
characters the PDF gives for it, in a block of kind `Equation` (`mark_native_equations`), so it is not
mixed into the prose. Inline math stays in its sentence.

The sidecar can also merge LaTeX that another program has recognized. `ARCHON_EQUATIONS_DIR` names a
folder of records, one `<sha256 of the PDF>.json` per PDF. This is experimental: the program that writes
the records is not in this repository, and their format may change. With the variable unset, nothing is
merged.

## What was turned down

**Ship the recognition pass**, as a stage of the ingest or behind a policy key that is off by default. It
runs Marker over each PDF, keeps the display equations, and checks with `pdflatex` that each one can be
drawn.

- **It needs a second model stack.** The native route uses no OCR and no GPU. The pass needs Marker, a
  GPU to be practical, and a TeX installation.
- **Its output is a model's reading.** The words the native route stores can be checked against
  `pdftotext`. Recognized LaTeX can be wrong and still look right, and nothing in the file shows it.
- **A quote of the printed symbols does not match LaTeX.**
  [`quote_verify_equations.rs`](../../../crates/archon-docs/src/quote_verify_equations.rs) can step over
  an equation inside a quote, but it cannot match the equation itself.

**Remove the merge too.** The merge does nothing until someone sets the variable, and keeping it lets
anyone try a recognition pass without changing archon. A value that is not a folder is refused before any
sidecar runs (`check_equations_dir` in
[`pdf_native_env.rs`](../../../crates/archon-docs/src/pdf_native_env.rs)).

## What it costs

A formula's text comes in the order poppler reads it, which flattens fractions and exponents, and a
search for an equation's LaTeX does not find it. A PDF that goes through Marker still gets Marker's own
LaTeX.

## What would change this

- **A recognizer that runs on a CPU** with the packages the native route already installs.
- **Users who need to search or cite equations.** Then ship the pass as a stage of its own, off by
  default, with a fixed record format and its LaTeX checked by hand on a set of public PDFs.
