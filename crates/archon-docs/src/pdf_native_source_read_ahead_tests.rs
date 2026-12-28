//! Tests of the pdf-native read-ahead: the default job count, J sidecars at once with
//! one outcome per document, documents the route test rejects, killed runs, the route test.

use super::*;

// ---------------------------------------------------------------------------
// the read-ahead
// ---------------------------------------------------------------------------

#[test]
fn default_jobs_is_the_core_count_capped_by_memory() {
    const GIB: u64 = 1 << 30;
    assert_eq!(
        default_jobs(24, Some(76 * GIB)),
        24,
        "a 24-core host with 76 GiB free"
    );
    assert_eq!(
        default_jobs(12, Some(16 * GIB)),
        11,
        "a 23 GB machine with 16 GiB free: 70 % of it, 1 GiB each"
    );
    assert_eq!(default_jobs(8, None), 8, "no /proc/meminfo: the core count");
    assert_eq!(default_jobs(4, Some(0)), 1, "never below one");
}

/// A stand-in sidecar (`sh script <pdf>`): logs its start and end, sleeps `secs`, prints a tree
/// whose one paragraph is the PDF's file name; exits 3 for a file named `bad.pdf`.
#[cfg(unix)]
fn read_ahead_fixture(dir: &Path, secs: f32) -> (PdfNativeSource, PathBuf) {
    let log = dir.join("runs.log");
    let script = dir.join("slow_native.sh");
    std::fs::write(
        &script,
        format!(
            "name=$(basename \"$1\")\necho \"start $name $(date +%s.%N)\" >> '{log}'\n\
             [ \"$name\" = bad.pdf ] && {{ echo \"end $name $(date +%s.%N)\" >> '{log}'; exit 3; }}\nsleep {secs}\n\
             echo \"end $name $(date +%s.%N)\" >> '{log}'\n\
             printf '{{\"block_type\":\"Document\",\"children\":[{{\"block_type\":\"Page\",\"id\":\"/page/0/Page/0\",\"bbox\":[0,0,612,792],\"children\":[{{\"block_type\":\"Text\",\"id\":\"/page/0/Text/0\",\"bbox\":[72,72,540,100],\"html\":\"<p>%s</p>\",\"children\":[]}}]}}]}}' \"$name\"\n",
            log = log.display()
        ),
    )
    .unwrap();
    (
        PdfNativeSource {
            python: crate::test_exec::sh_interpreter(dir),
            script,
            engine: archon_policy::PdfNativeEngine::Tsv,
        },
        log,
    )
}

fn fixture_docs(dir: &Path, names: &[&str]) -> Vec<(PathBuf, bool)> {
    names
        .iter()
        .map(|n| {
            let p = dir.join(n);
            std::fs::write(&p, b"%PDF-1.4 stand-in").unwrap();
            (p, true)
        })
        .collect()
}

/// The most runs the log shows going at the same time.
fn most_at_once(log: &Path) -> usize {
    let mut events: Vec<(f64, i32)> = std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let kind = f.next()?;
            let t: f64 = f.nth(1)?.parse().ok()?;
            Some((t, if kind == "start" { 1 } else { -1 }))
        })
        .collect();
    events.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let (mut now, mut most) = (0i32, 0i32);
    for (_, d) in events {
        now += d;
        most = most.max(now);
    }
    most as usize
}

// unix-only: the stand-in sidecars are `sh` scripts (`read_ahead_fixture`), which Windows
// cannot run.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial_test::serial(docs_global_state)]
async fn read_ahead_runs_j_at_once_and_each_document_gets_its_own_outcome() {
    let dir = tempfile::tempdir().unwrap();
    let (source, log) = read_ahead_fixture(dir.path(), 1.0);
    let names = [
        "d0.pdf", "d1.pdf", "bad.pdf", "d3.pdf", "d4.pdf", "d5.pdf", "d6.pdf",
    ];
    let docs = fixture_docs(dir.path(), &names);
    let started = std::time::Instant::now();
    let ra = ReadAhead::start_with(
        docs.clone(),
        source.clone(),
        PdfPolicy::default(),
        3,
        |_, _| async { true },
    )
    .expect("J = 3 starts a read-ahead");
    for (k, (path, _)) in docs.iter().enumerate() {
        ra.advance(k);
        let outcome = take_read_ahead(&source, path).await.expect("read ahead");
        if names[k] == "bad.pdf" {
            assert!(outcome.is_err(), "the failing document fails alone");
        } else {
            let blocks = outcome.expect("ok").expect("blocks");
            assert_eq!(blocks[0].text, names[k], "document {k} gets its own run");
        }
    }
    let secs = started.elapsed().as_secs_f64();
    drop(ra);
    // six runs of 1 s, three at a time: 2 s; one at a time they would take 6 s
    assert!((1.9..4.5).contains(&secs), "took {secs:.2} s");
    assert!(most_at_once(&log) <= 3, "never more than J at once");
    assert!(most_at_once(&log) >= 2, "several at once");
    // the same command run directly gives the same outcome
    let direct = source.blocks_for(&docs[0].0).await.unwrap().unwrap();
    assert_eq!(direct[0].text, "d0.pdf");
}

// unix-only: the stand-in sidecars are `sh` scripts (`read_ahead_fixture`), which Windows
// cannot run.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial_test::serial(docs_global_state)]
async fn a_document_the_route_test_rejects_and_another_command_get_no_read_ahead() {
    let dir = tempfile::tempdir().unwrap();
    let (source, log) = read_ahead_fixture(dir.path(), 0.1);
    let docs = fixture_docs(dir.path(), &["a.pdf", "scan.pdf", "c.pdf"]);
    let ra = ReadAhead::start_with(
        docs.clone(),
        source.clone(),
        PdfPolicy::default(),
        2,
        |p: PathBuf, _| async move { !p.ends_with("scan.pdf") },
    )
    .unwrap();
    ra.advance(0);
    assert!(take_read_ahead(&source, &docs[0].0).await.is_some());
    ra.advance(1);
    assert!(
        take_read_ahead(&source, &docs[1].0).await.is_none(),
        "rejected: the pipeline decides"
    );
    ra.advance(2);
    let other = PdfNativeSource {
        script: dir.path().join("other.sh"),
        ..source.clone()
    };
    assert!(
        take_read_ahead(&other, &docs[2].0).await.is_none(),
        "another command is not served"
    );
    drop(ra);
    let runs = std::fs::read_to_string(&log).unwrap();
    assert!(
        !runs.contains("scan.pdf"),
        "no sidecar started for the rejected document: {runs}"
    );
    // J = 1: no read-ahead at all
    assert!(
        ReadAhead::start_with(
            docs.clone(),
            source.clone(),
            PdfPolicy::default(),
            1,
            |_, _| async { true }
        )
        .is_none()
    );
    assert!(take_read_ahead(&source, &docs[0].0).await.is_none());
}

/// Whether process `pid` is gone (or a zombie awaiting its reaper).
fn process_gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => {
            stat.rsplit(')')
                .next()
                .and_then(|r| r.split_whitespace().next())
                == Some("Z")
        }
    }
}

// linux-only: a sidecar's death is read from /proc/<pid>/stat, and the stand-in sidecar is
// a `sh` script.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial_test::serial(docs_global_state)]
async fn runs_not_taken_are_stopped_and_their_sidecars_killed() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("stuck.sh");
    std::fs::write(
        &script,
        format!(
            "echo $$ > '{}'/\"$(basename \"$1\").pid\"\nexec sleep 60\n",
            dir.path().display()
        ),
    )
    .unwrap();
    let source = PdfNativeSource {
        python: crate::test_exec::sh_interpreter(dir.path()),
        script,
        engine: archon_policy::PdfNativeEngine::Tsv,
    };
    let docs = fixture_docs(dir.path(), &["x.pdf", "y.pdf", "z.pdf"]);
    let ra = ReadAhead::start_with(
        docs.clone(),
        source,
        PdfPolicy::default(),
        3,
        |_, _| async { true },
    )
    .unwrap();
    let pid_of = |n: &str| {
        std::fs::read_to_string(dir.path().join(format!("{n}.pid")))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
    };
    for _ in 0..100 {
        if ["x.pdf", "y.pdf", "z.pdf"]
            .iter()
            .all(|n| pid_of(n).is_some())
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let (x, y, z) = (
        pid_of("x.pdf").unwrap(),
        pid_of("y.pdf").unwrap(),
        pid_of("z.pdf").unwrap(),
    );
    // the run moves past x and y without their pipeline asking: their sidecars are killed
    ra.advance(2);
    for _ in 0..100 {
        if process_gone(x) && process_gone(y) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        process_gone(x) && process_gone(y),
        "left-behind sidecars killed"
    );
    assert!(!process_gone(z), "the current document's sidecar runs on");
    // the run ends: the rest is killed
    drop(ra);
    for _ in 0..100 {
        if process_gone(z) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        process_gone(z),
        "the read-ahead's end kills what is still running"
    );
}

#[tokio::test]
#[serial_test::serial(docs_global_state)]
async fn the_native_route_test_follows_the_pipelines() {
    let pdf = PdfPolicy::default();
    assert!(
        !takes_native_route(PathBuf::from("/nonexistent/x.pdf"), pdf.clone()).await,
        "no text layer"
    );
    let real = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/_tables12");
    if let Some(p) = std::fs::read_dir(&real).ok().and_then(|mut d| {
        d.find_map(|e| {
            let p = e.ok()?.path();
            (p.extension()? == "pdf").then_some(p)
        })
    }) {
        assert!(
            takes_native_route(p.clone(), pdf.clone()).await,
            "a born-digital paper: {}",
            p.display()
        );
        let marker_first = PdfPolicy {
            prefer_marker_for_born_digital: true,
            ..pdf.clone()
        };
        assert!(
            !takes_native_route(p, marker_first).await,
            "Marker preferred: no native route"
        );
    }
}

// unix-only: the stand-in sidecars are `sh` scripts (`read_ahead_fixture`), which Windows
// cannot run.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial_test::serial(docs_global_state)]
async fn a_run_with_nothing_to_read_ahead_takes_no_read_ahead() {
    // One read-ahead per process, so a directory run of text files (no document may be read
    // ahead) must not take it: upstream's resume and contention tests ingest such folders outside
    // this serial group, and a read-ahead they held made the tests above find another active.
    let dir = tempfile::tempdir().unwrap();
    let (source, _log) = read_ahead_fixture(dir.path(), 0.0);
    let none_may: Vec<(PathBuf, bool)> = fixture_docs(dir.path(), &["a.md", "b.md"])
        .into_iter()
        .map(|(p, _)| (p, false))
        .collect();
    let idle = ReadAhead::start_with(
        none_may,
        source.clone(),
        PdfPolicy::default(),
        3,
        |_, _| async { true },
    );
    assert!(idle.is_none(), "nothing to read ahead: no read-ahead");
    let docs = fixture_docs(dir.path(), &["d0.pdf"]);
    let ra = ReadAhead::start_with(docs, source, PdfPolicy::default(), 3, |_, _| async { true });
    assert!(
        ra.is_some(),
        "the slot is free for a run that has something to read ahead"
    );
    drop(idle);
}
