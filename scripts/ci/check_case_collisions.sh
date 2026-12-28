#!/usr/bin/env bash
# Lint: fail if two tracked paths differ only by case.
#
# Why. A tool that writes a report as ISSUES.tsv, with a second spelling of
# the same path (issues.tsv) tracked beside it, leaves a tree that no
# case-insensitive filesystem (macOS default, Windows) can check out: only one
# of the two can exist on disk, so every checkout reports the survivor as
# modified, and a `git checkout --` of either path silently rewrites the other.
# On Linux the same tree holds two files. Neither state is what the tool
# writes, so the pair has to be caught before it reaches a commit.
#
# What it checks. The index, not the working tree: `git ls-files` gives the
# same answer on every filesystem, so a case-insensitive host cannot hide a
# collision that a Linux runner would see.
#
# Usage: scripts/ci/check_case_collisions.sh
#   exit 0 — no tracked paths differ only by case
#   exit 1 — at least one such path (printed)
set -euo pipefail

# One line per case-insensitive group of two or more tracked paths. `uniq -di`
# prints a single spelling per group; run `git ls-files | sort -f` to see the
# whole pair.
COLLISIONS=$(git ls-files | sort -f | uniq -di)

if [[ -n "$COLLISIONS" ]]; then
    echo "FAIL: tracked paths that differ only by case:"
    echo "$COLLISIONS"
    echo "Keep the spelling the tooling writes; untrack the other with 'git rm --cached'."
    exit 1
fi

echo "OK: no tracked paths differ only by case"
exit 0
