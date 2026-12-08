//! The host document: what a host is told, as one JSON document.
//!
//! **`LOOM-host`.** Which definition, the upstreams, the port, the data
//! file, how often to poll, and the leaf for each effect are all said in
//! one place, as data. Nothing here starts a process: the document is read,
//! laid over another, and settled.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use loom_server::command::{DEFAULT_LIMIT, Leaf};
use loom_server::domains::BUILT_IN;
use loom_server::host::{DEFAULT_PORT, Host, HostDocument, WrittenLeaf};
use loom_server::weave::DEFAULT_POLL;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A document that says everything a document can.
const WHOLE: &str = r#"{
  "loom": "runner",
  "port": 3002,
  "upstreams": ["http://127.0.0.1:3000"],
  "data": "runner.journal",
  "poll": "250ms",
  "leaves": {
    "work": { "command": "scripts/work", "limit": "10m" },
    "tell": { "command": "mail -s done" }
  }
}"#;

/// **`LOOM-host`.** A document that says everything settles into exactly
/// that: the definition, the port, the upstreams, the data file, the poll,
/// and each leaf with its command and its limit. A leaf that writes no
/// limit has the default one, thirty minutes.
#[test]
fn looms_host_document_says_everything_a_host_is_told() -> TestResult {
    let host = HostDocument::from_json(WHOLE)?.host()?;

    assert_eq!(host.loom, "runner");
    assert_eq!(host.port, 3002);
    assert_eq!(host.upstreams, ["http://127.0.0.1:3000"]);
    assert_eq!(host.data, Some(PathBuf::from("runner.journal")));
    assert_eq!(host.poll, Duration::from_millis(250));
    let work = Leaf::command("scripts/work").limited(Duration::from_secs(600));
    assert_eq!(host.leaves.of("work"), Some(&work));
    assert_eq!(host.leaves.of("tell"), Some(&Leaf::command("mail -s done")));
    assert_eq!(
        host.leaves.of("tell").map(|leaf| leaf.limit),
        Some(DEFAULT_LIMIT)
    );
    assert_eq!(DEFAULT_LIMIT, Duration::from_secs(30 * 60));
    assert_eq!(host.leaves.effects().count(), 2);
    Ok(())
}

/// **`LOOM-host`.** What a document leaves out is filled in when it is
/// settled: port 3000, no upstream, records in memory, a poll every second,
/// no leaf. The definition has no default: a document that names none is
/// refused, and the error says how to name one.
#[test]
fn looms_host_document_fills_in_what_is_left_out() -> TestResult {
    let host = HostDocument::from_json(r#"{ "loom": "dev" }"#)?.host()?;

    assert_eq!(
        host,
        Host {
            loom: "dev".to_string(),
            port: DEFAULT_PORT,
            upstreams: Vec::new(),
            data: None,
            poll: DEFAULT_POLL,
            leaves: std::iter::empty().collect(),
        }
    );
    assert_eq!(DEFAULT_PORT, 3000);

    let error = HostDocument::from_json("{}")?
        .host()
        .err()
        .unwrap_or_default();
    assert!(error.contains("no loom selected"), "{error}");
    assert!(error.contains("--loom"), "{error}");
    Ok(())
}

/// **`LOOM-host`.** A key the document does not know is an error, with the
/// key named and the keys there are listed: at the top, and in a leaf. A
/// leaf of a kind there is not yet, `http`, is such a key. So is a value of
/// the wrong kind, and a length of time that is not one.
#[test]
fn looms_host_document_unknown_keys_are_errors_that_name_them() {
    let cases = [
        (
            r#"{ "loom": "dev", "prot": 3000 }"#,
            "unknown field `prot`, expected one of `loom`, `port`, `upstreams`, `data`, `poll`, `leaves`",
        ),
        (
            r#"{ "loom": "dev", "upstream": [] }"#,
            "unknown field `upstream`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "timeout": "1m" } } }"#,
            "unknown field `timeout`, expected `command` or `limit`",
        ),
        (
            r#"{ "leaves": { "work": { "http": "http://127.0.0.1:9" } } }"#,
            "unknown field `http`",
        ),
        (r#"{ "leaves": { "work": {} } }"#, "missing field `command`"),
        (
            r#"{ "leaves": { "work": "scripts/work" } }"#,
            "invalid type",
        ),
        (r#"{ "port": "3000" }"#, "invalid type"),
        (r#"{ "port": 70000 }"#, "invalid value"),
        (r#"{ "poll": 1000 }"#, "invalid type"),
        (r#"{ "poll": "often" }"#, "a length of time"),
        (
            r#"{ "leaves": { "work": { "command": "cat", "limit": "10" } } }"#,
            "a length of time",
        ),
        (r#"{ "loom": "dev""#, "EOF"),
    ];

    for (document, says) in cases {
        let error = HostDocument::from_json(document)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{document}: {error:?}");
    }
}

/// **`LOOM-host`.** One document laid over another stands where it says
/// something, and gives way where it does not. That is how a flag given
/// beside a host document overrides it. The upstreams are said as one
/// list. The leaves are said effect by effect, and a leaf that names only
/// a command keeps the limit the document under it gave that effect.
#[test]
fn looms_host_document_laid_over_another_stands_where_it_speaks() -> TestResult {
    let file = HostDocument::from_json(WHOLE)?;
    let said = |command: &str, limit: Option<Duration>| WrittenLeaf {
        command: command.to_string(),
        limit,
    };

    assert_eq!(HostDocument::default().over(file.clone()), file);
    assert_eq!(file.clone().over(HostDocument::default()), file);

    let flags = HostDocument {
        loom: Some("ci".to_string()),
        port: Some(0),
        upstreams: Some(vec!["http://127.0.0.1:4000".to_string()]),
        data: Some(PathBuf::from("other.journal")),
        poll: Some(Duration::from_millis(5)),
        leaves: [
            ("work".to_string(), said("cat", None)),
            (
                "ask".to_string(),
                said("true", Some(Duration::from_secs(1))),
            ),
        ]
        .into(),
    };
    let both = flags.over(file.clone());

    assert_eq!(both.loom.as_deref(), Some("ci"));
    assert_eq!(both.port, Some(0));
    assert_eq!(
        both.upstreams,
        Some(vec!["http://127.0.0.1:4000".to_string()])
    );
    assert_eq!(both.data, Some(PathBuf::from("other.journal")));
    assert_eq!(both.poll, Some(Duration::from_millis(5)));
    assert_eq!(
        both.leaves,
        [
            (
                "work".to_string(),
                said("cat", Some(Duration::from_secs(600)))
            ),
            ("tell".to_string(), said("mail -s done", None)),
            (
                "ask".to_string(),
                said("true", Some(Duration::from_secs(1)))
            ),
        ]
        .into()
    );

    // One flag alone changes one thing.
    let port_only = HostDocument {
        port: Some(4002),
        ..HostDocument::default()
    };
    let host = port_only.over(file.clone()).host()?;
    assert_eq!(host.port, 4002);
    assert_eq!(host.loom, "runner");
    assert_eq!(host.upstreams, ["http://127.0.0.1:3000"]);
    Ok(())
}

/// **`LOOM-host`.** A host document is read from a file, and what is wrong
/// with one names the file.
#[test]
fn looms_host_document_is_read_from_a_file() -> TestResult {
    let path = std::env::temp_dir().join(format!("loom-host-document-{}.json", std::process::id()));
    std::fs::write(&path, WHOLE)?;
    let read = HostDocument::read(&path);
    std::fs::write(&path, r#"{ "lom": "dev" }"#)?;
    let misspelt = HostDocument::read(&path);
    std::fs::remove_file(&path)?;
    let absent = HostDocument::read(&path);

    assert_eq!(read?, HostDocument::from_json(WHOLE)?);
    for (error, says) in [(misspelt, "unknown field `lom`"), (absent, "host document")] {
        let error = error
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{error}");
        assert!(error.contains("loom-host-document-"), "{error}");
    }
    Ok(())
}

/// The checked-in host document for `name`.
fn example(name: &str) -> std::io::Result<HostDocument> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(format!("{name}.json"));
    HostDocument::read(&path)
}

/// **`LOOM-host`.** The host documents checked in under `examples/` are the
/// weave the README runs: one for each built-in loom, on the three ports,
/// each polling the looms it consumes from, and the runner's with the leaf
/// that does the work, for ten minutes at most. Each starts its loom; here
/// on a port the system picks, with its records kept in memory.
#[tokio::test]
async fn looms_host_checked_in_documents_start_the_three_looms() -> TestResult {
    let local = |port: u16| format!("http://127.0.0.1:{port}");
    let expected = [
        ("dev", 3000, vec![local(3001), local(3002)]),
        ("ci", 3001, vec![local(3000)]),
        ("runner", 3002, vec![local(3000)]),
    ];
    assert_eq!(expected.each_ref().map(|(name, _, _)| *name), BUILT_IN);

    for (name, port, upstreams) in expected {
        let document = example(name)?;
        let host = document.clone().host()?;
        assert_eq!(host.loom, name);
        assert_eq!(host.port, port);
        assert_eq!(host.upstreams, upstreams);
        assert_eq!(host.data, Some(PathBuf::from(format!("{name}.journal"))));
        let work = Leaf::command("scripts/work").limited(Duration::from_secs(600));
        assert_eq!(host.leaves.of("work"), (name == "runner").then_some(&work));

        let here = Host {
            port: 0,
            data: None,
            ..host
        };
        let loom = here.start("127.0.0.1").await?;
        assert_eq!(loom.manifest().name, name);
        loom.shutdown().await;
    }
    Ok(())
}
