#!/usr/bin/env python3
"""Archon Marker core — the shared "PDF path (+ optional page range) → normalized block-tree
dict" conversion used by BOTH transports:

- `archon_marker_sidecar.py` (per-doc subprocess; models load fresh each run), and
- `archon_marker_server.py` (persistent HTTP server; models load once and stay resident).

Keeping the conversion + normalization in this ONE place guarantees the two transports emit
byte-identical block trees for the same PDF — if they drifted, archon's chunks_root provenance
would diverge by transport. Do not duplicate this logic in the callers.

The code is the package `archon_marker/` in the folder beside this file; this module
loads it from there by path, never from `sys.path`, so no other `archon_marker` can stand in for
it, and keeps the names the transports import: `resolve_device` and `run_marker`.
"""

import importlib.util
import os
import sys

PACKAGE = "archon_marker"


def load_package():
    """The package in the folder beside this file, imported by its path as `archon_marker`."""
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), PACKAGE)
    init = os.path.join(folder, "__init__.py")
    if not os.path.isfile(init):
        raise ImportError(f"the package {PACKAGE} is not beside {os.path.abspath(__file__)} ({init} is missing)")
    spec = importlib.util.spec_from_file_location(PACKAGE, init, submodule_search_locations=[folder])
    package = importlib.util.module_from_spec(spec)
    sys.modules[PACKAGE] = package
    spec.loader.exec_module(package)
    return package


load_package()
from archon_marker.convert import resolve_device, run_marker  # noqa: E402,F401
