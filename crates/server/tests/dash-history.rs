//! Decision 0026, point 6, item 24.14: `stol dash` shows what happened to
//! each stol, read from where its adapters wrote the events, never from the
//! stol (decision 0023, point 3): the file `adapters/append-to-file`
//! appends to, and ClickHouse's `stol_events`. Run as a user runs it, as a
//! process, beside stols started here and a stand-in for ClickHouse; no
//! spec id names the dashboard yet, so each test names the decision.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::{Value, json};
use stol_server::stol::RunningStol;
use stol_server::threading::{self, Threading};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// An issue is checked: one with a title is `accepted`, any other
/// `rejected`.
const DESK: &str = r#"{
  "weavecode": 0.1,
  "start": "posted",
  "state": {
    "posted": { "run": "check", "move": [{ "completed": "accepted" }, { "failed": "rejected" }] },
    "accepted": {},
    "rejected": {}
  }
}
"#;

const CHECK: &str =
    r#"r=$(cat); case "$r" in *title*) ;; *) echo 'title: missing' >&2; exit 1;; esac"#;

const SECRET: &str = "dash-history-s3cret";
const VARIABLE: &str = "DASH_HISTORY_TOKEN";
const KEY: &str = "dash-history-clickhouse-k3y";
const KEY_VARIABLE: &str = "DASH_HISTORY_CLICKHOUSE_KEY";
/// The reader `stol dash` reads ClickHouse as, held where it runs in
/// `CLICKHOUSE_READER_USER` and `CLICKHOUSE_READER_KEY` (finding 134).
const READER: &str = "stol_reader_a";
const READER_KEY: &str = "dash-history-reader-k3y";

/// A directory of its own in the temporary directory, removed when
/// dropped: the threading, the weave and the events beside each other.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let path =
            std::env::temp_dir().join(format!("stol-dash-history-{}-{name}", std::process::id()));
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

/// `adapters/append-to-file`, as it is in this repository.
fn append_to_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters/append-to-file")
}

/// A stol started here from [`DESK`] in `scratch`, guarded by [`SECRET`],
/// telling `adapters`, and the threading that says where it is; named
/// `name` when given, as `--name` names it.
async fn stol(
    scratch: &Scratch,
    adapters: &Value,
    name: Option<&str>,
) -> Result<(RunningStol, PathBuf), Failure> {
    let weave = scratch.write("desk.json", DESK)?;
    let mut document = json!({
        "weave": weave,
        "port": 0,
        "token": { "env": VARIABLE },
        "leaves": { "check": { "command": CHECK } },
        "adapters": adapters,
    });
    let mut host = threading::settle_with(Threading::from_json(&document.to_string())?, |_| {
        Some(SECRET.to_string())
    })?;
    host.name = name.map(str::to_string);
    let running = host.start().await?;
    document["port"] = json!(running.bound().port());
    let threading = scratch.write("threading.json", &document.to_string())?;
    Ok((running, threading))
}

/// A threading in `scratch` for a stol at a port nothing listens on, whose
/// weave is `desk.json` there, telling `adapters`.
async fn away(scratch: &Scratch, adapters: &Value) -> Result<PathBuf, Failure> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(scratch.write(
        "threading.json",
        &json!({ "weave": scratch.0.join("desk.json"), "port": port, "adapters": adapters })
            .to_string(),
    )?)
}

/// `stol dash`, running, and the address it serves on.
struct Dash {
    process: Child,
    url: String,
}

impl Dash {
    /// `stol dash` started with `threadings` and `more`, the variables of
    /// the token, of the adapter's key and of ClickHouse's reader set.
    async fn start(threadings: &[&PathBuf], more: &[&str]) -> Result<Self, Failure> {
        Self::start_as(threadings, more, true).await
    }

    /// `stol dash` started as [`Dash::start`] starts it, the reader's two
    /// variables set only when `reader`.
    async fn start_as(
        threadings: &[&PathBuf],
        more: &[&str],
        reader: bool,
    ) -> Result<Self, Failure> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_stol"));
        command
            .arg("dash")
            .args(threadings)
            .args(["--port", "0"])
            .args(more)
            .env(VARIABLE, SECRET)
            .env(KEY_VARIABLE, KEY)
            .env_remove("CLICKHOUSE_READER_USER")
            .env_remove("CLICKHOUSE_READER_KEY")
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        if reader {
            command
                .env("CLICKHOUSE_READER_USER", READER)
                .env("CLICKHOUSE_READER_KEY", READER_KEY);
        }
        let mut process = command.spawn()?;
        let stdout = process.stdout.take().ok_or("dash has no stdout")?;
        let mut lines = BufReader::new(stdout).lines();
        let url = loop {
            let line = lines.next_line().await?.ok_or("dash never listened")?;
            if let Some(url) = line.strip_prefix("dash listening on ") {
                break url.to_string();
            }
        };
        Ok(Self { process, url })
    }

    /// `GET /stols`, which never holds a token or a key.
    async fn stols(&self) -> Result<Vec<Value>, Failure> {
        let text = reqwest::get(format!("{}/stols", self.url))
            .await?
            .text()
            .await?;
        for secret in [SECRET, KEY, READER_KEY] {
            assert!(!text.contains(secret), "a secret reaches the page: {text}");
        }
        Ok(serde_json::from_str(&text)?)
    }

    async fn stop(mut self) -> TestResult {
        let id = self.process.id().ok_or("dash has no ID")?;
        kill(Pid::from_raw(i32::try_from(id)?), Signal::SIGTERM)?;
        let status = self.process.wait().await?;
        assert!(status.success(), "{status}");
        Ok(())
    }
}

/// Post `record` to `stol` with the token, and say its ID.
async fn post(stol: &RunningStol, record: &Value) -> Result<String, Failure> {
    let reply: Value = reqwest::Client::new()
        .post(format!("{}/records", stol.base_url()))
        .bearer_auth(SECRET)
        .json(record)
        .send()
        .await?
        .json()
        .await?;
    Ok(reply["id"].as_str().ok_or("no ID")?.to_string())
}

/// The lines of the file at `path`, once it has `count` of them.
async fn lines(path: &Path, count: usize) -> Result<Vec<Value>, Failure> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let lines: Vec<Value> = text
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        if lines.len() >= count {
            return Ok(lines);
        }
        if Instant::now() > deadline {
            return Err(format!("never {count} events: {lines:?}").into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// One event of `source`, as `adapters/append-to-file` keeps it.
fn event(id: &str, source: &str, kind: &str, subject: &str, data: &Value) -> String {
    json!({ "specversion": "1.0", "id": id, "source": source,
        "type": format!("stol.{kind}"), "time": format!("2026-12-10T09:00:0{}Z", id.len()),
        "subject": subject, "data": data })
    .to_string()
}

/// Decision 0026, point 6, item 24.14. For a stol whose threading lists
/// the file adapter, with `STOL_EVENTS_FILE` set in its entry, `GET
/// /stols` says the events the adapter wrote to that file, the newest
/// first, each with its ID, type, time, subject and data; each links to
/// its record, as the stol still holds it.
#[tokio::test]
async fn dash_shows_what_happened_from_the_file_adapter() -> TestResult {
    let scratch = Scratch::new("file")?;
    let file = scratch.0.join("kept.jsonl");
    let line = format!(
        "STOL_EVENTS_FILE={} {}",
        file.display(),
        append_to_file().display()
    );
    let (running, threading) = stol(
        &scratch,
        &json!([{ "command": line, "hears": ["trace"] }]),
        None,
    )
    .await?;
    let good = post(&running, &json!({ "title": "t" })).await?;
    // posted, command started, command ended, moved.
    let written = lines(&file, 4).await?;

    let dash = Dash::start(&[&threading], &[]).await?;
    let stols = dash.stols().await?;
    let history = stols[0]["history"].as_array().ok_or("no history")?;
    assert_eq!(history.len(), 1, "{history:?}");
    assert_eq!(history[0]["adapter"], "file");
    assert_eq!(history[0]["at"], json!(file.display().to_string()));
    let events = history[0]["events"].as_array().ok_or("no events")?;
    assert_eq!(events.len(), written.len());
    for (shown, kept) in events.iter().zip(written.iter().rev()) {
        for field in ["id", "type", "time", "subject", "data"] {
            assert_eq!(shown[field], kept[field], "{field}");
        }
        assert_eq!(shown["subject"], json!(good));
        assert_eq!(shown["held"], true, "{shown}");
    }
    assert_eq!(events[0]["type"], "stol.record.moved");
    assert_eq!(events[0]["data"]["to"], "accepted");
    assert_eq!(events[3]["type"], "stol.record.posted");
    dash.stop().await?;
    running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 6, item 24.14. With no `STOL_EVENTS_FILE` in the
/// entry, the file is `events.jsonl` beside the threading. Only the
/// stol's own events are said, its source the weave's name, which, while
/// the stol is down, is its file's name; an event whose record the stol
/// does not hold links to nothing.
#[tokio::test]
async fn the_file_is_beside_the_threading_when_its_entry_names_none() -> TestResult {
    let scratch = Scratch::new("beside")?;
    let threading = away(
        &scratch,
        &json!([{ "command": "adapters/append-to-file", "hears": ["trace"] }, { "command": "notify", "hears": ["trace"] }]),
    )
    .await?;
    let moved = json!({ "from": "posted", "to": "rejected", "reason": "Failed" });
    scratch.write(
        "events.jsonl",
        &[
            event(
                "1",
                "desk",
                "record.posted",
                "7",
                &json!({ "to": "posted" }),
            ),
            event("22", "other", "record.posted", "8", &json!({})),
            event("333", "desk", "record.moved", "7", &moved),
            String::new(),
        ]
        .join("\n"),
    )?;
    let dash = Dash::start(&[&threading], &[]).await?;
    let stols = dash.stols().await?;
    assert_eq!(stols[0]["health"]["up"], false);
    let history = stols[0]["history"].as_array().ok_or("no history")?;
    assert_eq!(history.len(), 1, "{history:?}");
    assert_eq!(
        history[0]["at"],
        json!(scratch.0.join("events.jsonl").display().to_string())
    );
    let ids: Vec<&Value> = history[0]["events"]
        .as_array()
        .ok_or("no events")?
        .iter()
        .map(|event| &event["id"])
        .collect();
    assert_eq!(ids, [&json!("333"), &json!("1")]);
    assert_eq!(history[0]["events"][0]["data"], moved);
    assert_eq!(history[0]["events"][0]["held"], false);
    dash.stop().await?;
    Ok(())
}

/// Decision 0026, point 6, item 24.14. `--events <file>` stands over the
/// file the entry names, and over `events.jsonl` beside the threading; a
/// file that is not there is said, in place of the events.
#[tokio::test]
async fn events_stands_over_the_file_the_threading_names() -> TestResult {
    let scratch = Scratch::new("over")?;
    let threading = away(
        &scratch,
        &json!([{ "command": "STOL_EVENTS_FILE=named.jsonl adapters/append-to-file", "hears": ["trace"] }]),
    )
    .await?;
    scratch.write(
        "named.jsonl",
        &event("1", "desk", "record.posted", "1", &json!({})),
    )?;
    scratch.write(
        "events.jsonl",
        &event("2", "desk", "record.posted", "2", &json!({})),
    )?;
    let over = scratch.write(
        "over.jsonl",
        &event("3", "desk", "record.gone", "3", &json!({})),
    )?;

    let dash = Dash::start(&[&threading], &[]).await?;
    let history = dash.stols().await?[0]["history"].clone();
    assert_eq!(
        history[0]["at"],
        json!(scratch.0.join("named.jsonl").display().to_string())
    );
    assert_eq!(history[0]["events"][0]["id"], "1");
    dash.stop().await?;

    let dash = Dash::start(&[&threading], &["--events", &over.display().to_string()]).await?;
    let history = dash.stols().await?[0]["history"].clone();
    assert_eq!(history.as_array().map(Vec::len), Some(1));
    assert_eq!(history[0]["events"][0]["id"], "3");
    dash.stop().await?;

    let missing = scratch.0.join("missing.jsonl");
    let dash = Dash::start(&[&threading], &["--events", &missing.display().to_string()]).await?;
    let history = dash.stols().await?[0]["history"].clone();
    assert_eq!(history[0]["events"], json!([]));
    assert!(
        history[0]["error"]
            .as_str()
            .is_some_and(|error| error.starts_with(&missing.display().to_string())),
        "{history}"
    );
    dash.stop().await?;
    Ok(())
}

/// What the stand-in for ClickHouse was asked: each query's parameters and
/// headers.
type Asked = Arc<Mutex<Vec<(Vec<(String, String)>, HeaderMap)>>>;

/// A stand-in for ClickHouse's HTTP interface on loopback, answering each
/// question with `status` and `body`; its port, and what it was asked.
async fn clickhouse(status: u16, body: &'static str) -> Result<(u16, Asked), Failure> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let asked: Asked = Arc::default();
    let app = axum::Router::new()
        .route(
            "/",
            axum::routing::get(
                move |State(asked): State<Asked>,
                      Query(query): Query<Vec<(String, String)>>,
                      headers: HeaderMap| async move {
                    if let Ok(mut asked) = asked.lock() {
                        asked.push((query, headers));
                    }
                    (StatusCode::from_u16(status).unwrap_or_default(), body)
                },
            ),
        )
        .with_state(asked.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok((port, asked))
}

/// The ClickHouse adapter of `adapters/README.md`, at `port` on loopback,
/// posting as a writer.
fn clickhouse_adapter(port: u16) -> Value {
    json!([{
        "url": format!("http://127.0.0.1:{port}/?query=INSERT%20INTO%20stol_events%20FORMAT%20JSONEachRow&async_insert=1"),
        "headers": { "X-ClickHouse-User": "stol_writer_a", "X-ClickHouse-Key": { "env": KEY_VARIABLE } }, "hears": ["trace"]
    }])
}

const ROWS: &str = r#"{"id":"e2","type":"stol.record.moved","ms":"1765357205501","subject":"held-one","data":{"from":"posted","to":"rejected","reason":"Failed","exit":null}}
{"id":"e1","type":"stol.record.posted","ms":1765357200000,"subject":"gone-one","data":{"to":"posted","reason":"Posted"}}
"#;

/// Decision 0026, point 6, item 24.14. For a stol whose threading lists
/// the ClickHouse adapter, the dashboard asks that adapter's host over
/// HTTP, as the reader its two variables hold and never with the
/// adapter's headers, a writer's (decision 0037, finding 134), for the
/// newest events in
/// `stol_events` whose `source` is the weave's name, and says them as it
/// says a file's: neither the address nor the key reaches the page. What
/// ClickHouse refuses is said, with its reason.
#[tokio::test]
async fn dash_shows_what_happened_from_clickhouse() -> TestResult {
    let (port, asked) = clickhouse(200, ROWS).await?;
    let (refusing, _) = clickhouse(403, "Code: 497. ACCESS_DENIED\n").await?;
    let (here, there) = (Scratch::new("clickhouse")?, Scratch::new("refused")?);
    let threading = away(&here, &clickhouse_adapter(port)).await?;
    let refused = away(&there, &clickhouse_adapter(refusing)).await?;

    let dash = Dash::start(&[&threading, &refused], &[]).await?;
    let stols = dash.stols().await?;
    let text = serde_json::to_string(&stols)?;
    for address in [port, refusing] {
        assert!(!text.contains(&format!(":{address}")), "{text}");
    }
    let history = &stols[0]["history"];
    assert_eq!(history[0]["adapter"], "clickhouse");
    assert_eq!(history[0]["at"], "ClickHouse");
    let events = history[0]["events"].as_array().ok_or("no events")?;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["id"], "e2");
    assert_eq!(events[0]["time"], "2025-12-10T09:00:05.501Z");
    assert_eq!(
        events[0]["data"],
        json!({ "from": "posted", "to": "rejected", "reason": "Failed" })
    );
    assert_eq!(events[0]["held"], false, "the stol is down");
    assert_eq!(events[1]["time"], "2025-12-10T09:00:00.000Z");
    assert!(
        stols[1]["history"][0]["error"]
            .as_str()
            .is_some_and(|error| error.contains("403") && error.contains("ACCESS_DENIED")),
        "{}",
        stols[1]["history"]
    );

    let asked = asked.lock().map_err(|error| error.to_string())?.clone();
    let (query, headers) = asked.first().ok_or("ClickHouse was not asked")?;
    let parameter = |name: &str| {
        query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(parameter("param_source"), Some("desk"));
    let select = parameter("query").ok_or("no query")?;
    assert!(select.starts_with("SELECT "), "{select}");
    assert!(
        select.contains("FROM stol_events WHERE source = {source:String} ORDER BY time DESC"),
        "{select}"
    );
    assert_eq!(parameter("async_insert"), None, "the insert's own settings");
    assert_eq!(headers["x-clickhouse-user"], READER);
    assert_eq!(headers["x-clickhouse-key"], READER_KEY);
    assert_eq!(headers.get_all("x-clickhouse-key").iter().count(), 1);
    dash.stop().await?;
    Ok(())
}

/// Decision 0037, finding 134. With the reader's variables not set,
/// ClickHouse is not asked, and the stol's ClickHouse history says which
/// variables, by name; the file's history beside it, and the rest of the
/// page, are as ever. No address and no key reaches the page.
#[tokio::test]
async fn with_no_reader_the_clickhouse_history_says_which_variable() -> TestResult {
    let (port, asked) = clickhouse(200, ROWS).await?;
    let scratch = Scratch::new("no-reader")?;
    let mut adapters = clickhouse_adapter(port);
    if let Some(adapters) = adapters.as_array_mut() {
        adapters.insert(
            0,
            json!({ "command": "adapters/append-to-file", "hears": ["trace"] }),
        );
    }
    scratch.write("desk.json", DESK)?;
    scratch.write(
        "events.jsonl",
        &format!(
            "{}\n",
            event(
                "f1",
                "desk",
                "stol.record.posted",
                "one",
                &json!({ "to": "posted" })
            )
        ),
    )?;
    let threading = away(&scratch, &adapters).await?;
    let dash = Dash::start_as(&[&threading], &[], false).await?;
    let stols = dash.stols().await?;
    let text = serde_json::to_string(&stols)?;
    assert!(!text.contains(&format!(":{port}")), "{text}");
    let history = &stols[0]["history"];
    assert_eq!(history[0]["adapter"], "file");
    assert_eq!(history[0]["events"][0]["id"], "f1", "{history}");
    assert_eq!(history[1]["adapter"], "clickhouse");
    assert_eq!(history[1]["events"], json!([]));
    let error = history[1]["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with(
            "the environment variables CLICKHOUSE_READER_USER and CLICKHOUSE_READER_KEY are not set"
        ),
        "{error}"
    );
    assert!(stols[0]["drawing"]["svg"].is_string(), "{}", stols[0]);
    assert!(asked.lock().map_err(|error| error.to_string())?.is_empty());
    dash.stop().await?;
    Ok(())
}

/// Decision 0026, point 6, item 24.14. A stol that is up is asked of
/// ClickHouse by the name its health says, which `--name` may have given
/// it, not its weave file's.
#[tokio::test]
async fn clickhouse_is_asked_for_the_running_stol_by_its_name() -> TestResult {
    let scratch = Scratch::new("named")?;
    let (port, asked) = clickhouse(200, "").await?;
    let (running, threading) = stol(&scratch, &clickhouse_adapter(port), Some("issues")).await?;
    let dash = Dash::start(&[&threading], &[]).await?;
    let stols = dash.stols().await?;
    assert_eq!(stols[0]["history"][0]["events"], json!([]));
    let asked = asked.lock().map_err(|error| error.to_string())?.clone();
    let (query, _) = asked.first().ok_or("ClickHouse was not asked")?;
    assert!(
        query
            .iter()
            .any(|(key, value)| key == "param_source" && value == "issues"),
        "{query:?}"
    );
    dash.stop().await?;
    running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 6, item 24.14. A stol with no adapter the
/// dashboard can read has no history, and the page says so in one line.
#[tokio::test]
async fn a_stol_with_no_adapter_dash_reads_says_so() -> TestResult {
    let scratch = Scratch::new("none")?;
    let threading = away(
        &scratch,
        &json!([{ "command": "notify", "hears": ["trace"] }, { "url": "https://hook.example/", "hears": ["trace"] }]),
    )
    .await?;
    let dash = Dash::start(&[&threading], &[]).await?;
    assert_eq!(dash.stols().await?[0]["history"], json!([]));
    let page = reqwest::get(format!("{}/", dash.url)).await?.text().await?;
    assert!(
        page.contains("what happened: no adapter dash reads (append-to-file or ClickHouse)"),
        "{page}"
    );
    dash.stop().await?;
    Ok(())
}
