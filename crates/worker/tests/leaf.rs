//! The Worker host's leaf, with a stand-in for the container.
//!
//! **`LOOM-command`** / **`LOOM-host`.** A leaf is a command, written as
//! the native host writes one. The host says which state's commands to
//! start, something that has containers is told, and how each command
//! ended comes back by its number. Here the thing that has containers is a
//! test: it keeps what it was told, and says how the command ended as a
//! container object would, in the same JSON.

mod support;

use std::cell::RefCell;
use std::error::Error;
use std::time::Duration;

use loom_engine::construct::Binding;
use loom_engine::serve::Poll;
use loom_engine::{Line, Started, Verb};
use loom_server::host::{self, HostDocument};
use loom_worker::host::{Config, Host};
use loom_worker::http::Request;
use loom_worker::leaf::{
    self, CommandStart, Containers, DEFAULT_LIMIT, Ended, Finished, Leaf, RESULTS_PATH,
};
use serde_json::{Value, json};

use support::{Sqlite, carrying, envelope};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://runner.test";

/// The host document the dev example is started with, as it is checked
/// in, and its definition.
const DEV: &str = include_str!("../../../examples/dev.json");
const DEV_DEFINITION: &str = include_str!("../../../examples/definitions/dev.json");

/// The state of each record of `record_type` the host holds.
fn states(host: &mut Host<Sqlite>, record_type: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let request = Request::get(&format!("/held/{record_type}"));
    let body: Vec<Value> = serde_json::from_str(&host.fetch(&request, 0).0.body)?;
    Ok(body
        .iter()
        .filter_map(|envelope| envelope["record"]["state"].as_str())
        .map(str::to_string)
        .collect())
}

/// A stand-in for what has containers: it keeps what it was told to start,
/// or refuses every start with the reason it was given.
#[derive(Default)]
struct StandIn {
    told: RefCell<Vec<(String, Value)>>,
    refuses: Option<&'static str>,
}

impl Containers for StandIn {
    async fn start(&self, name: &str, body: &str) -> Result<(), String> {
        if let Some(reason) = self.refuses {
            return Err(reason.to_string());
        }
        let body = serde_json::from_str(body).map_err(|error| error.to_string())?;
        self.told.borrow_mut().push((name.to_string(), body));
        Ok(())
    }
}

/// A host document with every key a host document has, and a leaf with
/// every key a leaf has.
const EVERY_KEY: &str = r#"{
    "loom": "../../examples/definitions/dev.json",
    "port": 3002,
    "listen": "0.0.0.0",
    "posted": { "work-item": "queued" },
    "upstreams": { "http://127.0.0.1:3000": { "work-item": "queued" } },
    "notify": ["http://127.0.0.1:3000", "http://127.0.0.1:3001"],
    "data": "dev.journal",
    "poll": "1h",
    "leaves": {
        "work": {
            "command": "scripts/work",
            "limit": "10m",
            "results": { "worked": "done", "work-failed": "failed" }
        }
    }
}"#;

/// **`LOOM-host`.** One host document is read by both hosts. A document
/// with every key starts a Worker host unchanged: the same loom, the same
/// sources bound to the same entry states, the same downstreams notified,
/// the same poll, and the same leaf, a command with its limit. `port`,
/// `listen` and `data` are read and say nothing to a Worker. So does the
/// dev example's, as it is checked in for the native host: the same
/// sources, and the same command for each of `work` and `check`, with its
/// limit.
#[test]
fn looms_host_one_host_document_is_read_by_both_hosts() -> TestResult {
    let dev = host::settle(HostDocument::from_json(DEV)?)?;
    let config = Config::document(DEV, DEV_DEFINITION, ENDPOINT)?;
    assert_eq!(config.bindings, dev.bindings);
    assert_eq!(config.notify, dev.notify);
    for name in ["work", "check"] {
        let (theirs, ours) = (dev.leaves.of(name), config.leaves.of(name));
        let (theirs, ours) = (theirs.ok_or("no leaf")?, ours.ok_or("no leaf")?);
        assert_eq!(ours.command, theirs.command, "{name}");
        assert_eq!(ours.limit, theirs.limit, "{name}");
    }
    assert!(Host::start(&config, Sqlite::new()?).is_ok());

    let native = host::settle(HostDocument::from_json(EVERY_KEY)?)?;
    let config = Config::document(EVERY_KEY, DEV_DEFINITION, ENDPOINT)?;

    assert!(native.loom.ends_with("dev.json"));
    assert_eq!(config.bindings, native.bindings);
    assert_eq!(config.notify, native.notify);
    assert_eq!(config.poll, native.poll);
    assert_eq!(config.poll, Poll::Every(Duration::from_secs(3_600)));
    assert_eq!(
        config.leaves.effects().collect::<Vec<_>>(),
        native.leaves.effects().collect::<Vec<_>>()
    );
    for name in native.leaves.effects() {
        let (theirs, ours) = (native.leaves.of(name), config.leaves.of(name));
        let (theirs, ours) = (theirs.ok_or("no leaf")?, ours.ok_or("no leaf")?);
        assert_eq!(ours.command, theirs.command, "{name}");
        assert_eq!(ours.limit, theirs.limit, "{name}");
        assert_eq!(ours.results, theirs.results, "{name}");
    }
    assert_eq!(config.leaves.bindings(), native.leaves.bindings());
    let work = config.leaves.of("work").ok_or("no leaf")?;
    assert_eq!(work.command.as_deref(), Some("scripts/work"));
    assert_eq!(work.limit, Duration::from_secs(600));

    let host = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(host.manifest().name, "runner");
    assert_eq!(host.manifest().endpoint, ENDPOINT);

    assert_eq!(native.port, 3002);
    assert_eq!(native.listen, "0.0.0.0");
    assert_eq!(
        native.data.as_deref(),
        Some(std::path::Path::new("dev.journal"))
    );
    assert_eq!(
        native.bindings,
        [
            Binding::posted("work-item", "queued"),
            Binding::upstream("http://127.0.0.1:3000", "work-item", "queued"),
        ]
    );
    Ok(())
}

/// **`LOOM-host`.** What is wrong with a host document is wrong on both
/// hosts: a key the document or a leaf does not know, a leaf's `done` or
/// `failed`, which are gone, a length of time that is not one. A Worker's
/// error names its `HOST` variable. A Worker does not read the document's
/// `loom`: a definition handed to it that is not one has nothing to serve.
#[test]
fn looms_host_document_that_is_wrong_says_why() -> TestResult {
    for (wrong, says_this) in [
        (json!({ "loom": "dev", "image": "agent" }), "unknown field"),
        (
            json!({ "loom": "dev", "leaves": { "work": { "container": "C" } } }),
            "unknown field",
        ),
        (
            json!({ "loom": "dev", "leaves": { "work": { "command": "c", "limit": "soon" } } }),
            "soon",
        ),
    ] {
        let wrong = wrong.to_string();
        assert!(HostDocument::from_json(&wrong).is_err(), "{wrong}");
        let error = Config::document(&wrong, DEV_DEFINITION, ENDPOINT)
            .err()
            .unwrap_or_default();
        assert!(error.starts_with("HOST: "), "{wrong}: {error}");
        assert!(error.contains(says_this), "{wrong}: {error}");
    }
    // The document's `loom` is not read on a Worker: it is handed its
    // definition as data, and one that is not a definition has nothing to
    // serve.
    let config = Config::document("{}", "weaver", ENDPOINT)?;
    let error = Host::start(&config, Sqlite::new()?)
        .err()
        .unwrap_or_default();
    assert!(error.starts_with("definition: "), "{error}");
    let error = Config::document(
        r#"{ "loom": "dev", "poll": "soon" }"#,
        DEV_DEFINITION,
        ENDPOINT,
    );
    assert!(error.err().unwrap_or_default().starts_with("HOST: "));

    for retired in ["done", "failed"] {
        let wrong =
            json!({ "loom": "dev", "leaves": { "work": { "command": "c", retired: "reported" } } })
                .to_string();
        let error = Config::document(&wrong, DEV_DEFINITION, ENDPOINT)
            .err()
            .unwrap_or_default();
        let native = HostDocument::from_json(&wrong)
            .err()
            .map(|error| error.to_string());
        let says_this =
            format!("unknown field `{retired}`, expected one of `command`, `limit`, `results`");
        assert!(error.contains(&says_this), "{error}");
        assert!(native.unwrap_or_default().contains(&says_this));
    }
    Ok(())
}

/// How a command ended, as its container's object writes it and as the
/// host reads it: one JSON form for each ending, and the same ending read
/// back. What the object says at [`RESULTS_PATH`] is the number and the
/// ending (`LOOM-exit`).
#[test]
fn looms_exit_ending_is_written_one_way() -> TestResult {
    let ran = Ended::Ran {
        status: 2,
        stdout: "{}".to_string(),
        stderr: "why".to_string(),
    };
    let written = [
        (
            ran,
            json!({ "ran": { "status": 2, "stdout": "{}", "stderr": "why" } }),
        ),
        (Ended::Limit, json!("limit")),
        (Ended::Lost(Some(3)), json!({ "lost": 3 })),
        (Ended::Lost(None), json!({ "lost": null })),
        (
            Ended::NotStarted("no".to_string()),
            json!({ "not_started": "no" }),
        ),
    ];
    for (ended, json) in written {
        assert_eq!(serde_json::to_value(&ended)?, json);
        assert_eq!(serde_json::from_value::<Ended>(json)?, ended);
    }

    let replied = Finished {
        number: 7,
        ended: Ended::Limit,
    };
    let written = serde_json::to_value(&replied)?;
    assert_eq!(written, json!({ "number": 7, "ended": "limit" }));
    assert_eq!(serde_json::from_value::<Finished>(written)?, replied);
    assert_eq!(RESULTS_PATH, "/results");
    Ok(())
}

/// Command 7, for the record `{"id": "c1"}`, written as `line`.
fn started(line: Line) -> Started {
    Started {
        number: 7,
        verb: Verb::Run,
        line,
        record: json!({ "id": "c1" }),
    }
}

/// A list of words, as a command's list.
fn list(words: &[&str]) -> Line {
    Line::List(words.iter().map(|word| (*word).to_string()).collect())
}

/// **`LOOM-command`** / **`LOOM-verb`.** A state's command is found as the
/// native host finds it (R8), all but the file, which the container looks
/// for: the host document's leaf for the line, or for a list's first item,
/// with its limit; else the file `leaves/<name>` when the line or the item
/// is a name; else the line or the list as written. A list whose first
/// item the host document names is run by `sh -c` with that command and
/// `"$@"`, the rest its arguments, as the native host runs it. The record
/// and the number are passed on as they are.
#[test]
fn looms_command_is_found_on_a_worker_as_on_the_native_host() {
    let leaves: leaf::Leaves = [(
        "check".to_string(),
        Leaf::command("scripts/check --all").limited(Duration::from_secs(60)),
    )]
    .into_iter()
    .collect();
    let of = |line: Line| CommandStart::of(started(line), &leaves);

    let named = of(Line::from("check"));
    assert_eq!(named.command, Line::from("scripts/check --all"));
    assert_eq!(named.file, None);
    assert_eq!(named.limit, Duration::from_secs(60));
    assert_eq!(named.number, 7);
    assert_eq!(named.name(), "7");
    assert_eq!(named.record, json!({ "id": "c1" }));

    let filed = of(Line::from("lint"));
    assert_eq!(filed.command, Line::from("lint"));
    assert_eq!(filed.file.as_deref(), Some("leaves/lint"));
    assert_eq!(filed.limit, DEFAULT_LIMIT);

    for line in ["./lint", "lint --all", ""] {
        let as_is = of(Line::from(line));
        assert_eq!(as_is.command, Line::from(line));
        assert_eq!(as_is.file, None, "{line:?}");
    }

    let hosted = of(list(&["check", "a b", "$c"]));
    assert_eq!(
        hosted.command,
        list(&[
            "sh",
            "-c",
            "scripts/check --all \"$@\"",
            "check",
            "a b",
            "$c"
        ])
    );
    assert_eq!(hosted.file, None);
    assert_eq!(hosted.limit, Duration::from_secs(60));

    let filed = of(list(&["lint", "a b"]));
    assert_eq!(filed.command, list(&["lint", "a b"]));
    assert_eq!(filed.file.as_deref(), Some("leaves/lint"));

    let as_is = of(list(&["./lint", "a b"]));
    assert_eq!(as_is.command, list(&["./lint", "a b"]));
    assert_eq!(as_is.file, None);
}

/// A loom whose start, `checking`, runs `./check`: `landing` when it
/// passed, `queued` when it failed.
const CHECKS: &str = r#"{
    "start": "checking",
    "state": {
        "checking": { "run": "./check", "move": [{ "passed": "landing" }, { "failed": "queued" }] },
        "landing": {}, "queued": {}
    },
    "consumes": ["change"],
    "produces": []
}"#;

/// **`LOOM-verb`** / **`LOOM-exit`.** A state's command is told to the
/// container object named by its number, with what [`CommandStart::body`]
/// says. One that could not be told was never started: the host takes
/// that as how command N ended, and the record goes by `failed`.
#[tokio::test]
async fn looms_verb_command_that_cannot_be_started_has_failed_on_a_worker() -> TestResult {
    let document = json!({ "posted": { "change": "checking" }, "poll": "off" });
    let config = Config::document(&document.to_string(), CHECKS, ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let change = carrying(envelope("c1", "change", 1_000, &[]), json!({ "id": "c1" }));
    let request = Request::post("/records", serde_json::to_vec(&change)?);
    assert_eq!(host.fetch(&request, 2_000).0.status, 201);
    let commands = host.commands();
    let number = commands[0].number;

    let containers = StandIn::default();
    assert!(leaf::start(&containers, commands.clone()).await.is_empty());
    let told = containers.told.take();
    assert_eq!(told[0].0, number.to_string());
    assert_eq!(told[0].1["command"], "./check");
    assert_eq!(told[0].1["record"]["id"], "c1");

    let refusing = StandIn {
        refuses: Some("status 500"),
        ..StandIn::default()
    };
    let mut lost = leaf::start(&refusing, commands).await;
    assert_eq!(
        lost,
        [Finished {
            number,
            ended: Ended::NotStarted("status 500".to_string()),
        }]
    );
    assert_eq!(host.ended(lost.remove(0), 3_000).0.status, 204);
    assert_eq!(states(&mut host, "change")?, ["queued"]);
    assert_eq!(
        host.log(),
        [format!(
            "loom: command {number}: the command could not be started: status 500"
        )]
    );
    Ok(())
}
