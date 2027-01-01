# Which native sidecar script runs

The native extractor for born-digital PDFs (`use_pdf_native_extractor = true`) runs a Python
sidecar, `archon_pdf_native_sidecar.py`: a short entry script that loads the package
`archon_pdf_native/` from the folder beside it (one module per stage, each under 500 lines; the
package's `__init__.py` lists them). Every place below names the entry script. Every binary finds
one, in this order:

| # | Place | When it is used |
|---|-------|-----------------|
| 1 | `pdf_native_script` (`[policy.docs.pdf]`) in your own policy, `~/.archon/policy.toml`, or the system's | Set: the only place looked. A full path; a wrong one is an error, never passed over. |
| 2 | `ARCHON_PDF_NATIVE_SCRIPT` | Set and not empty: the only place looked, as for 1. |
| 3 | The development checkout's `scripts/archon_pdf_native_sidecar.py` | A development build only: one of the four directories above the executable holds both `Cargo.toml` and the script (`<checkout>/target/debug/archon`, a test binary in `<checkout>/target/debug/deps/`). The nearest such directory wins. |
| 4 | The copy compiled into the binary | Every other case: the entry and the package written to `.archon/run/sidecar-<hash>/` below the current directory and `archon_pdf_native_sidecar.py` run from there. |

The current directory is never searched for a script. An installed binary started inside an old
checkout, or inside someone else's tree that holds a `scripts/archon_pdf_native_sidecar.py`, runs
its own embedded copy, not that tree's script. A development build runs its checkout's script, so
an edited sidecar runs without a rebuild. Setting 1 or 2 pins a script for every run. The policy of the workspace
cannot name a script: such a setting stops the run
([settings that name a program](../policy.md#settings-that-name-a-program)).

Whether a binary is a development build is read from the executable's own path only
(`current_exe()`, with symlinks resolved), never from the current directory, so the directory a
command is started in cannot change which script runs. A symlink to `<checkout>/target/release/archon`
is the development build it points at; a copy of that file anywhere else (`cargo install`,
`cp` to a `bin/` directory) is an installed binary and runs the embedded copy. An install that
ships `scripts/` beside the binary without a `Cargo.toml` is not a development build either.
A build whose target directory is outside the checkout (`CARGO_TARGET_DIR` elsewhere) has no
checkout above its executable, so it runs the embedded copy, which is the script as it was at
build time; to run an edited script there without rebuilding, set `ARCHON_PDF_NATIVE_SCRIPT`.

`archon docs doctor` prints the script that will run and why: `pdf_native_script in the policy`,
`ARCHON_PDF_NATIVE_SCRIPT`, `the development checkout this archon was built in`, or `the copy
embedded in this archon`.

## The embedded copy

- The binary carries every file of the sidecar as it was when the binary was built: the entry
  script and each module of `archon_pdf_native/` (the list is `FILES` in
  `crates/archon-docs/src/pdf_native_embedded.rs`; a module added to the package and not to the
  list fails `sidecar_resolution_every_package_file_is_embedded`, which names it).
- `<hash>` is the first 16 hexadecimal digits of a SHA-256 over every file's relative path, a zero
  byte, its length (8 bytes, little-endian) and its bytes. A binary built from a changed sidecar
  writes to a new `sidecar-<hash>/` folder. **Folders of older builds are left in place**; they are
  a few hundred kilobytes each, and removing `.archon/run/` is safe whenever no ingest is running
  (the next run writes its copy again).
- The set is written into a temporary `.sidecar-*.tmp` folder in `.archon/run/` and renamed to
  `sidecar-<hash>` whole, so a sidecar never starts from half a set: a write cut short leaves only a
  `.sidecar-*.tmp` folder, which is never run. Of archon processes that start together, one writes
  and the others wait for it and use its folder. They agree by locking `.archon/run/.sidecar.lock`,
  an empty file that stays there and may be removed whenever no ingest is running. A run that cannot
  lock it goes on without the lock and says so in one line that begins with `Warning: cannot lock`. The
  reason can be a folder or a link in the place of the file (remove it), a file system without locks, or
  another run that has held the lock for ten seconds. Runs that start at the same moment can then move
  each other's folder away; a run that loses its folder in that way starts its reader once more. It does so when
  the reader's words name a file of the folder that is not there, or when the folder is not whole afterwards,
  and not for a PDF or a program that is missing.
- A folder already there is used only when it holds the binary's files, each with the binary's bytes,
  and nothing else; one with a file changed, missing or added (an edit, a module, a `__pycache__/`)
  is replaced, and what was added is deleted. A file or a link in the folder's place is replaced too;
  what the link points to is left alone. This is checked before every sidecar run, and the run that
  replaced something says so in one line. A file that cannot be read for a moment (on Windows, while a
  virus scanner has it open) is tried again for half a second before it counts as changed. To run an
  edited copy, copy the folder elsewhere and name its entry with `ARCHON_PDF_NATIVE_SCRIPT`.
- When `.archon/run` itself is a link, the run stops and nothing is written. Such a link can come with
  a project folder, and archon would write and run its reader in a folder that somebody else chose.
  Remove the link; archon makes the folder itself.
- The entry loads the package from its own folder by path, never from `sys.path`: it runs the
  same from any working directory and under `python -I`, and no other `archon_pdf_native` on
  `sys.path` can stand in for it. A copy of the entry without its package exits 4 (missing
  dependency), which stops the ingest.
- The current directory is where `docs ingest` keeps its default store
  (`.archon/archon-data.db`), so the copy sits beside it.

To check that the copy is the checked-in sidecar, compare the two folders:

```sh
diff -r -x __pycache__ .archon/run/sidecar-<hash>/archon_pdf_native <checkout>/scripts/archon_pdf_native
cmp .archon/run/sidecar-<hash>/archon_pdf_native_sidecar.py <checkout>/scripts/archon_pdf_native_sidecar.py
```

That the package printed what the single-file script did, byte for byte, was proved once, at the split.
The scripts of that proof compared with a fixed commit and were removed with the first change
of the output.

## Errors

With the extractor on, a script that cannot be found or written is an error, not a quiet fallback
to text without coordinates. When the embedded copy cannot be used, the message starts with the
reason. Then it lists every place looked and what was there, for example
`ARCHON_PDF_NATIVE_SCRIPT (unset)`, and each development-checkout path above the executable
with `(not found)` or `(no Cargo.toml beside it: not a development checkout)`:

```
cannot create <cwd>/.archon/run/sidecar-<hash>: Permission denied (os error 13). pdf-native extractor is on ...
looked at: ARCHON_PDF_NATIVE_SCRIPT (unset); <dir>/scripts/archon_pdf_native_sidecar.py (not found); ...;
the embedded copy ...
```

Ways out: run from a directory where `.archon/run/` can be written, point
`ARCHON_PDF_NATIVE_SCRIPT` or `pdf_native_script` in your own policy at a script, or set
`use_pdf_native_extractor = false`.

## Which interpreter runs it

The interpreter is chosen separately. The first of these that applies is used:

| # | Place | When it is used |
|---|-------|-----------------|
| 1 | `pdf_native_python` (`[policy.docs.pdf]`) in your own policy, `~/.archon/policy.toml`, or the system's; yours wins | Set to a full path, or to the name of a command on the `PATH`. |
| 2 | `ARCHON_PDF_NATIVE_PYTHON` | Set and not empty: a full path, or the name of a command on the `PATH`. A relative path, such as `tools/python`, stops the run, as it does in place 1: it would be another program in each folder. |
| 3 | `~/.archon/venv-native/bin/python` (Windows: `%USERPROFILE%\.archon\venv-native\Scripts\python.exe`) | The file is there. `scripts/install-system-deps.sh --with-pdf-native` makes it, once for every workspace. |
| 4 | `python3` on the `PATH` (Windows: `python`) | Every other case. Enough for the default engine, `tsv`. |

A name is looked up in the folders that the `PATH` names by their full path. A `.` or an empty entry
of the `PATH` means the current folder, and archon passes over it.

The one found is the one that runs. When it does not start or lacks a package of the engine, the run stops with the
install step. No other interpreter and no other engine is tried.

Nothing in the workspace is in this list:

- `pdf_native_python` in the workspace's `.archon/policy.toml` stops the run before the store is opened
  ([settings that name a program](../policy.md#settings-that-name-a-program)).
- `.archon/venv-native` in the workspace, where the install script put the environment before, is not run. When
  archon comes to place 4 and such a folder is there, it warns once, and with `hybrid` the error for the missing packages
  says it too. Run the install script once more; the environment is then in place 3 and you can delete the old folder. Or
  name the old interpreter in place 1 or 2. Your documents stay as they are: a reprocess finds the missing
  packages before it changes one.

```text
warning: /work/.archon/venv-native is not used: a project folder does not choose which program archon runs. The Python with the packages of the hybrid engine belongs in your own archon folder, /home/you/.archon/venv-native: run `scripts/install-system-deps.sh --with-pdf-native` (on Windows `scripts\install-system-deps.ps1 -WithPdfNative`) once, for every workspace. To keep the one in the project folder, if it is yours, name /work/.archon/venv-native/bin/python with pdf_native_python in your own policy or with ARCHON_PDF_NATIVE_PYTHON.
```

## How the interpreter is isolated

A missing Python package is reported by the sidecar's own exit code, not by the lookup above.
The interpreter is always started as `python -I -B -X utf8 <script> ...`: it imports nothing from the script's
folder, the current directory or `PYTHONPATH` (the entry loads its own package by path), it writes no
`__pycache__`, and it prints UTF-8. Together with the check of the embedded copy's folder above, an
installed archon runs no sidecar file that it did not write, whatever a repository or an archive
ships under `.archon/run/`. `archon docs doctor` starts the interpreter with the same flags, and so does the reader of
text in images, RapidOCR.

What this changes for a setup:

- `PYTHON*` variables (`PYTHONPATH`, `PYTHONHOME`, `PYTHONUTF8`, ...) have no effect on the sidecar;
  every other variable, `ARCHON_*` and `PATH` included, reaches it.
- Packages in the per-user folder are **not supported**: `pip install --user`, and a plain
  `pip install` that says `Defaulting to user installation because normal site-packages is not
  writeable`. The ingest stops with `pdf-native sidecar: a required dependency is missing for the
  hybrid engine (pdf-native: missing dependency: pymupdf (not importable by <python>))`, and the
  doctor lists the package as missing. Install into a venv (`scripts/install-system-deps.sh
  --with-pdf-native`) or system-wide. The default engine, `tsv`, needs no package.
- A script of your own named by `pdf_native_script` or `ARCHON_PDF_NATIVE_SCRIPT` runs as it is and
  its folder is not checked, but it cannot `import` a module lying beside it unless it loads it by
  path, as the checked-in entry does.

## What a failure does to the run, and its exit status

`archon docs ingest` (and `kb ingest`, which runs the same pipeline) ends with one of these:

| What happened | The run | Exit status |
|---|---|---|
| The extractor's environment is missing: no sidecar script found, its embedded copy cannot be written, the interpreter is not found or does not start, or something the engine needs is missing: `pdftotext`, or with `hybrid` and `pymupdf` a Python package (the sidecar's exit 4) | Stops on the first born-digital PDF, which is registered `Failed`; no later file is tried. The error is printed once, as `Ingest failed: ...`, with the way out. | non-zero |
| `ARCHON_EQUATIONS_DIR` is set and names no folder | Stops the same way: the first born-digital PDF is registered `Failed`, no later file is tried, and `Ingest failed: ...` names the variable and the path once. Create the folder, correct the variable or unset it, and ingest again. | non-zero |
| Every document failed on its own (a corrupt PDF, a document the admissibility gate refuses) | Each failed document is registered `Failed`. The closing line reads `Pipeline: no document ingested; N document(s) failed at ingest; no stage ran`. The error names each one with the reason. | non-zero |
| Some documents failed on their own, the others were ingested | The good documents are ingested and go through the stages (index, layers); the failed ones are `Failed`. The closing line ends `; N document(s) failed at ingest`, and the error names each one with the reason. | non-zero |
| Every document was ingested (duplicates of `Ingested` documents included) | As before. | zero, unless a stage after ingest failed |

The rule: **any document that ends `Failed` makes the run exit non-zero**, after every other
document has been ingested. A missing environment and an equations folder that is not there would
fail every later document too, so they stop the run at once instead of failing each document in turn.
A script that runs but is not the sidecar of this archon is not recognised as such by an ingest: each
born-digital PDF fails on its own, and ingesting it again once the script is put right processes it.
A reprocess does recognise it, as follows.

`archon docs reprocess` and `archon kb reprocess` follow the same rule. Their documents have
evidence to lose, so each run checks the native route once, before it clears its first PDF: the
interpreter is asked for its packages, and the script is run on a one-page test PDF that archon
writes to the temporary folder, whose output must be what this archon reads. The check takes about
as long as one page (a second or two with the `hybrid` engine); a run without a PDF, or under a policy
that sends every PDF elsewhere, does not make it. The `tsv` engine needs no package and is not
refused for one.

| What happened | The document it happened on | The run |
|---|---|---|
| The check fails: no sidecar script found, or its embedded copy cannot be written; `ARCHON_EQUATIONS_DIR` names no folder; the interpreter is not found, does not start or lacks a package the engine needs; the script fails on the test PDF, prints no text, or prints what this archon does not read (a sidecar of another commit); the test PDF cannot be written to the temporary folder | Refused: it keeps its status, chunks, pages and vectors. Only a document that would run the sidecar is refused; a source that is not a PDF, a scan, or a PDF under a policy that sends it elsewhere is reprocessed as usual. | Stops |
| The check passed, and the sidecar's run on the document shows a fault of the run: exit 4, an interpreter that no longer starts, or an output this archon does not read | `Failed`, its earlier evidence gone: this shows only after the rows are cleared. Reprocess it again once the fault is put right. | Stops |
| The document failed on its own (an unreadable PDF, the admissibility gate, the sidecar's exit 3 or a crash on this PDF) | `Failed`, its earlier evidence gone. The line `Failed: <document id>  its earlier evidence is gone` heads what is said of it. | Goes on to the next document |
| The same for a document right after one that the sidecar did not read: the sidecar exits with an error, crashes, takes too long or prints no text | Refused: it keeps its status, chunks, pages and vectors. The line `Left as it was: <document id> ...` gives the reason. | Goes on to the next document |

The last row is for a script that reads the test PDF and then fails on your documents. After a document
that ended `Failed` because the sidecar did not read it, each later PDF is tried before it is cleared, until the
sidecar reads one. So a run loses **one document** to a sidecar that reads none of them, and it is still worked
through to the end: good PDFs among damaged ones and documents that need no sidecar are reprocessed. With Marker set up, no
document is refused for this, because Marker reads what the sidecar does not.

A document whose source file is gone or changed is left as it was too, with the same line, and the run goes on.

The closing line counts the documents by how they ended, and the error names those that failed and those that were
left as they were apart:

```text
Pipeline: 1 document(s) reprocessed, 1 failed (earlier evidence gone), 6 left as they were; index and layers deferred (--defer-index); 0 stage failure(s)
```

With no document reprocessed it ends `; no stage ran`. The exit status is non-zero when a document failed or was left
as it was.

When the run stops, the documents after that one are not attempted and stay as they were, and the
ones before it go through the stages (index, layers). The line `Stopped: <document id> ...` gives
the status the document was left in; the error names the failure once and ends
`the run stopped there: N document(s) not attempted, left as they were`. The exit status is non-zero.

### A file attached in the web chat

The files of one chat message are one run, and the same two kinds of failure are told to the
browser, each in the `failure` field of the returned attachment:

| What happened | The attachment | The message |
|---|---|---|
| The extractor's environment is missing, or `ARCHON_EQUATIONS_DIR` names no folder | The PDF it happened on is `Failed`. Each PDF after it is stored on disk and reported `not attempted`; a file that is not a PDF is still ingested. | Not sent to the provider. The chat shows `message not sent: <file>: ...` with the error once, the install step included. Put the environment right and send the files again. |
| The file failed on its own | `ingest failed: ...` with the reason, and no document id | Sent; the prompt says so too |
| A stage after the ingest failed | `pipeline stage failed: <stage> ...` beside the document id: the text is in the store and stays there | Sent; the prompt says so too |

**An accepted upload always finishes**, also when the browser has gone: closing the page or losing
the connection stops the chat turn, so nothing is sent to the provider, but every file of the message
is still stored, ingested and taken through the stages. It does not outlive the archon process.
Each message holds its own VLM provider from its first file to its last, so a second message (or the
end of the first) changes nothing for the other.

### Content that is already registered

A re-ingest of content that is already registered:

- a document that is `Ingested` is a duplicate: `Skipped: duplicate (same content hash)`, exit 0;
- a document that is `Failed` (an earlier run stopped on it, or the document failed on its own) is
  processed again in place, under its own document id, with the warning
  `document <id> was Failed; processed again in place`. Once the environment is put right, a
  plain re-ingest of the file is enough; `archon docs reprocess <document-id>` still does the same
  from the document's stored path. A URL given to `archon kb ingest` again is fetched and processed
  in the same way; it has no stored path to reprocess from.
