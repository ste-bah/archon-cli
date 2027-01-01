# Implemented: the PDF sidecar's default interpreter is `python` on Windows, `python3` elsewhere

- **Status:** Implemented
- **Date:** 2026-12-06
- **Area:** native PDF extraction — [`crates/archon-docs/src/pdf_native_env.rs`](../../../crates/archon-docs/src/pdf_native_env.rs) (`default_interpreter`)
- **User-facing page:** [which interpreter runs the sidecar](../../ingestion/native-extraction-resolution.md#which-interpreter-runs-it)
- **Changed since:** the user's own environment, `.archon/venv-native` in the home folder, now comes before this default
  ([the note](2026-12-15-programs-come-from-the-user.md)).

## The decision

When nothing names an interpreter, archon starts `python` on Windows and `python3` everywhere else. Before, it was
`python3` on every system. The installer from python.org puts `python.exe` and the `py` launcher on a Windows machine,
but no `python3.exe`, so the sidecar did not start there.

The default comes last. `pdf_native_python` in the user's or the system's policy wins, then `ARCHON_PDF_NATIVE_PYTHON`, then
the user's environment. The tests start their stand-in sidecars with the same function.

A machine without any Python still gets an error, which names the interpreter that was tried and the install step.

## What was turned down

- **`py -3` on Windows.** The launcher is optional in the python.org installer, and the Python of the Microsoft Store
  and conda come without it. It is also two words, a program and an argument, where the setting holds one program.
- **Try `python3`, then `python`.** Archon would take whichever answers first. That one may lack the engine's
  packages, and the error would come later and say less.

## What it does not cover

The Marker sidecar ([`marker_source.rs`](../../../crates/archon-docs/src/marker_source.rs)) and RapidOCR
([`ocr/rapid.rs`](../../../crates/archon-docs/src/ocr/rapid.rs)) still end at `python3` on every system when nothing else is
found.
