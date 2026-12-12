//! Decision 0026, point 5, item 24.13: `stol dash` shows, for each stol,
//! the records that have waited longest in their state, and opens a
//! record's log, as the stol's `GET /records/{id}` serves it (decision
//! 0025, point 7). Run as a user runs it, as a process, beside stols
//! started here; no spec id names the dashboard yet, so each test names
//! the decision.

use std::error::Error;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::{Value, json};
use stol_server::stol::RunningStol;
use stol_server::threading::{self, Threading};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// An issue is checked: one that passes is `accepted`, and is let go an
/// hour later; one that fails is `rejected`, and stays.
const DESK: &str = r#"{
  "weavecode": 0.1,
  "start": "posted",
  "state": {
    "posted": { "run": "check", "move": [{ "completed": "accepted" }, { "failed": "rejected" }] },
    "accepted": { "move": [{ "after": "1h", "go": "done" }] },
    "rejected": {},
    "done": {}
  }
}
"#;

/// The command `check` names: an issue with no title fails, saying so on
/// stderr; any other passes.
const CHECK: &str =
    r#"r=$(cat); case "$r" in *title*) ;; *) echo 'title: missing' >&2; exit 1;; esac"#;

const SECRET: &str = "dash-records-s3cret";
const VARIABLE: &str = "DASH_RECORDS_TOKEN";

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let path =
            std::env::temp_dir().join(format!("stol-dash-records-{}-{name}", std::process::id()));
        std::fs::write(&path, text)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A stol started here from [`DESK`], guarded by [`SECRET`], and the
/// threading that says where it is.
struct Stol {
    running: RunningStol,
    _weave: Scratch,
    threading: Scratch,
}

async fn stol(name: &str) -> Result<Stol, Failure> {
    let weave = Scratch::holding(&format!("{name}.json"), DESK)?;
    let mut document = json!({
        "weave": weave.0,
        "port": 0,
        "token": { "env": VARIABLE },
        "leaves": { "check": { "command": CHECK } },
    });
    let host = threading::settle_with(Threading::from_json(&document.to_string())?, |_| {
        Some(SECRET.to_string())
    })?;
    let running = host.start().await?;
    document["port"] = json!(running.bound().port());
    let threading = Scratch::holding(&format!("{name}-threading.json"), &document.to_string())?;
    Ok(Stol {
        running,
        _weave: weave,
        threading,
    })
}

/// `stol dash`, running, and the address it serves on.
struct Dash {
    process: Child,
    url: String,
}

impl Dash {
    /// `stol dash` started with `threadings`, the token's variable set
    /// when `token` is.
    async fn start(threadings: &[&PathBuf], token: bool) -> Result<Self, Failure> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_stol"));
        command
            .arg("dash")
            .args(threadings)
            .args(["--port", "0"])
            .env_remove(VARIABLE)
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        if token {
            command.env(VARIABLE, SECRET);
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

    /// `GET <path>` of the dashboard: its status and its body as JSON.
    async fn get(&self, path: &str) -> Result<(u16, Value), Failure> {
        let reply = reqwest::get(format!("{}{path}", self.url)).await?;
        let status = reply.status().as_u16();
        let text = reply.text().await?;
        assert!(!text.contains(SECRET), "the token reaches the page: {text}");
        Ok((status, serde_json::from_str(&text)?))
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

/// What `stol` holds, once nothing is left in `posted`.
async fn checked(stol: &RunningStol) -> Result<Vec<Value>, Failure> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let held: Vec<Value> = reqwest::Client::new()
            .get(format!("{}/records", stol.base_url()))
            .bearer_auth(SECRET)
            .send()
            .await?
            .json()
            .await?;
        if held.iter().all(|record| record["state"] != "posted") {
            return Ok(held);
        }
        if Instant::now() > deadline {
            return Err(format!("never checked: {held:?}").into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

const DAY: u64 = 86_400_000;

/// The time of day `at`, written as a stol writes `since`, in
/// milliseconds.
fn of_day(at: &str) -> Result<u64, Failure> {
    let part = |from: usize, to: usize| -> Result<u64, Failure> {
        Ok(at.get(from..to).ok_or("too short")?.parse()?)
    };
    Ok(part(11, 13)? * 3_600_000 + part(14, 16)? * 60_000 + part(17, 19)? * 1_000 + part(20, 23)?)
}

/// A port nothing listens on: one the system handed out and took back.
async fn closed_port() -> std::io::Result<u16> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    listener.local_addr().map(|address| address.port())
}

/// Decision 0026, point 5, item 24.13. For each stol, `GET /stols` says
/// the five records that have been in their state longest, the longest
/// first: each with its ID, its state, its `since`, how long it has
/// waited, and, where its state has an `after` way out in the weave, when
/// that way out opens, `since` and the time.
#[tokio::test]
async fn dash_shows_the_records_waiting_longest() -> TestResult {
    let desk = stol("longest").await?;
    for n in 0..7 {
        let issue = if n % 2 == 0 {
            json!({ "title": format!("issue {n}") })
        } else {
            json!({ "body": n })
        };
        post(&desk.running, &issue).await?;
        // Each `since` its own millisecond.
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let held = checked(&desk.running).await?;
    let mut earliest: Vec<&Value> = held.iter().collect();
    earliest.sort_by_key(|record| record["since"].as_str().unwrap_or("").to_string());

    let dash = Dash::start(&[&desk.threading.0], true).await?;
    let (status, stols) = dash.get("/stols").await?;
    assert_eq!(status, 200);
    let waiting = stols[0]["waiting"].as_array().ok_or("no waiting")?;
    assert_eq!(waiting.len(), 5);
    for (shown, record) in waiting.iter().zip(&earliest) {
        assert_eq!(shown["id"], record["id"]);
        assert_eq!(shown["state"], record["state"]);
        assert_eq!(shown["since"], record["since"]);
        let waited = shown["waited_ms"].as_u64().ok_or("no waited_ms")?;
        assert!(waited < 60_000, "{shown}");
        match shown["state"].as_str() {
            Some("accepted") => {
                let since = shown["since"].as_str().ok_or("no since")?;
                let due = shown["due"].as_str().ok_or("no due")?;
                assert_eq!(
                    (of_day(due)? + DAY - of_day(since)?) % DAY,
                    3_600_000,
                    "an hour on: {since} {due}"
                );
            }
            Some("rejected") => assert!(shown.get("due").is_none(), "{shown}"),
            other => return Err(format!("{other:?}").into()),
        }
    }
    dash.stop().await?;
    desk.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5; decision 0025, point 7; item 24.13. A record
/// opens its log: `GET /stols/{n}/records/{id}` is what the `n`th stol,
/// counted from 0 in the order the threadings were given, serves at
/// `GET /records/{id}` with its token, the token never in the answer:
/// each move with its reason, and the move after a command with the
/// command, its exit status and the end of its stderr. An ID nothing is
/// held under is the stol's 404, a stol the dashboard does not watch is
/// 404, and one that does not answer is 502, with why.
#[tokio::test]
async fn a_record_opens_its_log() -> TestResult {
    let desk = stol("log").await?;
    let bad = post(&desk.running, &json!({ "body": "none" })).await?;
    checked(&desk.running).await?;
    let away = Scratch::holding(
        "away-threading.json",
        &json!({ "weave": "away.json", "port": closed_port().await?, "token": { "env": VARIABLE } })
            .to_string(),
    )?;
    let dash = Dash::start(&[&desk.threading.0, &away.0], true).await?;

    let (status, shown) = dash.get(&format!("/stols/0/records/{bad}")).await?;
    assert_eq!(status, 200, "{shown}");
    let served: Value = reqwest::Client::new()
        .get(format!("{}/records/{bad}", desk.running.base_url()))
        .bearer_auth(SECRET)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(shown, served, "as the stol serves it");
    assert_eq!(shown["state"], "rejected");
    let log = shown["log"].as_array().ok_or("no log")?;
    assert_eq!(log.len(), 2, "{shown}");
    assert_eq!(log[0]["to"], "posted");
    assert!(log[0].get("from").is_none());
    assert_eq!(log[1]["from"], "posted");
    assert_eq!(log[1]["to"], "rejected");
    assert_eq!(log[1]["command"], "check");
    assert_eq!(log[1]["exit"], 1);
    assert_eq!(log[1]["stderr"], "title: missing");
    assert_ne!(log[0]["reason"], log[1]["reason"]);

    let (status, said) = dash.get("/stols/0/records/nothing").await?;
    assert_eq!(status, 404);
    assert!(
        said["error"]
            .as_str()
            .is_some_and(|error| error.contains("nothing"))
    );
    // `..` as the ID, sent as it is, as no client sends it.
    let mut stream = tokio::net::TcpStream::connect(dash.url.trim_start_matches("http://")).await?;
    stream
        .write_all(
            b"GET /stols/0/records/%2E%2E HTTP/1.1\r\nhost: dash\r\nconnection: close\r\n\r\n",
        )
        .await?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await?;
    assert!(answer.starts_with("HTTP/1.1 404"), "{answer}");
    assert!(answer.contains("no record is held under .."), "{answer}");
    let (status, said) = dash.get(&format!("/stols/2/records/{bad}")).await?;
    assert_eq!(status, 404);
    assert_eq!(said["error"], "dash watches no stol 2");
    let (status, said) = dash.get(&format!("/stols/1/records/{bad}")).await?;
    assert_eq!(status, 502);
    assert!(
        said["error"]
            .as_str()
            .is_some_and(|error| error.contains("refused")),
        "{said}"
    );
    dash.stop().await?;
    desk.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5, item 24.13. With the token's variable not set,
/// a log is not asked for, and the dashboard says why, 502; nor are any
/// records said to be waiting, as `held` says why.
#[tokio::test]
async fn no_log_without_the_token() -> TestResult {
    let desk = stol("untold").await?;
    let id = post(&desk.running, &json!({ "title": "t" })).await?;
    let dash = Dash::start(&[&desk.threading.0], false).await?;
    let (status, said) = dash.get(&format!("/stols/0/records/{id}")).await?;
    assert_eq!(status, 502);
    assert!(
        said["error"]
            .as_str()
            .is_some_and(|error| error.contains(VARIABLE)),
        "{said}"
    );
    let (_, stols) = dash.get("/stols").await?;
    assert_eq!(stols[0]["waiting"], json!([]));
    dash.stop().await?;
    desk.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5, item 24.13. A stol whose `GET /records/{id}`
/// answers what is not JSON is said to, 502, with the status it answered.
#[tokio::test]
async fn a_log_that_is_not_json_is_said() -> TestResult {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let app = axum::Router::new().route(
        "/records/{id}",
        axum::routing::get(|| async { "not a record" }),
    );
    let serving = tokio::spawn(async move { axum::serve(listener, app).await });
    let threading = Scratch::holding(
        "odd-threading.json",
        &json!({ "weave": "odd.json", "port": port }).to_string(),
    )?;
    let dash = Dash::start(&[&threading.0], false).await?;
    let (status, said) = dash.get("/stols/0/records/1").await?;
    assert_eq!(status, 502);
    assert_eq!(
        said["error"],
        "GET /records/1 answered 200 OK with what is not JSON"
    );
    dash.stop().await?;
    serving.abort();
    Ok(())
}
