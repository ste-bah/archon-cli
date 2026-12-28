# A document store written by archon 1.9.3

`archon-data.db` was written by an unchanged build of archon 1.9.3, commit `8cb4d5c14`. It shows what a
person who used that version has on disk. `crates/archon-knowledge/tests/store_upgrade.rs` opens a copy
of it with the current code. Do not write to this file, and do not make it again with a newer archon:
then it would no longer test an upgrade.

| File | What it is |
|---|---|
| `archon-data.db` | The store: one SQLite file, about 250 KB, with the same format on every platform |
| `papers/garden-survey.pdf` | Two pages with headings, paragraphs and one ruled table. Invented text. |
| `papers/meeting-notes.txt` | Plain text. Invented. |
| `make_papers.py` | Writes both papers, the same bytes every time |

The store holds two `Ingested` documents with 3 text chunks, one knowledge base (`roof-gardens`), and 5
claims, 20 entities and 17 relations.

It holds no embeddings, because version 1.9.3 needs a downloaded model to make them. All chunks are
`pending`, and there is no `doc-vector-store` folder. So the test says nothing about old vectors.

## How it was made

Build version 1.9.3 from a checkout of commit `8cb4d5c14`:

```bash
cargo build --locked --bin archon
```

Then, on Linux, with `ARCHON` set to that binary and this folder as the working directory:

```bash
fixture="$PWD"
mkdir -p /tmp/fixture/home /tmp/fixture/work
python3 make_papers.py /tmp/fixture/papers
cd /tmp/fixture/work
old() {
  env -i HOME=/tmp/fixture/home PATH=/usr/bin:/bin LANG=C.UTF-8 \
    ARCHON_DOCS_EMBEDDING_PROVIDER=disabled "$ARCHON" "$@"
}
old --version        # archon 1.9.3 (8cb4d5c14)
old kb ingest --kb roof-gardens /tmp/fixture/papers
old kb process
cp .archon/archon-data.db "$fixture/archon-data.db"
```

A store keeps the full path of each document, so the papers were ingested from the neutral folder
`/tmp/fixture/papers`. The test does not need that folder.

Document ids and times differ each time the store is made. The test does not depend on them.

Before you commit a new copy, check that it names nothing of your machine. These two commands must print
only the two paths under `/tmp/fixture/papers`:

```bash
strings -n 3 archon-data.db | grep -iE "$(whoami)|$(hostname)|/home|/Users"
strings -n 3 archon-data.db | grep -oE "/[A-Za-z0-9_.-]+/[A-Za-z0-9_./-]+" | sort -u
```
