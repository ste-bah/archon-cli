# Native extraction: environment variables

Every variable the native PDF route reads, what it means, and who reads it. All of them are
optional: with none set, the route runs the engine that the policy names (`tsv` when it names none;
[the engines](engines.md)) with the script and interpreter found
as [native-extraction-resolution.md](native-extraction-resolution.md) describes, and everything it
derives is written under the workspace's `.archon/`.

| Variable | Read by | Meaning |
|---|---|---|
| `ARCHON_PDF_NATIVE_SCRIPT` | archon (`pdf_native_script.rs`) | The sidecar script. Set and not empty, it is the only place looked (after `pdf_native_script` in your own policy). |
| `ARCHON_PDF_NATIVE_PYTHON` | archon (`pdf_native_env.rs`) | The sidecar's interpreter, when `pdf_native_python` in your own policy names none. Else `~/.archon/venv-native`, else the platform's `python3` (`python` on Windows). [The whole order](native-extraction-resolution.md#which-interpreter-runs-it). |
| `ARCHON_PDFTOTEXT_BIN` | archon (`tool_path.rs`) and the sidecar | The `pdftotext` of poppler: a full path, or the name of a command on the `PATH`. Unset, the first one on the `PATH`. archon hands the sidecar the full path of the one it found. Neither looks in the current folder. A relative path, or a program that is not there, stops the run before anything is stored. |
| `ARCHON_PDF_NATIVE_TIMEOUT_SECS` | archon (`pdf_native_env.rs`) | Wall-clock bound on one sidecar run, in seconds (default 300). A run that takes longer is stopped; on Linux, a `pdftotext` that it started ends with it at once. |
| `ARCHON_PDF_NATIVE_JOBS` | archon (`pdf_native_source.rs`) | How many sidecars an ingest or reprocess run keeps going at once (a whole number ≥ 1). Unset: the core count, capped so the sidecars fit in 70 % of the memory available. |
| `ARCHON_PDF_NATIVE_ORT_THREADS` | the sidecar (`hybrid` and `pymupdf`) | ONNX Runtime intra-op threads per sidecar process; 0 keeps ONNX Runtime's default. |
| `ARCHON_ADMISSIBILITY` | archon (`admissibility.rs`) | The admission gate for ingested evidence: `enforce` (default), `warn`, or `off`. |
| `ARCHON_EQUATIONS_DIR` | the sidecar; checked by archon | **Experimental.** A folder of equation-pass records, one `<sha256 of the PDF>.json` per PDF, which the sidecar merges into its extraction as display equations; it writes what it merged to `merged/<sha256>.json` beside them. |

## `ARCHON_EQUATIONS_DIR` is experimental

Unset (or empty), nothing happens: no equations are merged and nothing is checked. The records
are produced by a separate equation pass that this repository does not ship, so the variable is
for experiments with such a pass, and its record format may change.

Set, it must name a folder. One that is not there (or a file) is refused before any sidecar runs:

```
Validation error: ARCHON_EQUATIONS_DIR is set to <path>, which is not a folder ...
```

and the run stops on the first born-digital PDF: an ingest registers it `Failed`, a reprocess leaves it as it was
([what a failure does to the run](native-extraction-resolution.md#what-a-failure-does-to-the-run-and-its-exit-status)).
Once the folder exists or the variable is unset, the same ingest processes it again. A folder without a record for some PDF is not an error: the sidecar says
`no record ... — no equations merged` on stderr and extracts that PDF without equations.

## Variables other programs read

archon reads none of these itself. It knows the names, so it does not warn about one that is set in
the environment it starts in.

| Variable | Read by | Meaning |
|---|---|---|
| `ARCHON_PDF_NATIVE_VENV` | `scripts/install-system-deps.sh` and `.ps1` only | Where the install step creates the sidecar's venv (default `~/.archon/venv-native`, under `sudo` in the home folder of the caller). archon does not look there by it: name the interpreter of a venv elsewhere with `ARCHON_PDF_NATIVE_PYTHON`, or with `pdf_native_python` in your own policy. |
| `ARCHON_MARKER_PAGE_OCR` | the Marker sidecar (`scripts/archon_marker/convert.py`) | `off`: every page keeps the PDF's own text, none is re-read by the recognition model. |
| `ARCHON_MARKER_EQUATION_TRIM` | the Marker sidecar (`scripts/archon_marker/equation_patches.py`) | `off`: Marker's own equation handling, without the trim of the equation box and the LaTeX rewrite. |

## Registration

archon warns at start-up about an `ARCHON_*` variable it does not know. These names are read by
`archon-docs`, not by `archon-core`, so they are not in `KNOWN_ARCHON_VARS`
(`crates/archon-core/src/env_vars.rs`, whose tests keep feature names out of it); the binary
registers them through `extra_known_env_vars` in `src/setup.rs`, by the constants the code reads
them with. `src/command/workflow_host_environment_source_tests.rs` scans the production sources,
the embedded sidecar included, and fails for any name read there that the registry does not know.
