#!/usr/bin/env python3
"""Native-coordinate block extraction for born-digital PDFs: the command archon runs.

The code is the package `archon_pdf_native/` in the folder beside this file; its `main.py` holds the
usage, the engines and the exit codes (`--help` prints them). archon runs this file by its path: from
a development checkout, from `ARCHON_PDF_NATIVE_SCRIPT` or the policy's `pdf_native_script`, or from
the copy an installed archon writes under `.archon/run/sidecar-<hash>/` with the package beside it.

The package is loaded from this file's own folder by path, never looked up on `sys.path`: the command
runs the same from any working directory and under `python -I` (which leaves the script's folder off
`sys.path`), and no `archon_pdf_native` elsewhere on `sys.path` can stand in for it or for one of its
modules.

Usage:
  archon_pdf_native_sidecar.py <pdf> [--engine auto|hybrid|tsv|pymupdf] [--output F]
  archon_pdf_native_sidecar.py --selftest [--output F]
"""

from __future__ import annotations

import importlib
import importlib.util
import os
import sys

PACKAGE = "archon_pdf_native"


def load_package():
    """The package in the folder beside this file, imported by its path as `archon_pdf_native`.

    It is registered in `sys.modules` before its code runs, so its modules' relative imports resolve
    inside that folder only. A missing folder raises `ImportError` naming it.
    """
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), PACKAGE)
    init = os.path.join(folder, "__init__.py")
    if not os.path.isfile(init):
        raise ImportError(f"the package {PACKAGE} is not beside {os.path.abspath(__file__)} ({init} is missing)")
    spec = importlib.util.spec_from_file_location(PACKAGE, init, submodule_search_locations=[folder])
    package = importlib.util.module_from_spec(spec)
    sys.modules[PACKAGE] = package
    spec.loader.exec_module(package)
    return package


if __name__ == "__main__":
    try:
        load_package()
        command = importlib.import_module(f"{PACKAGE}.main")
    except ImportError as e:
        # a copy without its package (or with a module missing) fails every document: exit 4, as for a
        # missing dependency, so the caller stops the ingest and says so
        print(f"pdf-native: missing dependency: {e}", file=sys.stderr)
        sys.exit(4)
    sys.exit(command.main())
