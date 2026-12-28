# Implemented: a project folder does not choose which program archon runs

- **Status:** Implemented
- **Date:** 2026-12-15
- **Area:** the policy loader — [`loader/programs.rs`](../../../crates/archon-policy/src/loader/programs.rs); the interpreter of the PDF sidecar — [`pdf_native_env.rs`](../../../crates/archon-docs/src/pdf_native_env.rs); the reader of image text — [`ocr/rapid.rs`](../../../crates/archon-docs/src/ocr/rapid.rs); [`install-system-deps.sh`](../../../scripts/install-system-deps.sh) and [`.ps1`](../../../scripts/install-system-deps.ps1)
- **User-facing page:** [policy: settings that name a program](../../policy.md#settings-that-name-a-program)
- **Replaces:** the place of the Python environment, `.archon/venv-native` in the workspace, in the
  [hybrid native engine](2026-09-25-hybrid-engine.md)

## The decision

A project folder can come from anywhere: a checkout, an archive, a shared drive. Archon reads its
`.archon/policy.toml` without a question. Three things in such a folder could start a program of its author:

| What lay in the folder | What started it |
|---|---|
| `.archon/venv-native/bin/python` | every ingest, every reprocess and `archon docs doctor` |
| a policy that names an interpreter, a script or a downloader | the same commands, and `archon video ingest`; it also won over the user's own variable |
| `json.py` or `rapidocr.py` | the reading of text in images, because `python -c` looks for modules in the current folder first |

Now the programs come from the user: the user's or the system's policy file, the environment variables, the
user's archon folder, or the `PATH`. Every other setting of the project's policy works as before, the choice of the PDF
engine included.

A project folder chooses a program only when the user has approved that folder as it is (`archon trust add`).

## How it holds

**One place decides.** `take_out` in `loader/programs.rs` has the list of the settings that name a program. It works
on each file before the file is merged, so a refused program is in no merged policy, whichever command asks and
whatever the order of the files. A test reads the loader's sources and fails for a new setting that is named like a
program and is not in the list.

**A refused setting stops the command that would use it.** An ingest, a reprocess, a web chat message with files and a
video ingest end with an error before the store is opened. Every other command gives one warning. To go on with
another Python would be a silent switch: the packages, and so the tables and figures, could be different ones.

**A relative path in the user's own policy is refused too.** It is looked up in the folder archon is started in, so the
project folder would fill it. The name of a command without a folder is looked up on the `PATH` and stays allowed.

**The Python environment is in the user's home folder.** One installation serves every workspace. When archon would use
the Python on the `PATH` and the workspace has an environment in the old place, it says that the old one is not used.

## Not taken

- **Ask, or keep a list of trusted folders.** Archon runs in scripts and behind a web page, where nobody answers. A list
  is one more thing to keep, for five settings that nearly nobody needs in a project.
- **Ignore the setting with a warning, in every command.** The ingest would go on with another program, which is the
  silent switch above.
- **Compare who owns the file.** A file from an unpacked archive belongs to the user who unpacked it.
- **Look in both places and prefer the user's.** A user without an environment of their own would still run the project's.

## What it does not cover

- **The environment variables.** Who sets `ARCHON_PDF_NATIVE_PYTHON` can start programs already. A relative path there is
  refused, as in the user's own policy. `ARCHON_PDF_NATIVE_SCRIPT` and the variables that name video programs are taken as
  they are, so a tool that loads variables from a project folder can still name a program of the folder.
- **A development build** runs the sidecar of its own checkout.
- **Settings that name a server**, such as `marker_url`. They start no program on this machine.
