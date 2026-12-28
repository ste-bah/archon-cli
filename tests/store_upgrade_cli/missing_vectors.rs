//! A store in which some indexed chunks have a vector and others have none, and the first ingest
//! after the upgrade, which would make such a store.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;

use super::{
    DOCS_DB, DocVectorStore, EVIDENCE_DB, Scratch, VECTOR_COMMANDS, VECTOR_DIR, VectorWrite,
    put_vectors,
};

/// The same length as the vectors of the OpenAI-compatible provider.
const DIMENSION: usize = 1536;

fn note(missing: usize, indexed: usize) -> String {
    format!(
        "Note: {missing} of {indexed} indexed chunk(s) have no vector, so search by meaning does \
         not find them. Run `archon docs index --all` to make the vectors of all chunks again."
    )
}

/// Answers one embedding request with one vector for each text.
fn answer(stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let (mut line, mut length) = (String::new(), 0);
    while reader.read_line(&mut line)? > 2 {
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().expect("a length");
        }
        line.clear();
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let body: serde_json::Value = serde_json::from_slice(&body)?;
    let texts = body["input"].as_array().expect("texts").len();
    let mut embedding = vec![0.0; DIMENSION];
    embedding[0] = 1.0;
    let data: Vec<_> = (0..texts)
        .map(|index| serde_json::json!({"index": index, "embedding": embedding}))
        .collect();
    let reply = serde_json::json!({ "data": data }).to_string();
    write!(
        reader.get_mut(),
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{reply}",
        reply.len()
    )
}

/// A stand-in for the embedding model, on this machine; returns its address.
fn embedding_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // A request that ends early is the client's to report.
            let _ = answer(stream);
        }
    });
    format!("http://{address}/v1")
}

/// The environment of a run on `db` with the embeddings of `server`.
fn with_server<'a>(db: &'a Path, server: &'a str) -> [(&'static str, &'a Path); 5] {
    [
        (EVIDENCE_DB, db),
        ("ARCHON_DOCS_EMBEDDING_PROVIDER", Path::new("openai")),
        ("ARCHON_DOCS_OPENAIKEY", Path::new("none")),
        ("ARCHON_DOCS_EMBEDDING_BASE_URL", Path::new(server)),
        ("NO_PROXY", Path::new("127.0.0.1")),
    ]
}

#[test]
fn the_first_ingest_says_where_the_old_vectors_are_and_index_all_repairs_a_mixed_store() {
    let server = embedding_server();
    let status = ["docs", "vector-status"];
    for command in ["docs", "kb"] {
        let scratch = Scratch::new();
        let db = scratch.indexed_store("elsewhere/docs.db");
        scratch.write_vectors(&scratch.old_vectors());
        // The variable that both `docs` and `kb` read.
        let only_db: &[(&str, &Path)] = &[(EVIDENCE_DB, &db)];
        let before = scratch.run(&status, only_db);
        assert_eq!((before.vectors(), before.notes().len()), ("0", 1));

        // The note is there only as long as there is no vector beside the database, so it was
        // printed before the first one was written.
        let new = scratch.root.join("ws").join("new.txt");
        std::fs::write(&new, "The library opens at nine.\n").expect("write a new document");
        let envs = with_server(&db, &server);
        let ran = scratch.run(&[command, "ingest", "new.txt"], &envs);
        assert_eq!(ran.notes(), before.notes(), "{command} ingest");
        assert_eq!(
            ran.stdout.lines().last(),
            Some("Pipeline: 1 document(s); indexed, compacted, layers built; 0 stage failure(s)"),
            "{command} ingest goes on"
        );

        // Now the store is mixed: the new document has a vector and the old ones have none.
        let mixed = scratch.run(&status, only_db);
        assert_eq!(mixed.vectors(), "1");
        assert_eq!(mixed.notes(), [note(3, 4)]);
        let semantic = ["docs", "search", "--mode", "semantic", "roof"];
        assert_eq!(scratch.run(&semantic, &envs).notes(), [note(3, 4)]);

        // The repair does not tell the person to run the repair, and ends the note.
        let repair = scratch.run(&["docs", "index", "--all"], &envs);
        assert_eq!(repair.notes(), [""; 0]);
        assert_eq!(scratch.run(&status, only_db).vectors(), "4");
        scratch.assert_no_note(only_db);
    }
}

#[test]
fn chunks_without_a_vector_are_counted_by_their_ids() {
    let scratch = Scratch::new();
    let db = scratch.indexed_store("ws/.archon/archon-data.db");
    let ids = scratch.chunk_ids();
    let store = scratch.old_vectors();
    put_vectors(&store, &ids[..1]);
    // Vectors of chunks that are gone do not stand in for the missing ones.
    put_vectors(&store, &["gone-a", "gone-b", "gone-c"].map(String::from));
    for args in VECTOR_COMMANDS {
        let ran = scratch.run(args, &[]);
        assert_eq!(ran.notes(), [note(2, 3)], "archon {args:?}");
        assert!(!ran.stdout.contains("Note: "), "{}", ran.stdout);
    }
    // An exact search uses no vectors.
    let exact = ["docs", "search", "--mode", "exact", "roof"];
    assert_eq!(scratch.run(&exact, &[]).notes(), [""; 0]);
    // A named store is meant as it is.
    scratch.assert_no_note(&[(DOCS_DB, &db), (VECTOR_DIR, &store)]);

    put_vectors(&store, &ids[1..]);
    scratch.assert_no_note(&[]);
}

#[test]
fn a_chunk_that_waits_for_the_index_is_not_reported_as_missing() {
    let scratch = Scratch::new();
    scratch.store("ws/.archon/archon-data.db");
    put_vectors(&scratch.old_vectors(), &scratch.chunk_ids()[..1]);
    for args in &VECTOR_COMMANDS[1..] {
        assert_eq!(scratch.run(args, &[]).notes(), [""; 0], "archon {args:?}");
    }
}

/// The default search keeps the results of the word search. Also when there are none, it says that
/// the search by meaning had no part in that.
#[test]
fn a_search_that_finds_nothing_says_that_another_provider_made_the_vectors() {
    let server = embedding_server();
    let scratch = Scratch::new();
    let db = scratch.indexed_store("ws/.archon/archon-data.db");
    let row = VectorWrite {
        chunk_id: &scratch.chunk_ids()[0],
        content_hash: "one",
        provider: "fastembed-onnx",
        embedding: &[0.6, 0.8],
    };
    let beside = DocVectorStore::open(scratch.old_vectors()).expect("open a vector store");
    beside.put_vectors(&[row]).expect("write a vector");
    drop(beside);
    let envs = with_server(&db, &server);
    let search = ["docs", "search", "zeppelin"];

    let ran = scratch.run(&search, &envs);
    assert!(ran.stdout.contains("No results found."), "{}", ran.stdout);
    let warnings: Vec<_> = ran
        .stdout
        .lines()
        .filter(|l| l.starts_with("Warning"))
        .collect();
    assert_eq!(
        warnings,
        [
            "Warning: semantic retrieval skipped: the vectors of this store were made by fastembed-onnx, and the \
          current embedding provider is openai-compatible. Run 'archon docs index --all' to make \
          them again."
        ]
    );

    scratch.run(&["docs", "index", "--all"], &envs);
    let ran = scratch.run(&search, &envs);
    assert!(
        ran.stdout.starts_with("Found 3 result(s)"),
        "{}",
        ran.stdout
    );
    assert!(!ran.stdout.contains("Warning"), "{}", ran.stdout);
}
