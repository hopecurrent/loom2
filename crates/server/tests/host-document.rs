//! The host document: what a host is told, as one JSON document.
//!
//! **`LOOM-host`.** Which definition, the port, the address to listen on, the data file,
//! and the leaf for each name a state's command line may be are all said in one place, as data. Nothing here starts a process: the document is read,
//! laid over another, and settled.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use loom_server::command::{DEFAULT_LIMIT, Leaf};
use loom_server::host::{self, DEFAULT_LISTEN, DEFAULT_PORT, Host, HostDocument, WrittenLeaf};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A document that says everything a document can.
const WHOLE: &str = r#"{
  "loom": "../../examples/definitions/dev.json",
  "port": 3002,
  "listen": "127.0.0.1",
  "data": "runner.journal",
  "image": "stoe-dev:local",
  "leaves": {
    "work": { "command": "scripts/work", "limit": "10m" },
    "tell": { "command": "mail -s done" }
  }
}"#;

/// **`LOOM-host`.** A document that says everything
/// settles into exactly that: the definition, the port, the data file,
/// the image its commands run in (decision 0029), and each leaf with its command and its limit. A leaf
/// that writes no limit has the default one, thirty minutes.
#[test]
fn looms_host_document_says_everything_a_host_is_told() -> TestResult {
    let host = host::settle(HostDocument::from_json(WHOLE)?)?;

    assert_eq!(host.loom, "../../examples/definitions/dev.json");
    assert_eq!(host.port, 3002);
    assert_eq!(host.listen, "127.0.0.1");
    assert_eq!(host.data, Some(PathBuf::from("runner.journal")));
    assert_eq!(host.image.as_deref(), Some("stoe-dev:local"));
    let work = Leaf::command("scripts/work").limited(Duration::from_secs(600));
    assert_eq!(host.leaves.of("work"), Some(&work));
    assert_eq!(host.leaves.of("tell"), Some(&Leaf::command("mail -s done")));
    assert_eq!(
        host.leaves.of("tell").map(|leaf| leaf.limit),
        Some(DEFAULT_LIMIT)
    );
    assert_eq!(DEFAULT_LIMIT, Duration::from_secs(30 * 60));
    assert_eq!(host.leaves.names().count(), 2);
    Ok(())
}

/// **`LOOM-host`.** What a document leaves out is filled in when it is
/// settled: port 3000, records in memory, no leaf. A document that names
/// no definition is refused, and the error says how to name one.
#[test]
fn looms_host_document_fills_in_what_is_left_out() -> TestResult {
    let host = host::settle(HostDocument::from_json(
        r#"{ "loom": "../../examples/definitions/dev.json" }"#,
    )?)?;

    assert_eq!(
        host,
        Host {
            loom: "../../examples/definitions/dev.json".to_string(),
            name: None,
            port: DEFAULT_PORT,
            listen: DEFAULT_LISTEN.to_string(),
            data: None,
            leaves: std::iter::empty().collect(),
            folder: Some(PathBuf::new()),
            token: None,
            adapters: Vec::new(),
            log_keep: 8 * 1024,
            image: None,
        }
    );
    assert_eq!(DEFAULT_PORT, 3000);

    let error = host::settle(HostDocument::from_json("{}")?)
        .err()
        .unwrap_or_default();
    assert!(error.contains("no loom selected"), "{error}");
    assert!(error.contains("--loom"), "{error}");
    Ok(())
}

/// **`LOOM-host`.** One document laid over another stands where it says
/// something, and gives way where it does not. That is how a flag given
/// beside a host document overrides it. The leaves are said name by name, and a leaf
/// that names only a command keeps the limit that the document under it
/// gave that name.
#[test]
fn looms_host_document_laid_over_another_stands_where_it_speaks() -> TestResult {
    let file = HostDocument::from_json(WHOLE)?;
    let said = |command: &str, limit: Option<Duration>| WrittenLeaf {
        command: Some(command.to_string()),
        limit,
    };

    assert_eq!(HostDocument::default().over(file.clone()), file);
    assert_eq!(file.clone().over(HostDocument::default()), file);

    let flags = HostDocument {
        loom: Some("../../examples/definitions/dev.json".to_string()),
        port: Some(0),
        listen: Some("0.0.0.0".to_string()),
        data: Some(PathBuf::from("other.journal")),
        leaves: [
            ("work".to_string(), said("cat", None)),
            (
                "ask".to_string(),
                said("true", Some(Duration::from_secs(1))),
            ),
        ]
        .into(),
        token: None,
        adapters: Vec::new(),
        log_keep: None,
        image: Some("other:local".to_string()),
        folder: None,
    };
    let both = flags.over(file.clone());

    assert_eq!(
        both.loom.as_deref(),
        Some("../../examples/definitions/dev.json")
    );
    assert_eq!(both.port, Some(0));
    assert_eq!(both.listen.as_deref(), Some("0.0.0.0"));
    assert_eq!(both.data, Some(PathBuf::from("other.journal")));
    assert_eq!(both.image.as_deref(), Some("other:local"));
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
    let host = host::settle(port_only.over(file.clone()))?;
    assert_eq!(host.port, 4002);
    assert_eq!(host.image.as_deref(), Some("stoe-dev:local"));
    assert_eq!(host.loom, "../../examples/definitions/dev.json");
    Ok(())
}

/// **`LOOM-host`.** A host document is read from a file, and what is wrong
/// with one names the file. A leaf that writes `results`, which are gone,
/// is a key it does not know, and the error lists the keys a leaf has.
#[test]
fn looms_host_document_is_read_from_a_file() -> TestResult {
    let path = std::env::temp_dir().join(format!("loom-host-document-{}.json", std::process::id()));
    std::fs::write(&path, WHOLE)?;
    let read = host::read(&path);
    std::fs::write(&path, r#"{ "lom": "dev" }"#)?;
    let misspelt = host::read(&path);
    let results =
        r#"{ "leaves": { "work": { "command": "w", "results": { "worked": "done" } } } }"#;
    std::fs::write(&path, results)?;
    let results = host::read(&path);
    std::fs::remove_file(&path)?;
    let absent = host::read(&path);

    let mut written = HostDocument::from_json(WHOLE)?;
    written.folder = Some(std::env::temp_dir());
    assert_eq!(read?, written);
    for (error, says) in [
        (misspelt, "unknown field `lom`"),
        (
            results,
            "unknown field `results`, expected `command` or `limit`",
        ),
        (absent, "host document"),
    ] {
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
    host::read(&path)
}

/// **`LOOM-host`.** The host document checked in under `examples/` is the
/// one loom the README runs, `dev`, on port 3000, with its records kept in
/// `dev.journal`. It binds the two commands its definition names to the
/// scripts that do them, the work for ten minutes at most.
///
/// **`LOOM-entry`.** A posted `work-item` is placed at the start. It names
/// its definition by the path of its file, from the root of the
/// repository, where the README starts the loom. It starts its loom; here
/// on a port the system picks, with its records kept in memory, and its
/// definition's path read from this crate's directory.
#[tokio::test]
async fn looms_host_checked_in_document_starts_the_dev_loom() -> TestResult {
    let ten_minutes = Duration::from_secs(600);
    let host = host::settle(example("dev")?)?;
    assert_eq!(host.loom, "examples/definitions/dev.json");
    assert_eq!(host.port, 3000);
    assert_eq!(host.data, Some(PathBuf::from("dev.journal")));
    assert_eq!(
        host.leaves.of("work"),
        Some(&Leaf::command("scripts/work").limited(ten_minutes))
    );
    assert_eq!(
        host.leaves.of("check"),
        Some(&Leaf::command("scripts/check").limited(ten_minutes))
    );

    let here = Host {
        loom: format!("../../{}", host.loom),
        port: 0,
        data: None,
        ..host
    };
    let loom = here.start().await?;
    assert_eq!(loom.manifest().name, "dev");
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-host`.** A running loom says the address its listener is bound
/// to: a host started on `127.0.0.1` is bound to loopback.
#[tokio::test]
async fn looms_host_started_on_loopback_is_bound_to_loopback() -> TestResult {
    let host = host::settle(HostDocument::from_json(
        r#"{ "loom": "../../examples/definitions/dev.json", "port": 0,
             "leaves": { "work": { "command": "cat" }, "check": { "command": "cat" } } }"#,
    )?)?;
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
    let untold = host::settle(HostDocument::from_json(
        r#"{ "loom": "../../examples/definitions/dev.json" }"#,
    )?)?;
    assert_eq!(untold.listen, "127.0.0.1");
    assert_eq!(DEFAULT_LISTEN, "127.0.0.1");

    let told = host::settle(HostDocument::from_json(
        r#"{ "loom": "../../examples/definitions/dev.json", "port": 0, "listen": "0.0.0.0",
             "leaves": { "work": { "command": "cat" }, "check": { "command": "cat" } } }"#,
    )?)?;
    assert_eq!(told.listen, "0.0.0.0");
    let loom = told.start().await?;
    assert!(loom.bound().ip().is_unspecified(), "{}", loom.bound());
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-host`.** No host knows a definition by name: `"loom": "dev"` is
/// the path of a file, and with no file there the host does not start. The
/// error names the file it could not read.
#[tokio::test]
async fn looms_host_definition_is_always_a_file() -> TestResult {
    let host = host::settle(HostDocument::from_json(r#"{ "loom": "dev", "port": 0 }"#)?)?;
    let error = host
        .start()
        .await
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.starts_with("definition dev: "), "{error}");
    Ok(())
}

/// Every key a threading is read with, in the order the error lists them.
/// A key added to the threading is added here.
const KEYS: &str =
    "`loom`, `port`, `listen`, `data`, `leaves`, `token`, `adapters`, `log_keep`, `image`";

/// **`LOOM-host`** (decision 0025, item 23.9). The laptop host reads a
/// threading with a word it does not have as an error, and starts
/// nothing: the error names the file, the word, and every key that is
/// read.
#[test]
fn looms_host_threading_with_an_unknown_word_is_refused() -> TestResult {
    let path = std::env::temp_dir().join(format!("loom-threading-{}.json", std::process::id()));
    let threading = r#"{ "loom": "../../examples/definitions/dev.json", "log_kept": "8kb" }"#;
    std::fs::write(&path, threading)?;
    let read = host::read(&path);
    std::fs::remove_file(&path)?;

    let error = read
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    let named = format!("host document {}: ", path.display());
    let says = format!("unknown field `log_kept`, expected one of {KEYS} at line 1");
    assert!(error.starts_with(&named), "{error}");
    assert!(error.contains(&says), "{error}");
    Ok(())
}
