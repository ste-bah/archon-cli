//! Which files a folder run reads, and how many it passes over for their type.

use std::path::Path;

use super::{ingest_directory, ingest_directory_telling};

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("create the folder");
    std::fs::write(path, content).expect("write the file");
}

fn mem_db() -> cozo::DbInstance {
    cozo::DbInstance::new("mem", "", "").expect("open a store in memory")
}

/// The names of the stored documents, in order.
fn stored(db: &cozo::DbInstance) -> Vec<String> {
    let docs = crate::store::list_doc_sources(db).expect("list the documents");
    let name = |path: &str| Path::new(path).file_name()?.to_str().map(str::to_string);
    let mut names: Vec<_> = docs.iter().filter_map(|d| name(&d.source_path)).collect();
    names.sort();
    names
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_folder_run_reads_names_in_capitals_and_counts_the_files_it_passes_over() {
    let dir = tempfile::tempdir().expect("tempdir");
    let at = |name: &str| dir.path().join(name);
    write(
        &at("Report.Md"),
        "# Roof\n\nThe roof garden is on the north side.\n",
    );
    write(&at("sub/TABLE.CSV"), "plant,height\nmoss,2\n");
    for passed_over in ["README", "sub/film.MP4", "sub/deep/REPORT.XYZ"] {
        write(&at(passed_over), "not a type that archon reads");
    }
    for hidden in [".DS_Store", ".pdf", ".git/config", ".git/objects/pack.bin"] {
        write(&at(hidden), "hidden");
    }

    let db = mem_db();
    let first = ingest_directory(&db, dir.path()).await.expect("ingest");
    assert_eq!(first.errors, [""; 0]);
    assert_eq!(stored(&db), ["Report.Md", "TABLE.CSV"]);
    assert_eq!((first.files_passed_over, first.videos_passed_over), (2, 1));

    // The files that were read are duplicates now; those passed over still are.
    let second = ingest_directory(&db, dir.path())
        .await
        .expect("ingest again");
    assert_eq!(second.sources_skipped_duplicate, 2);
    assert_eq!(
        (second.files_passed_over, second.videos_passed_over),
        (2, 1)
    );
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn one_content_under_two_spellings_of_the_extension_is_one_document() {
    // Two folders: some file systems do not tell the two names apart.
    let dir = tempfile::tempdir().expect("tempdir");
    let text = "The roof garden is on the north side.\n";
    write(&dir.path().join("one/a.txt"), text);
    write(&dir.path().join("two/A.TXT"), text);

    let db = mem_db();
    let result = ingest_directory(&db, dir.path()).await.expect("ingest");
    assert_eq!(result.sources_registered, 1);
    assert_eq!(result.sources_skipped_duplicate, 1);
    assert_eq!(result.files_passed_over, 0);
    assert_eq!(stored(&db).len(), 1);
}

/// A link is read under its own name. Where it leads to a file of the same folder, the document has
/// the path of the file, also when the link comes first in the folder.
// unix-only: the test makes symlinks with `std::os::unix`
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_link_to_a_file_is_read_after_the_files_of_the_folder() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().expect("tempdir");
    let at = |name: &str| dir.path().join(name);
    write(
        &at("papers/sub/garden.txt"),
        "The roof garden is on the north side.\n",
    );
    write(&at("papers/sub/moss"), "Moss grows on the north side.\n");
    symlink("sub/garden.txt", at("papers/a-link.txt")).expect("link");
    symlink("sub/moss", at("papers/b-link.txt")).expect("link");
    symlink("sub/moss", at("papers/c-link.mp4")).expect("link");
    // The type is that of the link's name, as when the link is named by itself.
    symlink("sub/garden.txt", at("papers/d-link")).expect("link");

    let db = mem_db();
    let folder = at("papers");
    let result = ingest_directory(&db, &folder).await.expect("ingest");
    assert_eq!(result.errors, [""; 0]);
    assert_eq!(stored(&db), ["b-link.txt", "garden.txt"]);
    assert_eq!(result.sources_skipped_duplicate, 1);
    assert_eq!(
        (result.files_passed_over, result.videos_passed_over),
        (2, 1)
    );
    assert_eq!(result.links_not_followed, 0);

    // The folder itself may be a link.
    symlink("papers", at("linked")).expect("link");
    let again = ingest_directory(&db, &at("linked")).await.expect("ingest");
    assert_eq!(again.sources_skipped_duplicate, 3);
    assert_eq!(again.links_not_followed, 0);
}

/// Who made the folder does not choose which other files of the reader are stored: the place that a
/// link leads to in the end decides, not the way there or the name of the folder.
// unix-only: the test makes symlinks, which on Windows needs a right of its own
#[cfg(unix)]
#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_link_that_leads_out_of_the_folder_is_named_and_not_read() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().expect("tempdir");
    let root = std::fs::canonicalize(dir.path()).expect("resolve the folder");
    let at = |name: &str| root.join(name);
    write(&at("papers/sub/moss"), "Moss grows on the north side.\n");
    write(&at("key.txt"), "A key that is nobody's business.\n");
    // Its name begins like that of the folder.
    write(&at("papers-2/plan.txt"), "The plan of the roof garden.\n");
    symlink(&root, at("way")).expect("link");
    symlink("../way/papers/sub/moss", at("papers/back.txt")).expect("link");
    for (link, target) in [
        ("relative.txt", Path::new("../key.txt")),
        ("absolute.txt", &at("key.txt")),
        ("sub/deep.txt", Path::new("../../key.txt")),
        ("through.txt", Path::new("relative.txt")),
        ("named-alike.txt", Path::new("../papers-2/plan.txt")),
        ("of-no-type", Path::new("../key.txt")),
        ("film.mp4", Path::new("../key.txt")),
    ] {
        symlink(target, at("papers").join(link)).expect("link");
    }
    symlink("papers", at("linked")).expect("link");

    for folder in ["papers", "linked", "way/linked", "papers-2/../papers"] {
        let db = mem_db();
        let result = ingest_directory(&db, &at(folder)).await.expect("ingest");
        assert_eq!(result.errors, [""; 0], "{folder}");
        assert_eq!(stored(&db), ["back.txt"], "{folder}");
        assert_eq!(result.links_not_followed, 7, "{folder}");
        assert_eq!(
            (result.files_passed_over, result.videos_passed_over),
            (1, 0),
            "{folder}"
        );
        let said = format!(
            "link not followed: {}: it leads out of the folder, to {}; name the file by itself to \
             read it",
            at(folder).join("through.txt").display(),
            at("key.txt").display()
        );
        assert!(result.warnings.contains(&said), "{:#?}", result.warnings);
    }

    // Named by itself it is read.
    let db = mem_db();
    crate::ingest::ingest_file(&db, &at("papers/relative.txt"))
        .await
        .expect("ingest the link");
    assert_eq!(stored(&db), ["relative.txt"]);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_folder_run_tells_of_its_pdfs_once_and_before_it_stores_anything() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        &dir.path().join("a.txt"),
        "The roof garden is on the north side.\n",
    );
    let policy = archon_policy::EffectivePolicy::default();
    let run = async || {
        let db = mem_db();
        let mut told = Vec::new();
        ingest_directory_telling(&db, dir.path(), &policy, |jobs| {
            told.push((jobs >= 1, stored(&db).len()))
        })
        .await
        .expect("ingest");
        told
    };
    assert_eq!(run().await, [(true, 0); 0], "no PDF");
    // Neither is a PDF that can be read; the run goes on over them.
    write(&dir.path().join("b.PDF"), "one");
    write(&dir.path().join("c.pdf"), "two");
    assert_eq!(run().await, [(true, 0)]);
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn a_document_that_fails_is_named_with_its_reason_on_one_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        &dir.path().join("good.txt"),
        "The roof garden is on the north side.\n",
    );
    // "first" without its ligature, twice, and one other word
    let damaged = dir.path().join("damaged.txt");
    write(&damaged, "The frst and the frst line are signifcant.\n");
    let empty = dir.path().join("empty.txt");
    write(&empty, "\n");

    let db = mem_db();
    let result = ingest_directory(&db, dir.path()).await.expect("ingest");
    assert_eq!(result.sources_failed, 2, "{:?}", result.errors);
    let line_of = |path: &Path| {
        let name = path.display().to_string();
        let line = result.errors.iter().find(|e| e.starts_with(&name));
        line.unwrap_or_else(|| panic!("no line for {name}: {:?}", result.errors))
    };
    let said = line_of(&damaged);
    assert!(said.contains("ligature dropout: 3 word(s)"), "{said}");
    assert!(said.contains("\"signifcant\", \"frst\""), "{said}");
    assert!(said.contains("ARCHON_ADMISSIBILITY"), "{said}");
    let said = line_of(&empty);
    assert!(said.contains("0 chunks"), "{said}");
    assert!(result.errors.iter().all(|e| e.lines().count() == 1));
}
