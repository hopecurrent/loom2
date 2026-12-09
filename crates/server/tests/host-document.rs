//! The host document: what a host is told, as one JSON document.
//!
//! **`LOOM-host`.** Which definition, the port, the address to listen on, the data file, how often to
//! poll, the leaf for each effect, and the entry state of each record type
//! from each source (`LOOM-entry`) are all said in one place, as data. Nothing here starts a process: the document is read,
//! laid over another, and settled.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use loom_engine::construct::Binding;
use loom_server::command::{DEFAULT_LIMIT, Leaf};
use loom_server::domains::BUILT_IN;
use loom_server::host::{Bound, DEFAULT_LISTEN, DEFAULT_PORT, Host, HostDocument, WrittenLeaf};
use loom_server::weave::{DEFAULT_POLL, Poll};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A document that says everything a document can.
const WHOLE: &str = r#"{
  "loom": "runner",
  "port": 3002,
  "listen": "127.0.0.1",
  "posted": { "note": "queued" },
  "upstreams": {
    "http://127.0.0.1:3000/": { "lease": "queued" }
  },
  "notify": ["http://127.0.0.1:3000/"],
  "data": "runner.journal",
  "poll": "250ms",
  "leaves": {
    "work": {
      "command": "scripts/work",
      "limit": "10m",
      "results": { "worked": "reported", "work-failed": "failed" }
    },
    "tell": { "command": "mail -s done" }
  }
}"#;

/// What [`WHOLE`] binds for what is posted and for its one upstream.
fn whole_bindings() -> [Binding; 2] {
    [
        Binding::posted("note", "queued"),
        Binding::upstream("http://127.0.0.1:3000", "lease", "queued"),
    ]
}

/// **`LOOM-host`** / **`LOOM-entry`.** A document that says everything
/// settles into exactly that: the definition, the port, the data file, the
/// poll, the entry state of each posted type and of each type each upstream
/// is asked for, and each leaf with its command, its limit and the entry
/// states of the results it binds. A leaf that writes no limit has the
/// default one, thirty minutes, and one that says no `results` binds none.
#[test]
fn looms_host_document_says_everything_a_host_is_told() -> TestResult {
    let host = HostDocument::from_json(WHOLE)?.host()?;

    assert_eq!(host.loom, "runner");
    assert_eq!(host.port, 3002);
    assert_eq!(host.listen, "127.0.0.1");
    assert_eq!(host.bindings, whole_bindings());
    assert_eq!(host.data, Some(PathBuf::from("runner.journal")));
    assert_eq!(host.poll, Poll::Every(Duration::from_millis(250)));
    assert_eq!(host.notify, ["http://127.0.0.1:3000/"]);
    let work = Leaf::command("scripts/work")
        .limited(Duration::from_secs(600))
        .result("worked", "reported")
        .result("work-failed", "failed");
    assert_eq!(
        host.leaves.bindings(),
        [
            Binding::leaf("work", "work-failed", "failed"),
            Binding::leaf("work", "worked", "reported"),
        ]
    );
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
/// settled: port 3000, nothing bound, so no upstream and no posted record,
/// records in memory, a poll every second, no leaf. The definition has no default: a document that names none is
/// refused, and the error says how to name one.
#[test]
fn looms_host_document_fills_in_what_is_left_out() -> TestResult {
    let host = HostDocument::from_json(r#"{ "loom": "dev" }"#)?.host()?;

    assert_eq!(
        host,
        Host {
            loom: "dev".to_string(),
            port: DEFAULT_PORT,
            listen: DEFAULT_LISTEN.to_string(),
            bindings: Vec::new(),
            notify: Vec::new(),
            data: None,
            poll: Poll::Every(DEFAULT_POLL),
            leaves: std::iter::empty().collect(),
            folder: Some(PathBuf::new()),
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
            "unknown field `prot`, expected one of `loom`, `port`, `listen`, `posted`, `upstreams`, `notify`, `data`, `poll`, `leaves`",
        ),
        (
            r#"{ "loom": "dev", "upstream": {} }"#,
            "unknown field `upstream`",
        ),
        // **`LOOM-entry`.** An upstream is an address with what it is asked
        // for: a list of addresses binds nothing, and is not read.
        (
            r#"{ "loom": "dev", "upstreams": ["http://127.0.0.1:3001"] }"#,
            "invalid type",
        ),
        (
            r#"{ "upstreams": { "http://127.0.0.1:3001": "returned" } }"#,
            "invalid type",
        ),
        (r#"{ "posted": ["work-item"] }"#, "invalid type"),
        (
            r#"{ "leaves": { "work": { "command": "cat", "timeout": "1m" } } }"#,
            "unknown field `timeout`, expected one of `command`, `limit`, `results`",
        ),
        // A leaf's `done` and `failed` are gone, and the error says what
        // stands in their place.
        (
            r#"{ "leaves": { "work": { "command": "cat", "done": "reported" } } }"#,
            "unknown field `done`, expected one of `command`, `limit`, `results`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "failed": "failed" } } }"#,
            "unknown field `failed`, expected one of `command`, `limit`, `results`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "results": ["worked"] } } }"#,
            "invalid type",
        ),
        (
            r#"{ "leaves": { "work": { "http": "http://127.0.0.1:9" } } }"#,
            "unknown field `http`",
        ),
        (
            r#"{ "leaves": { "work": "scripts/work" } }"#,
            "invalid type",
        ),
        (r#"{ "port": "3000" }"#, "invalid type"),
        (r#"{ "port": 70000 }"#, "invalid value"),
        (r#"{ "poll": 1000 }"#, "invalid type"),
        (r#"{ "poll": "often" }"#, "a length of time"),
        (r#"{ "poll": "often" }"#, "or \"off\""),
        (r#"{ "notify": "http://127.0.0.1:1" }"#, "invalid type"),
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
/// beside a host document overrides it. What is posted is one thing said,
/// and so are the upstreams. The leaves are said effect by effect, and a
/// leaf that names only a command keeps the limit, and the `results`, that
/// the document under it gave that effect.
#[test]
fn looms_host_document_laid_over_another_stands_where_it_speaks() -> TestResult {
    let file = HostDocument::from_json(WHOLE)?;
    let said = |command: &str, limit: Option<Duration>| WrittenLeaf {
        command: Some(command.to_string()),
        limit,
        results: None,
    };
    let bound = |pairs: &[(&str, &str)]| -> Bound {
        let pairs = pairs.iter();
        pairs
            .map(|(key, state)| ((*key).to_string(), (*state).to_string()))
            .collect()
    };
    let elsewhere: BTreeMap<String, Bound> = [(
        "http://127.0.0.1:4000".to_string(),
        bound(&[("candidate", "queued")]),
    )]
    .into();

    assert_eq!(HostDocument::default().over(file.clone()), file);
    assert_eq!(file.clone().over(HostDocument::default()), file);

    let flags = HostDocument {
        loom: Some("ci".to_string()),
        port: Some(0),
        listen: Some("0.0.0.0".to_string()),
        posted: Some(bound(&[("candidate", "queued")])),
        upstreams: Some(elsewhere.clone()),
        notify: Some(vec!["http://127.0.0.1:4001".to_string()]),
        data: Some(PathBuf::from("other.journal")),
        poll: Some(Poll::Off),
        leaves: [
            ("work".to_string(), said("cat", None)),
            (
                "ask".to_string(),
                said("true", Some(Duration::from_secs(1))),
            ),
        ]
        .into(),
        folder: None,
    };
    let both = flags.over(file.clone());

    assert_eq!(both.loom.as_deref(), Some("ci"));
    assert_eq!(both.port, Some(0));
    assert_eq!(both.listen.as_deref(), Some("0.0.0.0"));
    assert_eq!(both.posted, Some(bound(&[("candidate", "queued")])));
    assert_eq!(both.upstreams, Some(elsewhere));
    assert_eq!(both.data, Some(PathBuf::from("other.journal")));
    assert_eq!(both.poll, Some(Poll::Off));
    assert_eq!(both.notify, Some(vec!["http://127.0.0.1:4001".to_string()]));
    assert_eq!(
        both.leaves,
        [
            (
                "work".to_string(),
                WrittenLeaf {
                    results: Some(bound(&[("worked", "reported"), ("work-failed", "failed")])),
                    ..said("cat", Some(Duration::from_secs(600)))
                }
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
    assert_eq!(host.bindings, whole_bindings());
    Ok(())
}

/// **`LOOM-host`.** `"poll": "off"` is a host that polls no upstream on a
/// timer, and `notify` the downstreams it tells, as they are written.
#[test]
fn looms_host_document_poll_may_be_off() -> TestResult {
    let host = HostDocument::from_json(
        r#"{ "loom": "ci", "poll": "off", "notify": ["http://127.0.0.1:3000"] }"#,
    )?
    .host()?;

    assert_eq!(host.poll, Poll::Off);
    assert_eq!(host.notify, ["http://127.0.0.1:3000"]);
    assert_eq!(Poll::read("90s"), Ok(Poll::Every(Duration::from_secs(90))));
    assert!(Poll::read("Off").is_err());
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

    let mut written = HostDocument::from_json(WHOLE)?;
    written.folder = Some(std::env::temp_dir());
    assert_eq!(read?, written);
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
/// that does the work, for ten minutes at most. Each notifies the looms
/// that poll it, so the regular poll is a fallback, once an hour.
///
/// **`LOOM-entry`.** Each binds every source and record type its loom takes
/// to an entry state the built-in definition names: the dev loom's posted
/// `work-item`, the runner's `work-result` and the ci loom's two results;
/// the ci loom's `candidate`; the runner's `lease` and what its leaf
/// results. Each starts its loom; here on a port the system picks, with its
/// records kept in memory.
#[tokio::test]
async fn looms_host_checked_in_documents_start_the_three_looms() -> TestResult {
    let local = |port: u16| format!("http://127.0.0.1:{port}");
    let (dev, ci, runner) = (local(3000), local(3001), local(3002));
    let work = Leaf::command("scripts/work")
        .limited(Duration::from_secs(600))
        .result("worked", "reported")
        .result("work-failed", "failed");
    let notified = [
        vec![ci.clone(), runner.clone()],
        vec![dev.clone()],
        vec![dev.clone()],
    ];
    for (name, notify) in BUILT_IN.iter().zip(notified) {
        let host = example(name)?.host()?;
        assert_eq!(host.notify, notify, "{name}");
        assert_eq!(host.poll, Poll::Every(Duration::from_secs(3_600)));
    }
    let expected = [
        (
            "dev",
            3000,
            vec![
                Binding::posted("work-item", "queued"),
                Binding::upstream(&ci, "admission", "admitted"),
                Binding::upstream(&ci, "rejection", "rejected"),
                Binding::upstream(&runner, "work-result", "returned"),
            ],
        ),
        (
            "ci",
            3001,
            vec![Binding::upstream(&dev, "candidate", "queued")],
        ),
        (
            "runner",
            3002,
            vec![Binding::upstream(&dev, "lease", "queued")],
        ),
    ];
    assert_eq!(expected.each_ref().map(|(name, _, _)| *name), BUILT_IN);

    for (name, port, bindings) in expected {
        let document = example(name)?;
        let host = document.clone().host()?;
        assert_eq!(host.loom, name);
        assert_eq!(host.port, port);
        assert_eq!(host.bindings, bindings);
        assert_eq!(host.data, Some(PathBuf::from(format!("{name}.journal"))));
        assert_eq!(host.leaves.of("work"), (name == "runner").then_some(&work));
        assert_eq!(
            host.leaves.bindings().len(),
            if name == "runner" { 2 } else { 0 }
        );

        let here = Host {
            port: 0,
            data: None,
            ..host
        };
        let loom = here.start().await?;
        assert_eq!(loom.manifest().name, name);
        loom.shutdown().await;
    }
    Ok(())
}

/// **`LOOM-host`.** A running loom says the address its listener is bound
/// to: a host started on `127.0.0.1` is bound to loopback.
#[tokio::test]
async fn looms_host_started_on_loopback_is_bound_to_loopback() -> TestResult {
    let host = HostDocument::from_json(r#"{ "loom": "dev", "port": 0 }"#)?.host()?;
    let loom = host.start().await?;
    assert!(loom.bound().ip().is_loopback(), "{}", loom.bound());
    assert_ne!(loom.bound().port(), 0);
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-host`.** A host listens on loopback unless it is told: a
/// document with no `listen` settles to `127.0.0.1`, and one that says
/// `"listen": "0.0.0.0"` starts a loom bound to every interface.
#[tokio::test]
async fn looms_host_listens_on_loopback_unless_told() -> TestResult {
    let untold = HostDocument::from_json(r#"{ "loom": "dev" }"#)?.host()?;
    assert_eq!(untold.listen, "127.0.0.1");
    assert_eq!(DEFAULT_LISTEN, "127.0.0.1");

    let told =
        HostDocument::from_json(r#"{ "loom": "dev", "port": 0, "listen": "0.0.0.0" }"#)?.host()?;
    assert_eq!(told.listen, "0.0.0.0");
    let loom = told.start().await?;
    assert!(loom.bound().ip().is_unspecified(), "{}", loom.bound());
    loom.shutdown().await;
    Ok(())
}
