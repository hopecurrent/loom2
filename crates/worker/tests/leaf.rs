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

use serde_json::{Value, json};
use stoe_engine::{Line, Started, Verb};
use stoe_server::host::{self, HostDocument};
use stoe_worker::host::{Config, Host};
use stoe_worker::http::Request;
use stoe_worker::leaf::{
    self, CommandStart, Containers, DEFAULT_LIMIT, Ended, Finished, Leaf, RESULTS_PATH,
};

use support::{Post, Sqlite, carrying};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://runner.test";

/// The threading the dev example is started with, as it is checked
/// in, and its weave.
const DEV: &str = include_str!("../../../examples/dev.json");
const DEV_DEFINITION: &str = include_str!("../../../examples/weaves/dev.json");

/// The state of each record the host holds: what `GET /held` serves.
fn states(host: &mut Host<Sqlite>) -> Result<Vec<String>, Box<dyn Error>> {
    let request = Request::get("/held");
    let body: Vec<Value> = serde_json::from_str(&host.fetch(&request, 0).0.body)?;
    Ok(body
        .iter()
        .filter_map(|one| one["state"].as_str())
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

/// A threading with every key a threading has, and a leaf with
/// every key a leaf has.
const EVERY_KEY: &str = r#"{
    "weave": "../../examples/weaves/dev.json",
    "port": 3002,
    "listen": "0.0.0.0",
    "data": "dev.journal",
    "leaves": {
        "work": { "command": "scripts/work", "limit": "10m" }
    }
}"#;

/// **`LOOM-host`.** One threading is read by both hosts. A document
/// with every key starts a Worker host unchanged: the same loom and the
/// same leaf, a command with its limit. `port`, `listen` and `data` are
/// read and say nothing to a Worker. So does the dev example's, as it is
/// checked in for the native host: the same command for each of `work` and
/// `check`, with its limit.
#[test]
fn looms_host_one_host_document_is_read_by_both_hosts() -> TestResult {
    let dev = host::settle(HostDocument::from_json(DEV)?)?;
    let config = Config::document(DEV, DEV_DEFINITION, ENDPOINT)?;
    for name in ["work", "check"] {
        let (theirs, ours) = (dev.leaves.of(name), config.leaves.of(name));
        let (theirs, ours) = (theirs.ok_or("no leaf")?, ours.ok_or("no leaf")?);
        assert_eq!(ours.command, theirs.command, "{name}");
        assert_eq!(ours.limit, theirs.limit, "{name}");
    }
    assert!(Host::start(&config, Sqlite::new()?).is_ok());

    let native = host::settle(HostDocument::from_json(EVERY_KEY)?)?;
    let config = Config::document(EVERY_KEY, DEV_DEFINITION, ENDPOINT)?;

    assert!(native.weave.ends_with("dev.json"));
    assert_eq!(
        config.leaves.names().collect::<Vec<_>>(),
        native.leaves.names().collect::<Vec<_>>()
    );
    for name in native.leaves.names() {
        let (theirs, ours) = (native.leaves.of(name), config.leaves.of(name));
        let (theirs, ours) = (theirs.ok_or("no leaf")?, ours.ok_or("no leaf")?);
        assert_eq!(ours.command, theirs.command, "{name}");
        assert_eq!(ours.limit, theirs.limit, "{name}");
    }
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
    Ok(())
}

/// The Worker's own configuration, as it is checked in.
const WRANGLER: &str = include_str!("../wrangler.jsonc");

/// **`LOOM-host`.** The threading the Worker is configured with, the
/// variable `HOST` in `wrangler.jsonc`, reads as a threading, and says
/// for `work` and `check` what the dev example's says. The file is JSON
/// with comments; a comment there is a line of its own.
#[test]
fn looms_host_worker_configuration_holds_a_host_document() -> TestResult {
    let json: String = WRANGLER
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let configured: Value = serde_json::from_str(&json)?;
    let document = configured["vars"]["HOST"].to_string();
    let config = Config::document(&document, DEV_DEFINITION, ENDPOINT)?;
    let dev = Config::document(DEV, DEV_DEFINITION, ENDPOINT)?;
    for name in ["work", "check"] {
        assert_eq!(config.leaves.of(name), dev.leaves.of(name), "{name}");
        assert!(config.leaves.of(name).is_some(), "{name}");
    }
    assert!(Host::start(&config, Sqlite::new()?).is_ok());
    Ok(())
}

/// Every key a threading is read with, in the order the error lists them.
/// A key added to the threading is added here.
const KEYS: &str = "`weave`, `port`, `listen`, `data`, `leaves`, `token`, `adapters`, `log_keep`, `image`, `loom`, `draft`";

/// **`LOOM-host`** (decision 0025, item 23.9). A Worker reads a threading
/// with a word it does not have as an error, as the laptop host does: the
/// error names its `HOST` variable, the word, and every key that is read,
/// the same keys on both hosts.
#[test]
fn looms_host_threading_with_an_unknown_word_is_refused_on_both_hosts() {
    let threading = r#"{ "leaves": {}, "adapter": [] }"#;
    let says = format!("unknown field `adapter`, expected one of {KEYS} at line 1");
    let worker = Config::document(threading, DEV_DEFINITION, ENDPOINT)
        .err()
        .unwrap_or_default();
    let native = HostDocument::from_json(threading)
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(worker.starts_with(&format!("HOST: {says}")), "{worker}");
    assert!(native.starts_with(&says), "{native}");
}

/// **`LOOM-host`.** What is wrong with a threading is wrong on both
/// hosts: a key the document or a leaf does not know, `posted`, which
/// bound a record type to a state and is gone (**`LOOM-entry`**), a leaf's
/// `done`, `failed` or `results`, which are gone, a length of time that is
/// not one. A Worker's
/// error names its `HOST` variable. A Worker does not read the document's
/// `weave`: a weave handed to it that is not one has nothing to serve.
#[test]
fn looms_host_document_that_is_wrong_says_why() -> TestResult {
    for (wrong, says_this) in [
        (
            json!({ "weave": "dev", "container": "agent" }),
            "unknown field",
        ),
        (
            json!({ "weave": "dev", "posted": { "work-item": "queued" } }),
            "unknown field `posted`, expected one of `weave`, `port`, `listen`, `data`, `leaves`",
        ),
        (
            json!({ "weave": "dev", "leaves": { "work": { "container": "C" } } }),
            "unknown field",
        ),
        (
            json!({ "weave": "dev", "leaves": { "work": { "command": "c", "limit": "soon" } } }),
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
    // Item 23.16: `loom`, the key the weave was named under, is refused
    // on a Worker too, in the native host's words.
    let old = json!({ "loom": "dev" }).to_string();
    let error = Config::document(&old, DEV_DEFINITION, ENDPOINT)
        .err()
        .unwrap_or_default();
    assert!(
        error.starts_with("HOST: `loom` is not read: a threading names its weave with `weave`"),
        "{error}"
    );
    // Item 23.23a: so is `draft`, its name from 23.16 to 23.23.
    let old = json!({ "draft": "dev" }).to_string();
    let error = Config::document(&old, DEV_DEFINITION, ENDPOINT)
        .err()
        .unwrap_or_default();
    assert!(
        error.starts_with("HOST: `draft` is not read: a threading names its weave with `weave`"),
        "{error}"
    );
    // Decision 0029: `image` is read, and a Worker does nothing with it.
    let image = json!({ "weave": "dev", "image": "stoe-issues:local" }).to_string();
    assert!(Config::document(&image, DEV_DEFINITION, ENDPOINT).is_ok());
    // The document's `weave` is not read on a Worker: it is handed its
    // weave as data, and one that is not a weave has nothing to
    // serve.
    let config = Config::document("{}", "weaver", ENDPOINT)?;
    let error = Host::start(&config, Sqlite::new()?)
        .err()
        .unwrap_or_default();
    assert!(error.starts_with("weave: "), "{error}");
    let error = Config::document(
        r#"{ "weave": "dev", "leaves": { "work": { "limit": "soon" } } }"#,
        DEV_DEFINITION,
        ENDPOINT,
    );
    assert!(error.err().unwrap_or_default().starts_with("HOST: "));

    for retired in ["done", "failed", "results"] {
        let wrong =
            json!({ "weave": "dev", "leaves": { "work": { "command": "c", retired: "reported" } } })
                .to_string();
        let error = Config::document(&wrong, DEV_DEFINITION, ENDPOINT)
            .err()
            .unwrap_or_default();
        let native = HostDocument::from_json(&wrong)
            .err()
            .map(|error| error.to_string());
        let says_this = format!("unknown field `{retired}`, expected `command` or `limit`");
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
        id: "c1".to_string(),
        state: "checking".to_string(),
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
/// for: the threading's leaf for the line, or for a list's first item,
/// with its limit; else the file `leaves/<name>` when the line or the item
/// is a name; else the line or the list as written. A list whose first
/// item the threading names is run by `sh -c` with that command and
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
    "weavecode": 1,
    "start": "checking",
    "state": {
        "checking": { "run": "./check", "move": [{ "completed": "landing" }, { "failed": "queued" }] },
        "landing": {}, "queued": {}
    }
}"#;

/// **`LOOM-verb`** / **`LOOM-exit`.** A state's command is told to the
/// container object named by its number, with what [`CommandStart::body`]
/// says. One that could not be told was never started: the host takes
/// that as how command N ended, and the record goes by `failed`.
#[tokio::test]
async fn looms_verb_command_that_cannot_be_started_has_failed_on_a_worker() -> TestResult {
    let config = Config::document("{}", CHECKS, ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let change = carrying(Post::new("c1"), json!({ "id": "c1" }));
    assert_eq!(host.fetch(&change.request(), 2_000).0.status, 201);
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
    assert_eq!(states(&mut host)?, ["queued"]);
    assert_eq!(
        host.log(),
        [format!(
            "loom: command {number}: the command could not be started: status 500"
        )]
    );
    Ok(())
}
