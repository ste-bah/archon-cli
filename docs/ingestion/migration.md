# Upgrade from archon 1.9.3

You used archon 1.9.3 and have documents in its store. This page shows what the new version does with
them, and what you have to do.

In short:

- Your store opens as it is. Nothing is converted, and your documents, chunks and knowledge bases stay
  the same.
- Searching your old documents works as before.
- Your old PDFs do not get paragraphs, tables and boxes by themselves. For that, archon has to read each
  PDF again, with `archon docs reprocess`.

Make a copy of the store before you reprocess. A reprocess replaces the old text of a document, and
there is no undo.

## Before you start

**Copy the store.** Stop every running archon, then copy the `.archon` folder of your workspace:

```bash
cp -r .archon .archon-1.9.3
```

If you named another store with `ARCHON_DOCS_DB_PATH` or `ARCHON_EVIDENCE_DB_PATH`, copy that file too, and
read [A store outside the workspace](#a-store-outside-the-workspace).

**Install the PDF tools.** The new version reads PDFs with poppler and Python 3. Run these from your workspace
folder, with the path to your archon checkout:

```bash
sudo <checkout>/scripts/install-system-deps.sh
archon docs doctor
```

On Windows the script is `<checkout>\scripts\install-system-deps.ps1`. If you want the tables and figures of your PDFs,
turn on the `hybrid` engine now, so that you reprocess only once; the page `engines.md` in this folder shows how. Do not reprocess before the last
line of `docs doctor` says that every required dependency is found.

> **If something is missing**, a reprocess stops with an error that names it, before it changes the document.
> Install it and run the same reprocess again.

## What happens when the store is opened

The first command of the new version that opens the store adds the new, empty tables. This takes a
moment and needs nothing from you. The tables for the claim and clause index are added by the first
`archon corpus-index` command. You can also add them yourself:

```bash
archon corpus-index ensure-schema
```

```text
corpus schema ensured (corpus-v1) at …/.archon/archon-data.db
  corpus_sources     0 rows
  corpus_clauses     0 rows
  ...
search indexes created: 2
relations created: 13
```

A relation is a table. The number is smaller if another command of the new version opened the store
first, because that already added some. You can run the command as often as you like. The second run
changes nothing and ends with `relations created: 0`.

| In your store | After the upgrade |
|---|---|
| Documents, their ids and states | The same |
| Chunks and their text | The same |
| Knowledge bases, claims, entities and relations | The same |
| Vectors for search by meaning | The same, if the store is in the workspace's `.archon` folder |
| Paragraphs, tables and figures, sentences, boxes | None yet for your old documents |

Ingesting the same folder again does not help: archon knows the files and skips them as duplicates.
`archon corpus-index build-paragraphs --all` does not help either. Version 1.9.3 stored a PDF as plain
text without positions, so there is nothing to build from:

```text
build-paragraphs: WARNING doc-f331… produced 0 paragraph rows: the PDF was stored without layout. Run `archon docs reprocess doc-f331…` to read it again (a scan also needs Marker)
```

Text files are not named, because they never have paragraphs.

## Give old PDFs paragraphs and boxes

Try one document first. `archon docs list` shows the ids.

```bash
archon docs reprocess <id>
```

```text
Reprocessed: doc-959e…
Cleared: 1 chunk(s), 2 page(s), 1 artifact(s), 0 image description(s)
Chunks: 1
PDF coord: pdf-native
...
Pipeline paragraphs [doc-959e…]: done: 10 paragraph row(s) from 11 block(s), 1 skipped (tables/empty)
...
Pipeline elements [doc-959e…]: done: 1 table(s) (0 skipped, 0 without caption), 0 figure(s) (no figure placements recorded by the ingest: the hybrid engine records them), 0 table note(s)
...
Pipeline: 1 document(s) reprocessed, 0 failed, 0 left as they were; indexed, compacted, layers built; 0 stage failure(s)
```

Then name a folder to reprocess every document that was ingested from it:

```bash
archon docs reprocess ~/papers
```

Each document gets a line that says how it ended, and the last line counts the three apart:

| The line | What became of the document |
|---|---|
| `Reprocessed: <id>` | It was read again. |
| `Failed: <id>  its earlier evidence is gone` | It could not be read, and its old chunks and pages are gone. The lines below say why. Reprocess it again once the cause is put right, or restore your copy of the store. |
| `Left as it was: <id>` | It was not read again, and nothing of it was changed. The line gives the reason. |

If a document failed or was left as it was, the command exits with an error that names it.

To read the result, use `archon corpus-index dump-paragraphs --doc <id>` and
`archon corpus-index dump-elements --doc <id>`. They print one JSON line per row. The pages `paragraphs.md`
and `elements.md` in this folder explain the rows.

**If you use archon without an embedding model**, the index stage fails and no paragraphs are built. Leave
the index out, and build the rows afterwards:

```bash
archon docs reprocess --defer-index ~/papers
archon corpus-index build-paragraphs --all
archon corpus-index build-elements --all
```

### What a reprocess changes

| Stays | Is replaced |
|---|---|
| The document's id and path | Its chunks, pages and sentences |
| Its place in your knowledge bases | Its vectors |
| All other documents | Its image descriptions |
| Claims, entities and relations | |

- **Chunks can be cut differently.** The text can also differ a little, for example where 1.9.3 kept the
  line breaks of the page. Chunk ids and positions that you noted down may no longer fit.
- **Claims keep the old wording.** `archon kb process` adds the claims of the new text beside the old ones.
- **Text files get sentences, but no paragraphs and no boxes**, because they have no pages to take them
  from. You do not have to reprocess them.
- **A scan needs Marker to get boxes.** Without Marker, a scan stays text without boxes and gets no
  paragraphs. The page `pipeline.md` in this folder explains the routes.

### The PDF has to be where it was

A reprocess reads the file again, from the path that the store remembers. If it cannot, the document's line
begins with `Left as it was:`.

| You see | What to do |
|---|---|
| `source file no longer exists; cannot reprocess in place` | Nothing was changed. Put the file back at the path in the message. If you cannot, remove the document with `archon docs delete <id>` and ingest the file from its new place. It then gets a new id, and you have to add it to its knowledge base again. |
| `source file content changed for …` | Nothing was changed. The file is not the one you ingested. Ingest it as a new document. |

## Old PDFs that you do not reprocess

You can leave them as they are and search them. For a chunk that runs over several pages, `archon docs
verify-quote` prints the pages of the whole chunk, such as `pp.1–2`, as version 1.9.3 did. It cannot say
on which of them the quote stands, and it gives no box. In the JSON, `page_basis` is then `chunk`, and
`page` is only the first page of the chunk. Reprocess the document to get the exact page and the box.

## A store outside the workspace

This concerns you only if you set `ARCHON_DOCS_DB_PATH` or `ARCHON_EVIDENCE_DB_PATH`.

Version 1.9.3 kept the vectors in `.archon/doc-vector-store` below the folder you started it from. The new
version looks for them in `doc-vector-store` beside the database file. It does not find the old ones, and
search by meaning returns nothing:

```text
No results found. 3 chunks stored, 3 chunks indexed, but none matched your query.
```

If you start archon from the same folder as before, `docs search`, `docs vector-status`, `docs index` and the
ingest and reprocess commands tell you where the old vectors are and how to bring them back:

```text
Note: 3 chunk(s) are indexed, but /srv/archon/doc-vector-store holds no vectors. Archon 1.9.3 kept vectors in the working directory, and /srv/work/.archon/doc-vector-store still has some. While no archon runs, set the folder without vectors aside (this version made it, and it is not empty; if it is not there yet, go on) and move the old one into its place:
  mv '/srv/archon/doc-vector-store' '/srv/archon/doc-vector-store-aside'
  mv '/srv/work/.archon/doc-vector-store' '/srv/archon/doc-vector-store'
Or leave the folders as they are and set ARCHON_DOC_VECTOR_STORE_DIR to /srv/work/.archon/doc-vector-store.
```

From another folder, archon cannot know about them and prints no note. Archon does not move or use the old
vectors by itself.

Do this before you ingest anything new:

1. **Stop every running archon.**
2. **Type the first command of the note.** It renames the folder beside the database. The first command of the
   new version made that folder. It has files in it, but no vectors. If the folder is not there yet, the
   command fails and you go on.
3. **Type the second command.** It brings the old vectors to the place where archon looks for them. Do not
   leave out the first command: the old folder would then end up inside the new one, where archon does
   not find the vectors.
4. **Search again.** When the results are back and the note is gone, you can delete the folder that ends in `-aside`.
   You can also keep it: archon says nothing about it while there are vectors beside the database.

On Windows the note gives the commands in the form that works in PowerShell and in the command prompt:

```text
  move "D:\archon\doc-vector-store" "D:\archon\doc-vector-store-aside"
  robocopy "C:\work\.archon\doc-vector-store" "D:\archon\doc-vector-store" /E /MOVE
```

Or leave the folders as they are and set `ARCHON_DOC_VECTOR_STORE_DIR` to the full path of the old one. With
it set, archon prints no note about vectors.

**The workspace has a store of its own.** If there is also an `.archon/archon-data.db` with indexed documents, its
vectors are in the same folder. The note then says to copy the folder, not to move it, and its second command is
`cp -R` in place of `mv`, or `robocopy` without `/MOVE`. Copy it also if you used more than one database outside
the workspace from this folder: archon cannot know about the others. The copy also holds the vectors of the other
store; `archon docs vector-prune` lists them, and removes them with `--yes`. Run `archon docs vector-compact` after it.

**The folder is one level too deep.** This happens if you move the old folder while the one beside the database
is still there. The note then names the inner folder, also when you start archon from another folder:

```text
Note: 3 chunk(s) are indexed, but /srv/archon/doc-vector-store holds no vectors. The old vectors are one level too deep, in /srv/archon/doc-vector-store/doc-vector-store. While no archon runs, set the outer folder aside and move the inner one into its place:
  mv '/srv/archon/doc-vector-store' '/srv/archon/doc-vector-store-aside'
  mv '/srv/archon/doc-vector-store-aside/doc-vector-store' '/srv/archon/doc-vector-store'
Or leave the folders as they are and set ARCHON_DOC_VECTOR_STORE_DIR to /srv/archon/doc-vector-store/doc-vector-store.
```

**You typed the commands twice.** If the second one copies, it copies again and all is well. If it moves, the first
one has put the good folder into the one that was set aside, and the second one finds nothing to move. No vector
is lost. The note comes back and names the folder that holds the vectors
now; type its two commands, once:

```text
Note: 3 chunk(s) are indexed, but /srv/archon/doc-vector-store holds no vectors. The vectors are in a folder that was set aside, /srv/archon/doc-vector-store-aside/doc-vector-store. While no archon runs, set the folder without vectors aside (this version made it, and it is not empty; if it is not there yet, go on) and move that one into its place:
  mv '/srv/archon/doc-vector-store' '/srv/archon/doc-vector-store-aside-2'
  mv '/srv/archon/doc-vector-store-aside/doc-vector-store' '/srv/archon/doc-vector-store'
Or leave the folders as they are and set ARCHON_DOC_VECTOR_STORE_DIR to /srv/archon/doc-vector-store-aside/doc-vector-store.
```

Archon looks into every folder beside the database whose name begins with `doc-vector-store-aside`, and one level
inside it. It names one only if there are no vectors beside the database and the folder has a vector of a chunk
that this database has indexed; of several, the one with the most. So a folder that you keep on purpose gives no note.

**You already ingested new documents.** An ingest prints the note too, but goes on. After it there are vectors
beside the database, and the old folder would replace them. Leave the folders as they are then. `docs search`,
`docs vector-status` and `docs index` say what is missing:

```text
Note: 3 of 4 indexed chunk(s) have no vector, so search by meaning does not find them. Run `archon docs index --all` to make the vectors of all chunks again.
```

This needs the embedding model, and time for a large store.

## Changed the embedding provider

Vectors are stored per embedding provider. After you change the provider, search by meaning says which
provider made the store's vectors and names `archon docs index --all` to make them again. The default search
(`--mode hybrid`) gives the results of the word search, and the same sentence as a warning. As soon as the current
provider has a vector, the sentence no longer comes; so let the index run finish.

Archon tells providers apart by their name, not the models of one provider. If you change only the model, rename the
folder `doc-vector-store` beside the database first, while no archon runs, and then run `archon docs index --all`.
Without that, the index run takes the vectors of the old model from its cache.

## Going back to 1.9.3

Version 1.9.3 opens the upgraded store. It lists and searches the documents, also reprocessed ones, and
does not use the new tables. To get the old text of a reprocessed document back, use your copy of the
store.

The store does not record which version wrote it. So no version warns you when it opens a store of a newer
one. Use one version of archon for one store.
