//! Decision 0026, point 5, item 24.12: `stol dash <threading>… [--port N]`
//! serves one page on `127.0.0.1` that shows each stol's health and what
//! it holds. Run as a user runs it, as a process, beside stols started
//! here; no spec id names the dashboard yet, so each test names the
//! decision.

use std::error::Error;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Request, State};
use axum::routing::get;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::{Value, json};
use stol_host::serve::sha256;
use stol_server::stol::RunningStol;
use stol_server::threading::{self, Threading};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A weave whose records wait an hour at the start: what a test posts is
/// still where it was put when the dashboard asks.
const DESK: &str = r#"{
  "weavecode": 0.1,
  "start": "new",
  "state": {
    "new": { "move": [{ "after": "1h", "go": "done" }] },
    "done": {}
  }
}
"#;

/// The token the guarded stols here are started with, and its variable.
const SECRET: &str = "dash-s3cret-token";
const VARIABLE: &str = "DASH_TEST_TOKEN";

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("stol-dash-{}-{name}", std::process::id()));
        std::fs::write(&path, text)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A stol started here from the weave `name`, with the token when
/// `guarded`, and the threading that says where it is.
struct Stol {
    running: RunningStol,
    weave: Scratch,
    threading: Scratch,
}

async fn stol(name: &str, guarded: bool) -> Result<Stol, Box<dyn Error + Send + Sync>> {
    let weave = Scratch::holding(&format!("{name}.json"), DESK)?;
    let mut document = json!({ "weave": weave.0, "port": 0 });
    if guarded {
        document["token"] = json!({ "env": VARIABLE });
    }
    let host = threading::settle_with(Threading::from_json(&document.to_string())?, |_| {
        Some(SECRET.to_string())
    })?;
    let running = host.start().await?;
    document["port"] = json!(running.bound().port());
    let threading = Scratch::holding(&format!("{name}-threading.json"), &document.to_string())?;
    Ok(Stol {
        running,
        weave,
        threading,
    })
}

/// `stol dash`, running, and the address it serves on.
struct Dash {
    process: Child,
    url: String,
    said: Vec<String>,
}

impl Dash {
    /// `stol dash` started with `threadings` on a port the system picks,
    /// with the token's variable set when `token` is.
    async fn start(
        threadings: &[&PathBuf],
        token: bool,
    ) -> Result<Self, Box<dyn Error + Send + Sync>> {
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
        let mut said = Vec::new();
        let url = loop {
            let line = lines.next_line().await?.ok_or("dash never listened")?;
            if let Some(url) = line.strip_prefix("dash listening on ") {
                break url.to_string();
            }
            said.push(line);
        };
        Ok(Self { process, url, said })
    }

    /// `GET <path>` of the dashboard: its status and its body.
    async fn get(&self, path: &str) -> Result<(u16, String), Box<dyn Error + Send + Sync>> {
        let reply = reqwest::get(format!("{}{path}", self.url)).await?;
        Ok((reply.status().as_u16(), reply.text().await?))
    }

    /// What `GET /stols` says.
    async fn stols(&self) -> Result<Vec<Value>, Box<dyn Error + Send + Sync>> {
        let (status, body) = self.get("/stols").await?;
        assert_eq!(status, 200, "{body}");
        Ok(serde_json::from_str(&body)?)
    }

    /// Stop the dashboard as a process is stopped, and say that it exited
    /// with success.
    async fn stop(mut self) -> TestResult {
        let id = self.process.id().ok_or("dash has no ID")?;
        kill(Pid::from_raw(i32::try_from(id)?), Signal::SIGTERM)?;
        let status = self.process.wait().await?;
        assert!(status.success(), "{status}");
        Ok(())
    }
}

/// Post `record` to `stol`, at its start or in `state`, with the token.
async fn post(stol: &RunningStol, state: Option<&str>, record: &Value) -> TestResult {
    let query = state
        .map(|state| format!("?state={state}"))
        .unwrap_or_default();
    let reply = reqwest::Client::new()
        .post(format!("{}/records{query}", stol.base_url()))
        .bearer_auth(SECRET)
        .json(record)
        .send()
        .await?;
    assert_eq!(reply.status().as_u16(), 201);
    Ok(())
}

/// A port nothing listens on: one the system handed out and took back.
async fn closed_port() -> std::io::Result<u16> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    listener.local_addr().map(|address| address.port())
}

/// Decision 0026, point 5. `stol dash` serves one page, on `127.0.0.1`
/// and nowhere else, built into the binary: it loads nothing from the
/// network, asks the dashboard's own `stols` and asks again every three
/// seconds. It says where it serves and where each stol is.
#[tokio::test]
async fn dash_serves_one_page_on_loopback_that_asks_again() -> TestResult {
    let desk = stol("page", false).await?;
    let dash = Dash::start(&[&desk.threading.0], false).await?;
    assert!(dash.url.starts_with("http://127.0.0.1:"), "{}", dash.url);
    assert!(
        dash.said.contains(&format!(
            "dash: {} is at {}",
            desk.threading.0.display(),
            desk.running.base_url()
        )),
        "{:?}",
        dash.said
    );

    let reply = reqwest::get(format!("{}/", dash.url)).await?;
    assert_eq!(reply.status().as_u16(), 200);
    let kind = reply.headers().get("content-type").cloned();
    assert!(kind.is_some_and(|kind| {
        kind.to_str()
            .is_ok_and(|kind| kind.starts_with("text/html"))
    }));
    let page = reply.text().await?;
    assert!(page.starts_with("<!DOCTYPE html>"));
    assert!(
        page.contains("fetch(\"stols\""),
        "the page asks the dashboard"
    );
    assert!(page.contains("const EVERY = 3000;"), "every three seconds");
    assert!(page.contains("setInterval(ask, EVERY)"));
    for network in [
        "http://",
        "https://",
        "src=\"//",
        "<link",
        "@import",
        "<script src",
    ] {
        assert!(!page.contains(network), "the page loads {network}");
    }

    let (status, _) = dash.get("/nothing").await?;
    assert_eq!(status, 404);
    // Decision 0033: `/looms`, the name `/stols` had, is not served, and
    // the reply says the path to ask.
    for old in ["/looms", "/looms/0/records/1"] {
        let (status, said) = dash.get(old).await?;
        assert_eq!(status, 404, "{old}");
        assert_eq!(
            said, r#"{"error":"/looms is not served: ask /stols"}"#,
            "{old}"
        );
    }
    dash.stop().await?;
    desk.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5. For each stol, in the order the threadings
/// were given, the page is told its health from `GET /health` (up, the
/// release, the weave's name and SHA-256), whether that SHA-256 is the
/// weave file's here, and the number of records `GET /records` says are in
/// each state, drawn in the weave as SVG.
#[tokio::test]
async fn dash_shows_health_and_what_each_stol_holds() -> TestResult {
    let first = stol("held-first", true).await?;
    let second = stol("held-second", true).await?;
    post(&first.running, None, &json!({ "n": 1 })).await?;
    post(&first.running, None, &json!({ "n": 2 })).await?;
    post(&first.running, Some("done"), &json!({ "n": 3 })).await?;
    let dash = Dash::start(&[&first.threading.0, &second.threading.0], true).await?;

    let stols = dash.stols().await?;
    assert_eq!(stols.len(), 2);
    let seen = &stols[0];
    assert_eq!(
        seen["threading"],
        json!(first.threading.0.display().to_string())
    );
    assert_eq!(seen["address"], json!(first.running.base_url()));
    assert_eq!(seen["token"], json!(VARIABLE));
    let here = sha256(DESK.as_bytes());
    assert_eq!(
        seen["health"],
        json!({
            "up": true,
            "release": stol_host::serve::release_id(),
            "version": seen["health"]["version"],
            "name": threading::name_of(&first.weave.0),
            "sha256": here,
        })
    );
    assert_eq!(
        seen["weave"],
        json!({ "path": first.weave.0.display().to_string(), "sha256": here, "same": true })
    );
    assert_eq!(
        seen["held"],
        json!({ "states": { "new": 2, "done": 1 }, "total": 3 })
    );
    let svg = seen["drawing"]["svg"].as_str().ok_or("no drawing")?;
    assert!(svg.contains("<svg"));
    for line in ["new", "done", "2 held", "1 held", "after 1h"] {
        assert!(svg.contains(line), "{line} is not drawn");
    }

    assert_eq!(
        stols[1]["threading"],
        json!(second.threading.0.display().to_string())
    );
    assert_eq!(stols[1]["held"], json!({ "states": {}, "total": 0 }));
    let svg = stols[1]["drawing"]["svg"].as_str().ok_or("no drawing")?;
    assert!(svg.contains("0 held"));

    dash.stop().await?;
    first.running.shutdown().await;
    second.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5. The page asks again, and what it is told is
/// what the stol holds now: a record posted between two asks is counted
/// in the second.
#[tokio::test]
async fn dash_says_what_a_stol_holds_now() -> TestResult {
    let desk = stol("again", false).await?;
    let dash = Dash::start(&[&desk.threading.0], false).await?;
    assert_eq!(dash.stols().await?[0]["held"]["total"], json!(0));
    post(&desk.running, None, &json!({})).await?;
    let stols = dash.stols().await?;
    assert_eq!(
        stols[0]["held"],
        json!({ "states": { "new": 1 }, "total": 1 })
    );
    dash.stop().await?;
    desk.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5: "did I deploy what I thought". A weave file
/// here that is not what the stol runs is said: its SHA-256 is not the
/// one the stol says, and `same` is false. One that cannot be read is
/// said too, and not drawn.
#[tokio::test]
async fn dash_says_when_the_weave_here_is_not_what_runs() -> TestResult {
    let desk = stol("changed", false).await?;
    let dash = Dash::start(&[&desk.threading.0], false).await?;
    let changed = DESK.replace("\"1h\"", "\"2h\"");
    std::fs::write(&desk.weave.0, &changed)?;
    let seen = &dash.stols().await?[0];
    assert_eq!(seen["health"]["sha256"], json!(sha256(DESK.as_bytes())));
    assert_eq!(seen["weave"]["sha256"], json!(sha256(changed.as_bytes())));
    assert_eq!(seen["weave"]["same"], json!(false));
    let svg = seen["drawing"]["svg"].as_str().ok_or("no drawing")?;
    assert!(svg.contains("after 2h"), "the weave here is drawn");

    std::fs::write(
        &desk.weave.0,
        "{ \"weavecode\": 0.1, \"start\": \"nowhere\", \"state\": {} }",
    )?;
    let seen = &dash.stols().await?[0];
    assert!(seen["drawing"].get("svg").is_none());
    assert!(
        !seen["drawing"]["faults"]
            .as_array()
            .ok_or("no faults")?
            .is_empty()
    );

    std::fs::remove_file(&desk.weave.0)?;
    let seen = &dash.stols().await?[0];
    assert!(seen["weave"]["error"].is_string(), "{seen}");
    assert!(seen["drawing"]["faults"].is_array());
    assert_eq!(seen["health"]["up"], json!(true));

    dash.stop().await?;
    desk.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5, item 25.5a (`STOL-host`): run from another
/// folder, `dash` finds the weave a threading names beside the threading,
/// as the host does, and says the stol runs what is here.
#[tokio::test]
async fn dash_finds_the_weave_beside_the_threading() -> TestResult {
    let desk = stol("beside", false).await?;
    let name = desk
        .weave
        .0
        .file_name()
        .ok_or("the weave has no name")?
        .to_string_lossy();
    let document = json!({ "weave": name, "port": desk.running.bound().port() });
    let threading = Scratch::holding("beside-relative.json", &document.to_string())?;
    assert_ne!(std::env::current_dir()?, std::env::temp_dir());

    let dash = Dash::start(&[&threading.0], false).await?;
    let seen = &dash.stols().await?[0];
    assert_eq!(seen["weave"]["path"], json!(desk.weave.0), "{seen}");
    assert_eq!(seen["weave"]["same"], json!(true), "{seen}");

    dash.stop().await?;
    desk.running.shutdown().await;
    Ok(())
}

/// Decision 0026, point 5. A stol that does not answer is shown as down,
/// with why, and its weave is still drawn, with no counts; the page does
/// not fail, and the stol that answers beside it is shown as ever.
#[tokio::test]
async fn a_stol_that_does_not_answer_is_shown_down() -> TestResult {
    let up = stol("up", false).await?;
    let weave = Scratch::holding("gone.json", DESK)?;
    let gone = json!({ "weave": weave.0, "port": closed_port().await? });
    let gone = Scratch::holding("gone-threading.json", &gone.to_string())?;
    let dash = Dash::start(&[&gone.0, &up.threading.0], false).await?;

    let stols = dash.stols().await?;
    assert_eq!(stols[0]["health"]["up"], json!(false));
    assert!(stols[0]["health"]["reason"].is_string());
    assert!(stols[0]["held"]["error"].is_string());
    assert_eq!(stols[0]["weave"]["same"], Value::Null);
    let svg = stols[0]["drawing"]["svg"].as_str().ok_or("no drawing")?;
    assert!(!svg.contains(" held"));
    assert_eq!(stols[1]["health"]["up"], json!(true));

    dash.stop().await?;
    up.running.shutdown().await;
    Ok(())
}

/// What a stol made up here was asked: each request's method, path and
/// `Authorization`.
type Asked = Arc<Mutex<Vec<(String, String, Option<String>)>>>;

/// A stol made up here that answers `/health` with `health` and `/records`
/// with `held`, and writes down what it is asked. Its address.
async fn made_up(health: (u16, String), held: (u16, String), asked: Asked) -> std::io::Result<u16> {
    let answer = |reply: (u16, String)| {
        move |State(asked): State<Asked>, request: Request| async move {
            let authorization = request
                .headers()
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            if let Ok(mut asked) = asked.lock() {
                asked.push((
                    request.method().to_string(),
                    request.uri().path().to_string(),
                    authorization,
                ));
            }
            (
                axum::http::StatusCode::from_u16(reply.0).unwrap_or_default(),
                reply.1,
            )
        }
    };
    let app = Router::new()
        .route("/health", get(answer(health)))
        .route("/records", get(answer(held)))
        .with_state(asked);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok(port)
}

/// Decision 0026, point 5. The dashboard asks each stol `GET /health`
/// without the token and `GET /records` with it, and nothing else: it changes
/// nothing on any stol. The token reaches neither the page nor what the
/// page is told; only its variable's name does.
#[tokio::test]
async fn dash_asks_only_and_keeps_the_token_from_the_page() -> TestResult {
    let asked = Asked::default();
    let health =
        json!({ "status": "pass", "releaseId": "r1", "version": 0.1, "weave": { "name": "desk" } });
    let held = json!([{ "id": "a", "state": "new", "since": 0, "record": {} }]);
    let port = made_up(
        (200, health.to_string()),
        (200, held.to_string()),
        asked.clone(),
    )
    .await?;
    let weave = Scratch::holding("asked.json", DESK)?;
    let threading = json!({ "weave": weave.0, "port": port, "listen": "0.0.0.0", "token": { "env": VARIABLE } });
    let threading = Scratch::holding("asked-threading.json", &threading.to_string())?;
    let dash = Dash::start(&[&threading.0], true).await?;

    let (_, page) = dash.get("/").await?;
    let (_, told) = dash.get("/stols").await?;
    assert!(!page.contains(SECRET) && !told.contains(SECRET));
    let stols: Vec<Value> = serde_json::from_str(&told)?;
    assert_eq!(stols[0]["token"], json!(VARIABLE));
    assert_eq!(
        stols[0]["address"],
        json!(format!("http://127.0.0.1:{port}"))
    );
    assert_eq!(stols[0]["health"]["name"], json!("desk"));
    assert_eq!(
        stols[0]["weave"]["same"],
        Value::Null,
        "the stol said no SHA-256"
    );
    assert_eq!(stols[0]["held"]["states"], json!({ "new": 1 }));

    let asked = asked.lock().map_err(|_| "poisoned")?.clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    for (method, path, authorization) in &asked {
        assert_eq!(method, "GET");
        let expected = (path == "/records").then(|| format!("Bearer {SECRET}"));
        assert_eq!(authorization, &expected, "{path}");
    }
    dash.stop().await?;
    Ok(())
}

/// Decision 0026, point 5. A stol whose answers are not a stol's is
/// shown as down, or its holdings as not read, with why: a health that is
/// not 200, not JSON, or not `pass`; a held that is refused or not a
/// list. A token whose variable is not set is said, and `/records` is not
/// asked without it.
#[tokio::test]
async fn answers_that_are_not_a_stols_are_said() -> TestResult {
    let weave = Scratch::holding("odd.json", DESK)?;
    let answers = [
        ((503, String::new()), (401, String::new()), "503", "401"),
        (
            (200, "not json".to_string()),
            (200, "{}".to_string()),
            "not JSON",
            "not a list",
        ),
        (
            (200, json!({ "status": "fail" }).to_string()),
            (200, "[]".to_string()),
            "fail",
            "",
        ),
    ];
    let mut threadings = Vec::new();
    let mut expected = Vec::new();
    for (at, (health, held, down, unread)) in answers.into_iter().enumerate() {
        let port = made_up(health, held, Asked::default()).await?;
        let threading = json!({ "weave": weave.0, "port": port });
        threadings.push(Scratch::holding(
            &format!("odd-{at}.json"),
            &threading.to_string(),
        )?);
        expected.push((down, unread));
    }
    let port = made_up(
        (200, "{}".to_string()),
        (200, "[]".to_string()),
        Asked::default(),
    )
    .await?;
    let guarded = json!({ "weave": weave.0, "port": port, "token": { "env": VARIABLE } });
    threadings.push(Scratch::holding("odd-guarded.json", &guarded.to_string())?);
    let paths: Vec<&PathBuf> = threadings.iter().map(|scratch| &scratch.0).collect();
    let dash = Dash::start(&paths, false).await?;

    let stols = dash.stols().await?;
    for (seen, (down, unread)) in stols.iter().zip(&expected) {
        assert_eq!(seen["health"]["up"], json!(false), "{seen}");
        let reason = seen["health"]["reason"].as_str().ok_or("no reason")?;
        assert!(reason.contains(down), "{reason}");
        if unread.is_empty() {
            assert_eq!(seen["held"]["total"], json!(0));
        } else {
            let error = seen["held"]["error"].as_str().ok_or("no error")?;
            assert!(error.contains(unread), "{error}");
        }
    }
    let error = stols[3]["held"]["error"].as_str().ok_or("no error")?;
    assert!(error.contains(VARIABLE), "{error}");
    dash.stop().await?;
    Ok(())
}

/// Decision 0026, point 5. A threading that cannot be read, or that
/// names no weave, refuses the start: `stol dash` exits 1 and says why.
/// One with no threading is refused by the command line.
#[tokio::test]
async fn a_threading_that_cannot_be_read_refuses_the_start() -> TestResult {
    let missing =
        std::env::temp_dir().join(format!("stol-dash-{}-missing.json", std::process::id()));
    let nameless = Scratch::holding("nameless.json", "{ \"port\": 3000 }")?;
    for threading in [&missing, &nameless.0] {
        let output = Command::new(env!("CARGO_BIN_EXE_stol"))
            .arg("dash")
            .arg(threading)
            .output()
            .await?;
        assert_eq!(output.status.code(), Some(1));
        let said = String::from_utf8(output.stderr)?;
        assert!(said.contains(&threading.display().to_string()), "{said}");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("dash")
        .output()
        .await?;
    assert_eq!(output.status.code(), Some(2));
    Ok(())
}

/// Decision 0026, point 5. A port the dashboard cannot listen on refuses
/// the start, and says so.
#[tokio::test]
async fn a_port_in_use_refuses_the_start() -> TestResult {
    let taken = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = taken.local_addr()?.port();
    let weave = Scratch::holding("taken.json", DESK)?;
    let threading = Scratch::holding(
        "taken-threading.json",
        &json!({ "weave": weave.0 }).to_string(),
    )?;
    let output = Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("dash")
        .arg(&threading.0)
        .args(["--port", &port.to_string()])
        .output()
        .await?;
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8(output.stderr)?;
    assert!(said.contains("cannot listen on 127.0.0.1"), "{said}");
    Ok(())
}

/// Decision 0032, with decision 0026, point 5. A threading and a weave
/// that each say `"$schema"` are read by `dash` as by the host: the stol
/// is shown, its weave drawn and the same as the one that runs.
#[tokio::test]
async fn dash_reads_a_threading_and_a_weave_that_say_their_schema() -> TestResult {
    let text = DESK.replacen(
        '{',
        "{\n  \"$schema\": \"https://example.com/weavecode.schema.json\",",
        1,
    );
    let weave = Scratch::holding("schema.json", &text)?;
    let mut document = json!({
        "$schema": "https://example.com/threading.schema.json",
        "weave": weave.0,
        "port": 0,
    });
    let running = threading::settle(Threading::from_json(&document.to_string())?)?
        .start()
        .await?;
    document["port"] = json!(running.bound().port());
    let threading = Scratch::holding("schema-threading.json", &document.to_string())?;

    let dash = Dash::start(&[&threading.0], false).await?;
    let seen = &dash.stols().await?[0];
    assert_eq!(seen["health"]["up"], json!(true), "{seen}");
    assert_eq!(seen["weave"]["sha256"], json!(sha256(text.as_bytes())));
    assert_eq!(seen["weave"]["same"], json!(true), "{seen}");
    assert!(
        seen["drawing"]["svg"]
            .as_str()
            .is_some_and(|svg| svg.contains("after 1h")),
        "{seen}"
    );

    dash.stop().await?;
    running.shutdown().await;
    Ok(())
}
