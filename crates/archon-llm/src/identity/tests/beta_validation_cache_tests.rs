use std::fs;

use super::*;

// Every test below drives the cache through an explicit root pointed at its
// own `TempDir`. Nothing here touches `dirs::config_dir()`, so no two tests
// share a file and the suite cannot overwrite the developer's real
// `<config>/archon/validated_betas.json`.
//
// These tests used to be marked `#[serial_test::serial(validated_betas_cache)]`
// instead. That annotation is inert under `cargo nextest`, which runs one
// process per test: an in-process mutex is not shared with anything and
// serialises nothing (see the note in `.config/nextest.toml`). The tests ran
// concurrently against one real file, and the `remove_file` in
// `resolve_and_validate_betas_falls_back_to_defaults` could land between the
// save and the load below.

#[test]
fn test_load_cached_validated_betas_returns_none_when_missing() {
    let dir = tempfile::tempdir().expect("tempdir");

    let result = load_validated_betas_in(dir.path());

    assert_eq!(
        result, None,
        "an empty cache root must read back as None, not as a stale or partial list"
    );
}

#[test]
fn test_save_and_load_validated_betas_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let betas = vec![
        "claude-code-20250219".to_string(),
        "oauth-2025-04-20".to_string(),
        "test-beta-2025-01-01".to_string(),
    ];

    save_validated_betas_in(dir.path(), &betas);
    let loaded = load_validated_betas_in(dir.path());

    assert!(loaded.is_some(), "cache should be present after saving");
    let loaded_betas = loaded.unwrap();
    assert_eq!(loaded_betas.len(), betas.len());
    for b in &betas {
        assert!(loaded_betas.contains(b), "loaded cache should contain {b}");
    }
}

#[test]
fn validated_betas_cache_uses_its_own_file_under_the_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let betas = vec!["claude-code-20250219".to_string()];

    save_validated_betas_in(dir.path(), &betas);

    // Pins the wiring the zero-argument wrappers rely on: the validated list
    // lives at `<root>/validated_betas.json` and not in the discovered-beta
    // file, which is a separate cache with a separate lifetime.
    assert!(
        dir.path().join("validated_betas.json").is_file(),
        "validated betas must be written to validated_betas.json under the root"
    );
    assert!(
        !dir.path().join("discovered_betas.json").exists(),
        "saving validated betas must not touch the discovered-beta cache"
    );
}

#[test]
fn validated_betas_cache_corrupt_file_loads_as_none_until_saved_again() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("validated_betas.json");
    let betas = vec!["oauth-2025-04-20".to_string()];
    save_validated_betas_in(dir.path(), &betas);
    fs::write(&path, "{ not json").expect("corrupt the cache file");

    assert_eq!(
        load_validated_betas_in(dir.path()),
        None,
        "a corrupt cache must read back as None, not as a panic or a stale list"
    );
    assert_eq!(
        fs::read_to_string(&path).expect("read cache"),
        "{ not json",
        "loading must leave the file as it was"
    );

    save_validated_betas_in(dir.path(), &betas);
    assert_eq!(load_validated_betas_in(dir.path()), Some(betas));
}

#[test]
fn validated_betas_cache_two_roots_stay_separate() {
    let first = tempfile::tempdir().expect("tempdir");
    let second = tempfile::tempdir().expect("tempdir");
    let first_betas = vec!["first-beta-2025-01-01".to_string()];
    let second_betas = vec![
        "second-beta-2025-02-02".to_string(),
        "oauth-2025-04-20".to_string(),
    ];

    std::thread::scope(|scope| {
        for (dir, betas) in [(&first, &first_betas), (&second, &second_betas)] {
            scope.spawn(move || {
                for _ in 0..50 {
                    save_validated_betas_in(dir.path(), betas);
                    assert_eq!(load_validated_betas_in(dir.path()).as_ref(), Some(betas));
                }
            });
        }
    });
}

#[test]
fn validated_betas_cache_write_into_a_plain_file_fails_loudly() {
    let dir = tempfile::tempdir().expect("tempdir");
    // A plain file where `<root>/validated_betas.json` belongs: creating
    // it fails for every user, root included.
    let blocker = dir.path().join("validated_betas.json");
    fs::write(&blocker, "not a directory").expect("write blocker file");

    let betas = vec!["oauth-2025-04-20".to_string()];
    let result = save_beta_cache_file(&blocker.join("nested.json"), &betas);

    assert!(
        result.is_err(),
        "a save that cannot create its directory must report the error, got {result:?}"
    );
    assert!(blocker.is_file(), "the blocking file is left in place");
}

#[test]
fn beta_cache_file_is_versioned_integrity_checked_and_private() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("archon").join("validated_betas.json");
    let betas = vec![
        "claude-code-20250219".to_string(),
        "oauth-2025-04-20".to_string(),
    ];

    save_beta_cache_file(&path, &betas).expect("cache save succeeds");

    let raw = fs::read_to_string(&path).expect("cache JSON exists");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("cache JSON parses");
    assert_eq!(value["version"], BETA_CACHE_VERSION);
    assert_eq!(value["betas"][0], betas[0]);
    let integrity = value["integrity"]
        .as_str()
        .expect("cache carries integrity field");
    assert!(integrity.starts_with("sha256:"));
    assert_eq!(integrity.len(), "sha256:".len() + 64);
    assert_eq!(load_beta_cache_file(&path), Some(betas));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "beta cache must be written as 0600");
    }
}

#[test]
fn beta_cache_load_rejects_tampered_integrity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("archon").join("discovered_betas.json");
    let betas = vec!["claude-code-20250219".to_string()];
    save_beta_cache_file(&path, &betas).expect("cache save succeeds");

    let raw = fs::read_to_string(&path).expect("cache JSON exists");
    let mut value: serde_json::Value = serde_json::from_str(&raw).expect("cache JSON parses");
    value["betas"] = serde_json::json!(["attacker-beta-2099-01-01"]);
    fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();

    assert_eq!(load_beta_cache_file(&path), None);
}

#[tokio::test]
async fn test_resolve_and_validate_betas_uses_config_betas_if_provided() {
    use crate::anthropic::AnthropicClient;
    use crate::auth::AuthProvider;
    use crate::identity::{IdentityMode, IdentityProvider};

    let dir = tempfile::tempdir().expect("tempdir");
    let auth = AuthProvider::ApiKey(crate::types::Secret::new("test-key".to_string()));
    let identity = IdentityProvider::new(
        IdentityMode::Clean,
        "test-session".to_string(),
        "test-device".to_string(),
        String::new(),
    );
    let client = AnthropicClient::new(auth, identity, None);

    let config_betas = vec!["explicit-beta-2025-01-01".to_string()];
    let result =
        resolve_and_validate_betas_in(dir.path(), &client, Some(&config_betas), Vec::new).await;

    // When config_betas is non-empty, it should be returned as-is without validation
    assert_eq!(result, config_betas);
    assert!(
        !dir.path().join("validated_betas.json").exists(),
        "an explicit config override must short-circuit before touching the cache"
    );
}

// The resolve tests below run against a cache root they own, discover
// nothing (the discovery step is passed in, so whether Claude Code is
// installed on the machine running the tests cannot change the result), and
// send their probe to a loopback listener they own: no request leaves the
// machine, and the user's cache file is never named.

/// A listener on 127.0.0.1 standing in for the Messages API. It reads each
/// request in full and puts it on the channel *before* replying, so once
/// the client call returns the channel holds every probe that was sent.
/// `reply: None` closes the connection without answering (a transport
/// error, as when the API cannot be reached); `Some((status, body))`
/// answers with that status and JSON body.
fn spawn_probe_listener(
    reply: Option<(&'static str, &'static str)>,
) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let base_url = format!("http://{}", listener.local_addr().expect("local addr"));
    let (sender, probes) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
            let (mut raw, mut chunk) = (Vec::new(), [0u8; 4096]);
            while let Ok(n @ 1..) = stream.read(&mut chunk) {
                raw.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&raw);
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = header(head, "content-length").and_then(|v| v.parse::<usize>().ok());
                if body.len() >= length.unwrap_or(0) {
                    break;
                }
            }
            if sender
                .send(String::from_utf8_lossy(&raw).into_owned())
                .is_err()
            {
                return;
            }
            if let Some((status, body)) = reply {
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        }
    });
    (base_url, probes)
}

/// The value of header `name` in a raw HTTP request head.
fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    let head = request.split("\r\n\r\n").next().unwrap_or_default();
    head.lines().skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then_some(value.trim())
    })
}

fn api_key_client(base_url: &str) -> crate::anthropic::AnthropicClient {
    use crate::anthropic::AnthropicClient;
    use crate::auth::AuthProvider;
    use crate::identity::{IdentityMode, IdentityProvider};

    let auth = AuthProvider::ApiKey(crate::types::Secret::new("test-key".to_string()));
    let identity = IdentityProvider::new(
        IdentityMode::Clean,
        "test-session".to_string(),
        "test-device".to_string(),
        String::new(),
    );
    let client = AnthropicClient::new(auth, identity, Some(base_url.into()));
    assert!(base_url.starts_with("http://127.0.0.1:"), "{base_url}");
    assert_eq!(client.api_url(), format!("{base_url}/v1/messages"));
    client
}

/// [`resolve_and_validate_betas_in`] with no config override and a discovery
/// that finds nothing (Claude Code not installed).
async fn resolve_without_claude_code(
    cache_root: &std::path::Path,
    client: &crate::anthropic::AnthropicClient,
) -> Vec<String> {
    let resolve = resolve_and_validate_betas_in(cache_root, client, None, Vec::<String>::new);
    tokio::time::timeout(std::time::Duration::from_secs(30), resolve)
        .await
        .expect("resolve_and_validate_betas_in returned within 30 s")
}

fn default_betas() -> Vec<String> {
    DEFAULT_BETAS.iter().map(|s| s.to_string()).collect()
}

/// Exactly one probe was received, sent to the messages path with
/// `DEFAULT_BETAS` (and nothing discovered) as its beta header.
fn assert_one_probe_with_default_betas(probes: &std::sync::mpsc::Receiver<String>) {
    let received: Vec<String> = probes.try_iter().collect();
    assert_eq!(received.len(), 1, "probes received: {received:#?}");
    let probe = &received[0];
    assert!(
        probe.starts_with("POST /v1/messages HTTP/1.1\r\n"),
        "{probe}"
    );
    assert_eq!(header(probe, "x-api-key"), Some("test-key"));
    assert_eq!(
        header(probe, "anthropic-beta"),
        Some(DEFAULT_BETAS.join(",").as_str())
    );
}

/// The `betas` list in `<cache_root>/validated_betas.json`, read as raw JSON
/// rather than through the cache loader.
fn betas_in_cache_file(cache_root: &std::path::Path) -> Vec<String> {
    let raw = fs::read_to_string(cache_root.join("validated_betas.json"))
        .expect("the resolve wrote its cache file");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("cache JSON parses");
    serde_json::from_value(value["betas"].clone()).expect("betas is a list of strings")
}

#[tokio::test]
async fn test_resolve_and_validate_betas_falls_back_to_defaults_when_no_discovery() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(!dir.path().join("validated_betas.json").exists());
    let (base_url, probes) = spawn_probe_listener(None);
    let client = api_key_client(&base_url);

    let result = resolve_without_claude_code(dir.path(), &client).await;

    assert_eq!(result, default_betas(), "probe failed, nothing discovered");
    assert_one_probe_with_default_betas(&probes);
    assert_eq!(betas_in_cache_file(dir.path()), default_betas());
}

#[tokio::test]
async fn test_resolve_and_validate_betas_falls_back_to_defaults_when_the_probe_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rejected =
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
    let (base_url, probes) = spawn_probe_listener(Some(("401 Unauthorized", rejected)));
    let client = api_key_client(&base_url);

    let result = resolve_without_claude_code(dir.path(), &client).await;

    assert_eq!(
        result,
        default_betas(),
        "probe answered 401, nothing discovered"
    );
    assert_one_probe_with_default_betas(&probes);
    assert_eq!(betas_in_cache_file(dir.path()), default_betas());

    // Run again on the same root: the list comes from that cache file, and
    // no second probe is sent.
    let again = resolve_without_claude_code(dir.path(), &client).await;
    assert_eq!(again, default_betas());
    let more: Vec<String> = probes.try_iter().collect();
    assert!(
        more.is_empty(),
        "a cached list must not be probed again: {more:#?}"
    );
}

#[tokio::test]
async fn resolve_never_names_the_users_cache_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (base_url, _probes) = spawn_probe_listener(None);
    let client = api_key_client(&base_url);

    let _ = resolve_without_claude_code(dir.path(), &client).await;

    // The cache the resolve wrote is the one under the root it was given;
    // the user-level file is a different path and must not have been made
    // by this test.
    assert!(
        dir.path().join("validated_betas.json").is_file(),
        "the resolve must write under the root it was given"
    );
    assert_ne!(dir.path(), beta_cache_root(), "not the user's cache root");
}
