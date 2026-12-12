//! The laptop host says each event to its adapters: a stol started from a
//! threading that lists them, talked to over HTTP, with
//! `adapters/append-to-file` as a real command adapter and a listener on
//! this machine as an address adapter.
//!
//! The spec has no requirement id for events yet: each test cites decision
//! 0025, points 1 and 2, and its "Read without asking".

use std::collections::HashSet;
use std::error::Error;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use serde_json::{Value, json};
use stol_host::threading::Threading;
use stol_server::http::RECORDS_PATH;
use stol_server::threading;
use tokio::net::TcpListener;
use tokio::process::Command;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A folder of its own in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("stol-events-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn write(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A record posted goes from `new` to `work`, whose command passes, fails
/// or runs out of time by what the record says; completed is `done`, failed
/// `failed`. A record sent to `limbo` runs the same command, and has no way
/// out when it fails: it is gone.
const WEAVE: &str = r#"{
  "weavecode": 0.1,
  "start": "new",
  "state": {
    "new": { "move": [{ "go": "work" }] },
    "work": { "run": "work", "move": [{ "completed": "done" }, { "failed": "failed" }] },
    "limbo": { "run": "work", "move": [{ "completed": "done" }] },
    "done": {},
    "failed": {}
  }
}"#;

/// The command `work` names: `slow` sleeps past its limit of a second,
/// `bad` says why on stderr and exits 1, `lost` exits 2, anything else
/// passes.
const WORK: &str = r#"r=$(cat); case "$r" in *slow*) sleep 5;; *bad*) echo 'it broke' >&2; exit 1;; *lost*) exit 2;; esac"#;

/// The repository's `adapters/append-to-file`.
fn append_to_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../adapters/append-to-file")
}

/// A change of `kind`, posted with the `Idempotency-Key` `id`: a refused
/// one is called by its key.
fn change(request: reqwest::RequestBuilder, id: &str, kind: &str) -> reqwest::RequestBuilder {
    request
        .header("Idempotency-Key", format!("\"{id}\""))
        .json(&json!({ "kind": kind }))
}

/// Each request a listener was sent: its headers and its body.
type Heard = Arc<Mutex<Vec<(HeaderMap, String)>>>;

/// A listener on this machine: it answers every `POST /events` 200 and
/// keeps what it was sent, and every `POST /refuse` 500. Replies with the
/// address of `/events`.
async fn listener() -> Result<(String, Heard), Failure> {
    let heard: Heard = Arc::default();
    let app = Router::new()
        .route(
            "/events",
            post(
                |State(heard): State<Heard>, headers: HeaderMap, body: String| async move {
                    heard
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((headers, body));
                },
            ),
        )
        .route(
            "/refuse",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, " no table\n") }),
        )
        .with_state(Arc::clone(&heard));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok((format!("http://{address}/events?from=stol"), heard))
}

/// The lines of `file`, each read as JSON; none when it is not there yet.
fn lines(file: &PathBuf) -> Result<Vec<Value>, Failure> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Ok(Vec::new());
    };
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

/// Wait, up to 20 seconds, until `count` says `want` or more.
async fn until(want: usize, count: impl Fn() -> Result<usize, Failure>) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(20);
    while count()? < want {
        if Instant::now() > deadline {
            return Err(format!("waited for {want}, got {}", count()?).into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(())
}

/// The one event of `type` whose subject is `subject`.
fn one<'a>(events: &'a [Value], kind: &str, subject: &str) -> Result<&'a Value, Failure> {
    let found: Vec<&Value> = events
        .iter()
        .filter(|event| event["type"] == kind && event["subject"] == subject)
        .collect();
    match found.as_slice() {
        [event] => Ok(event),
        _ => Err(format!("{} events {kind} of {subject}: {events:#?}", found.len()).into()),
    }
}

/// The last move of the record `subject`.
fn last_move<'a>(events: &'a [Value], subject: &str) -> Result<&'a Value, Failure> {
    Ok(events
        .iter()
        .rev()
        .find(|e| e["type"] == "stol.record.moved" && e["subject"] == subject)
        .ok_or_else(|| format!("no move of {subject}"))?)
}

/// Decision 0025, points 1 and 2. A host says all six events, each a
/// CloudEvent 1.0, to a command adapter, which is handed each on its stdin
/// (`adapters/append-to-file` keeps them); an address adapter is posted
/// only the types its `events` names, as `application/cloudevents+json`
/// with its headers, one read from the variable it names. A command killed
/// at its limit is said `TimedOut`, in its ending and in its move. An
/// adapter that fails, hangs, is not there or cannot be reached stops
/// nothing: every post is answered at once and every record moves.
#[tokio::test]
async fn events_reach_each_adapter_that_takes_them_and_a_bad_one_stops_nothing() -> TestResult {
    let scratch = Scratch::new("all")?;
    let weave = scratch.write("desk.json", WEAVE)?;
    let kept = scratch.0.join("events.jsonl");
    let (url, heard) = listener().await?;
    let threading = json!({
        "weave": weave,
        "port": 0,
        "leaves": { "work": { "command": WORK, "limit": "1s" } },
        "adapters": [
            { "command": "exit 3", "hears": ["trace"] },
            { "command": "sleep 60", "hears": ["trace"] },
            { "command": scratch.0.join("no-such-adapter"), "hears": ["trace"] },
            { "url": "http://127.0.0.1:9/nowhere", "hears": ["trace"] },
            {
                "command": format!(
                    "STOL_EVENTS_FILE='{}' '{}'",
                    kept.display(),
                    append_to_file().display()
                ), "hears": ["trace"]
            },
            {
                "url": url,
                "headers": { "X-Key": { "env": "EVENTS_KEY" }, "X-Plain": "plain" },
                "hears": ["stol.record.moved", "stol.command.ended"]
            }
        ]
    });
    let document = Threading::from_json(&threading.to_string())?;
    let host = threading::settle_with(document, |name| {
        (name == "EVENTS_KEY").then(|| "k3y".to_string())
    })?;
    let stol = host.start().await?;
    let base = stol.base_url().to_string();
    let client = reqwest::Client::new();

    let mut ids = Vec::new();
    for (sent, kind, state) in [
        ("e-ok", "ok", None),
        ("e-bad", "bad", None),
        ("e-slow", "slow", None),
        ("e-lost", "lost", Some("limbo")),
        ("e-refused", "ok", Some("nowhere")),
    ] {
        let began = Instant::now();
        let to = state.map_or(String::new(), |state| format!("?state={state}"));
        let request = client.post(format!("{base}{RECORDS_PATH}{to}"));
        let response = change(request, sent, kind).send().await?;
        assert!(began.elapsed() < Duration::from_secs(2), "{sent} waited");
        let reply: Value = response.json().await?;
        ids.push(reply["id"].as_str().unwrap_or_default().to_string());
    }
    let [ok, bad, slow, lost, _] = ids.as_slice() else {
        return Err(format!("{ids:?}").into());
    };

    // Five for each record that ran its command and moved on, four for the
    // one that is gone, one refused.
    until(20, || Ok(lines(&kept)?.len())).await?;
    let events = lines(&kept)?;
    assert_eq!(events.len(), 20, "{events:#?}");

    let types: HashSet<&str> = events.iter().filter_map(|e| e["type"].as_str()).collect();
    let six = [
        "stol.record.posted",
        "stol.record.refused",
        "stol.record.moved",
        "stol.record.gone",
        "stol.command.started",
        "stol.command.ended",
    ];
    assert_eq!(types, six.into_iter().collect());
    let unique: HashSet<&str> = events.iter().filter_map(|e| e["id"].as_str()).collect();
    assert_eq!(unique.len(), 20);
    for event in &events {
        assert_eq!(event["specversion"], "1.0");
        assert_eq!(event["source"], "desk");
        let time = event["time"].as_str().unwrap_or_default();
        assert!(time.len() == 24 && time.ends_with('Z'), "{time}");
    }

    assert_eq!(
        one(&events, "stol.record.posted", ok)?["data"],
        json!({ "to": "new", "reason": "Posted" })
    );
    assert_eq!(
        one(&events, "stol.record.posted", lost)?["data"],
        json!({ "to": "limbo", "reason": "Posted" })
    );
    let refused = one(&events, "stol.record.refused", "e-refused")?;
    assert_eq!(refused["data"]["reason"], "Refused");
    assert!(
        refused["data"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("nowhere"))
    );
    assert_eq!(
        one(&events, "stol.command.started", ok)?["data"],
        json!({ "from": "work", "command": "work" })
    );
    let ended = &one(&events, "stol.command.ended", ok)?["data"];
    assert_eq!(
        (ended["exit"].clone(), ended["stderr"].clone()),
        (json!(0), json!(""))
    );
    assert!(ended["duration_ms"].is_u64());
    let ended = &one(&events, "stol.command.ended", bad)?["data"];
    assert_eq!(
        (ended["exit"].clone(), ended["stderr"].clone()),
        (json!(1), json!("it broke"))
    );
    let moves: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "stol.record.moved" && e["subject"] == ok.as_str())
        .map(|e| &e["data"])
        .collect();
    assert_eq!(
        moves,
        [
            &json!({ "from": "new", "to": "work", "reason": "Otherwise" }),
            &json!({ "from": "work", "to": "done", "reason": "Completed" }),
        ]
    );
    assert_eq!(
        last_move(&events, bad)?["data"],
        json!({ "from": "work", "to": "failed", "reason": "Failed" })
    );
    assert_eq!(
        one(&events, "stol.record.gone", lost)?["data"],
        json!({ "from": "limbo", "reason": "Gone" })
    );

    // Killed at its limit: `TimedOut`, said in its ending and then in its move.
    let ended = one(&events, "stol.command.ended", slow)?;
    assert_eq!(ended["data"]["reason"], "TimedOut");
    assert!(ended["data"].get("exit").is_none(), "{ended}");
    assert!(ended["data"]["message"].is_string(), "{ended}");
    let timed_out = last_move(&events, slow)?;
    assert_eq!(
        timed_out["data"],
        json!({ "from": "work", "to": "failed", "reason": "TimedOut" })
    );
    let at = |event: &Value| events.iter().position(|e| e == event);
    assert!(at(ended) < at(timed_out));

    // The address takes only the types it names: three moves and three
    // endings of the records that moved on, and the ending of the one gone.
    until(10, || {
        Ok(heard.lock().unwrap_or_else(PoisonError::into_inner).len())
    })
    .await?;
    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(heard.len(), 10);
    for (headers, body) in &heard {
        assert_eq!(headers["content-type"], "application/cloudevents+json");
        assert_eq!(headers["x-key"], "k3y");
        assert_eq!(headers["x-plain"], "plain");
        let event: Value = serde_json::from_str(body)?;
        assert!(
            ["stol.record.moved", "stol.command.ended"]
                .contains(&event["type"].as_str().unwrap_or_default()),
            "{event}"
        );
        // The same event as the file was handed.
        assert!(events.contains(&event), "{event}");
    }

    // Every record moved, whatever the adapters did.
    let held: Vec<Value> = client
        .get(format!("{base}{RECORDS_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    let states: HashSet<(String, String)> = held
        .iter()
        .map(|h| {
            let state = h["state"].as_str();
            (
                h["id"].as_str().unwrap_or_default().to_string(),
                state.unwrap_or_default().to_string(),
            )
        })
        .collect();
    assert_eq!(
        states,
        [(ok, "done"), (bad, "failed"), (slow, "failed")]
            .into_iter()
            .map(|(id, state)| (id.clone(), state.to_string()))
            .collect()
    );

    // A hanging adapter does not hold the stol up when it stops.
    tokio::time::timeout(Duration::from_secs(5), stol.shutdown()).await?;
    Ok(())
}

/// Decision 0025, point 2. An adapter that fails is one line on stderr,
/// with the adapter and why, and the host goes on serving.
#[tokio::test]
async fn events_an_adapter_that_fails_is_one_line_on_stderr() -> TestResult {
    let scratch = Scratch::new("stderr")?;
    let weave = scratch.write(
        "plain.json",
        r#"{ "weavecode": 0.1, "start": "new", "state": { "new": { "move": [{ "go": "done" }] }, "done": {} } }"#,
    )?;
    let (url, _) = listener().await?;
    let refusing = url.replace("/events?from=stol", "/refuse");
    let threading = json!({
        "weave": weave,
        "port": 0,
        "adapters": [
            { "command": "echo nope >&2; exit 3", "hears": ["stol.record.posted"] },
            { "url": refusing, "hears": ["stol.record.posted"] }
        ]
    });
    let threading = scratch.write("host.json", &threading.to_string())?;
    let mut process = Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("--host")
        .arg(&threading)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let base = listening(&mut process).await?;
    let client = reqwest::Client::new();
    for sent in ["p-1", "p-2"] {
        let request = client.post(format!("{base}{RECORDS_PATH}"));
        let response = change(request, sent, "ok").send().await?;
        assert_eq!(response.status().as_u16(), 201);
    }
    // The adapter's two sends have had time to fail.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let id = process.id().ok_or("no process ID")?;
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(i32::try_from(id)?),
        nix::sys::signal::Signal::SIGTERM,
    )?;
    let output =
        tokio::time::timeout(Duration::from_secs(20), process.wait_with_output()).await??;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let failures: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("stol: adapter "))
        .collect();
    let refused = format!(
        "stol: adapter {}: an event was not sent: the address answered 500 Internal Server Error: no table",
        refusing.trim_end_matches('/')
    );
    let exited = "stol: adapter echo nope >&2; exit 3: an event was not sent: exit status: 3: nope";
    assert_eq!(failures.len(), 4, "{stderr}");
    assert_eq!(
        failures.iter().filter(|line| **line == refused).count(),
        2,
        "{stderr}"
    );
    assert_eq!(
        failures.iter().filter(|line| **line == exited).count(),
        2,
        "{stderr}"
    );
    Ok(())
}

/// Decision 0025, "A secret is never written in a threading". A header that
/// names a variable that is not set stops the host from starting, in words
/// that name it and the header; the value of one that is set is never
/// shown.
#[test]
fn events_a_header_whose_variable_is_not_set_stops_the_start() -> TestResult {
    let threading = json!({
        "weave": "desk.json",
        "adapters": [{ "url": "https://example.test/in?q=1", "headers": { "X-Key": { "env": "NOT_SET" }, "X-Open": "o" }, "hears": ["trace"] }]
    });
    let document = Threading::from_json(&threading.to_string())?;
    let refused = threading::settle_with(document.clone(), |_| None)
        .err()
        .ok_or("it started")?;
    assert_eq!(
        refused,
        "adapter https://example.test/in: the environment variable NOT_SET is not set, and the header X-Key is read from it"
    );
    let settled = threading::settle_with(document, |_| Some("s3cret".to_string()))?;
    let shown = format!("{:?}", settled.adapters);
    assert!(
        shown.contains("X-Key") && !shown.contains("s3cret"),
        "{shown}"
    );
    Ok(())
}

/// Decision 0031, point 2. Through the binary: an adapter whose `url` is
/// `{ "env": "NAME" }` posts each event to the address the variable
/// holds; one that fails is one line on stderr naming the variable, and no
/// line the host writes holds an address read from a variable. An adapter
/// whose `url` is written out is said as before.
#[tokio::test]
async fn decision_0031_point_2_an_adapters_address_is_read_from_a_variable() -> TestResult {
    let scratch = Scratch::new("from-env")?;
    let draft = scratch.write(
        "plain.json",
        r#"{ "weavecode": 0.1, "start": "new", "state": { "new": { "move": [{ "go": "done" }] }, "done": {} } }"#,
    )?;
    let (url, heard) = listener().await?;
    let refusing = url.replace("/events?from=stol", "/refuse");
    let posted = ["stol.record.posted"];
    let threading = json!({
        "weave": draft,
        "port": 0,
        "adapters": [
            { "url": { "env": "STOL_TEST_EVENTS_URL" }, "headers": { "X-Plain": "p" }, "hears": posted },
            { "url": { "env": "STOL_TEST_REFUSING_URL" }, "hears": posted },
            { "url": { "env": "STOL_TEST_DOWN_URL" }, "hears": posted },
            { "url": refusing, "hears": posted }
        ]
    });
    let threading = scratch.write("host.json", &threading.to_string())?;
    let down = "http://127.0.0.1:9/nowhere?key=down";
    let mut process = Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("--host")
        .arg(&threading)
        .env("STOL_TEST_EVENTS_URL", &url)
        .env("STOL_TEST_REFUSING_URL", &refusing)
        .env("STOL_TEST_DOWN_URL", down)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let base = listening(&mut process).await?;
    let client = reqwest::Client::new();
    let request = client.post(format!("{base}{RECORDS_PATH}"));
    let response = change(request, "v-1", "ok").send().await?;
    assert_eq!(response.status().as_u16(), 201);
    let count = || Ok(heard.lock().unwrap_or_else(PoisonError::into_inner).len());
    until(1, count).await?;
    {
        let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        let (headers, body) = heard.first().ok_or("nothing heard")?;
        assert_eq!(headers["x-plain"], "p");
        let event: Value = serde_json::from_str(body)?;
        assert_eq!(event["type"], "stol.record.posted");
    }
    // The other sends have had time to fail.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let id = process.id().ok_or("no process ID")?;
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(i32::try_from(id)?),
        nix::sys::signal::Signal::SIGTERM,
    )?;
    let output =
        tokio::time::timeout(Duration::from_secs(20), process.wait_with_output()).await??;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let failures: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("stol: adapter "))
        .collect();
    assert_eq!(failures.len(), 3, "{stderr}");
    assert!(
        failures.contains(
            &"stol: adapter $STOL_TEST_REFUSING_URL: an event was not sent: the address answered 500 Internal Server Error: no table"
        ),
        "{stderr}"
    );
    assert!(
        failures
            .iter()
            .any(|line| line
                .starts_with("stol: adapter $STOL_TEST_DOWN_URL: an event was not sent: ")),
        "{stderr}"
    );
    assert!(
        failures.contains(&format!(
            "stol: adapter {refusing}: an event was not sent: the address answered 500 Internal Server Error: no table"
        ).as_str()),
        "{stderr}"
    );
    let hidden = [url.as_str(), "/events", "127.0.0.1:9/", "key=down"];
    for line in stderr.lines().chain(stdout.lines()) {
        for address in hidden {
            assert!(!line.contains(address), "{address} in {line:?}");
        }
        if !line.starts_with(&format!("stol: adapter {refusing}")) {
            assert!(!line.contains("/refuse"), "{line:?}");
        }
    }
    Ok(())
}

/// Decision 0031, point 2. An adapter whose address names a variable that
/// is not set stops the start, as a header's does, in words that name the
/// variable.
#[test]
fn decision_0031_point_2_an_address_whose_variable_is_not_set_stops_the_start() -> TestResult {
    let scratch = Scratch::new("address-not-set")?;
    let threading = json!({
        "weave": "desk.json",
        "adapters": [{ "url": { "env": "STOL_TEST_NOT_SET_URL" }, "hears": ["trace"] }]
    });
    let document = Threading::from_json(&threading.to_string())?;
    let refused = threading::settle_with(document.clone(), |_| None)
        .err()
        .ok_or("it started")?;
    assert_eq!(
        refused,
        "adapter $STOL_TEST_NOT_SET_URL: the environment variable STOL_TEST_NOT_SET_URL is not set, and the address is read from it"
    );
    let settled = threading::settle_with(document, |_| {
        Some("https://ch.example.com/?query=x".to_string())
    })?;
    let shown = format!("{:?}", settled.adapters);
    assert!(
        shown.contains("$STOL_TEST_NOT_SET_URL") && !shown.contains("ch.example.com"),
        "{shown}"
    );

    let threading = scratch.write("host.json", &threading.to_string())?;
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("--host")
        .arg(&threading)
        .env_remove("STOL_TEST_NOT_SET_URL")
        .output()?;
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the environment variable STOL_TEST_NOT_SET_URL is not set"),
        "{stderr}"
    );
    Ok(())
}

/// Decision 0031, point 2. The schema and the reader agree on an adapter's
/// `url`: `cue/testdata/threading/ok/adapter-url-from-env.json` is read,
/// and `bad/adapter-url-number.json`, `"url": 3`, is refused. `cue/check`
/// is asked of both when `cue` is on this machine; without it, only the
/// reader's half is held here.
#[test]
fn decision_0031_point_2_the_schema_takes_an_address_from_a_variable() -> TestResult {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ok = root.join("cue/testdata/threading/ok/adapter-url-from-env.json");
    let bad = root.join("cue/testdata/threading/bad/adapter-url-number.json");
    let read = Threading::from_json(&std::fs::read_to_string(&ok)?)?;
    assert_eq!(read.adapters.len(), 1);
    assert_eq!(read.adapters[0].label(), "$CLICKHOUSE_URL");
    assert!(Threading::from_json(&std::fs::read_to_string(&bad)?).is_err());
    let cue = std::env::var("CUE").unwrap_or_else(|_| "cue".to_string());
    if std::process::Command::new(&cue)
        .arg("version")
        .output()
        .is_err()
    {
        eprintln!("no cue on this machine: cue/check is not asked");
        return Ok(());
    }
    let check = |file: &PathBuf| {
        std::process::Command::new(root.join("cue/check"))
            .arg(file)
            .env("CUE", &cue)
            .output()
    };
    let taken = check(&ok)?;
    assert!(
        taken.status.success(),
        "{}",
        String::from_utf8_lossy(&taken.stderr)
    );
    assert!(!check(&bad)?.status.success());
    Ok(())
}

/// The address `process` says it listens on.
async fn listening(process: &mut tokio::process::Child) -> Result<String, Failure> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let stdout = process.stdout.take().ok_or("the process has no stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    loop {
        let line = lines.next_line().await?.ok_or("the stol never listened")?;
        if let Some((_, url)) = line.split_once(" listening on ") {
            return Ok(url.to_string());
        }
    }
}

/// **`STOL-hears`.** Decision 0046, points 6 and 12. The laptop does not
/// start with an adapter that hears nothing, nor with one that hears a
/// name no way out of its weave says; the words name what is wrong.
#[test]
fn stol_hears_a_threading_whose_adapter_hears_nothing_does_not_start() -> TestResult {
    let scratch = Scratch::new("hears-nothing")?;
    scratch.write(
        "asking.json",
        r#"{ "weavecode": 0.1, "says": { "answered": [] }, "start": "asking",
             "state": { "asking": { "move": [{ "otherwise": "done", "say": "answered" }] },
                        "done": {} } }"#,
    )?;
    for (adapters, words) in [
        (
            json!([{ "command": "cat" }]),
            "an adapter says what it hears, and is told only that",
        ),
        (
            json!([{ "command": "cat", "hears": [] }]),
            "an adapter says what it hears, and is told only that",
        ),
        (
            json!([{ "command": "cat", "hears": ["answerd"] }]),
            "adapter cat: it hears \"answerd\", which no way out of the weave says",
        ),
    ] {
        let threading = scratch.write(
            "host.json",
            &json!({ "weave": "asking.json", "port": 0, "adapters": adapters }).to_string(),
        )?;
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_stol"))
            .arg("--host")
            .arg(&threading)
            .output()?;
        assert!(!output.status.success(), "{adapters}: it started");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(words), "{adapters}: {stderr}");
    }
    Ok(())
}
