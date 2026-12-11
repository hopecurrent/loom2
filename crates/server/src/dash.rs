//! `loom dash <threading>…`: one page, on `127.0.0.1`, that shows each loom
//! its threadings name (decision 0026, point 5; item 24.12).
//!
//! From each threading the dashboard learns the loom's address (`listen`
//! and `port`, as a host settles them), the variable its token is read
//! from, and its draft's file. It serves two things:
//!
//! - `GET /` — the page, built into the binary. It loads nothing from the
//!   network: it asks `GET /looms` of the dashboard every
//!   [`EVERY_SECONDS`] seconds and draws what comes back.
//! - `GET /looms` — what each loom says now, one object a loom, in the
//!   order the threadings were given ([`Seen`]).
//!
//! For each loom the dashboard asks `GET /health` and `GET /held`, with
//! the loom's token, and nothing else: it changes nothing on any loom, and
//! no token reaches the page. A loom that does not answer is shown as
//! down, and the others are shown as ever. The drawing is the engine's
//! ([`Drawing`]), of the draft's file on this machine, with the number of
//! records held in each state as a line of its own under the state's
//! command (decision 0028); it is laid out as SVG inside the binary, as
//! `loom graph --format svg` lays it out.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::response::{Html, Json};
use axum::routing::get;
use loom_engine::define::Definition;
use loom_engine::graph::Drawing;
use loom_engine::serve::sha256;
use loom_server::host::{self, DEFAULT_LISTEN, DEFAULT_PORT};
use serde::Serialize;
use serde_json::Value;

/// The port the dashboard serves on when it is told none: the one after a
/// loom's own, so the two can run side by side as each is told nothing.
pub(crate) const DASH_PORT: u16 = 3001;

/// How often the page asks again, in seconds.
pub(crate) const EVERY_SECONDS: u64 = 3;

/// How long a loom is waited for before it is shown as down.
const PATIENCE: Duration = Duration::from_secs(2);

/// The page, built into the binary. `{{EVERY}}` is how often it asks
/// again, in milliseconds.
const PAGE: &str = include_str!("dash/page.html");

/// One loom the dashboard watches, as its threading says.
#[derive(Debug, Clone)]
struct Watched {
    /// The threading's path, as it was given.
    threading: String,
    /// The loom's address: `http://`, its host and its port.
    base: String,
    /// The token's variable, when the threading names one.
    named: Option<String>,
    /// The token: `None` for a loom with none, the reason when the variable
    /// the threading names is not set.
    token: Result<Option<String>, String>,
    /// The draft's file on this machine, read from where `dash` runs, as a
    /// host reads it.
    draft: PathBuf,
}

/// What the dashboard and every request it serves share.
#[derive(Debug)]
struct Dash {
    looms: Vec<Watched>,
    client: reqwest::Client,
}

/// What `GET /looms` says of one loom.
#[derive(Debug, Serialize)]
struct Seen {
    /// The threading's path.
    threading: String,
    /// The loom's address.
    address: String,
    /// The variable its token is read from, if any. Never the token.
    token: Option<String>,
    /// What `GET /health` says: `up` true with what it runs, or `up` false
    /// and why.
    health: Value,
    /// The draft's file on this machine: its `path`, its `sha256`, and
    /// `same`, whether the loom says it runs those bytes; or `error`.
    draft: Value,
    /// What `GET /held` says, counted: `states`, each state's count,
    /// `total`; or `error`.
    held: Value,
    /// The draft drawn as SVG with the counts in it: `svg`, or the
    /// `faults` it was not drawn for.
    drawing: Value,
}

/// `loom dash <threading>… [--port N]`: learn each loom from its
/// threading, serve the page on `127.0.0.1:<port>`, and stop when the
/// process is told to. A threading that cannot be read, or names no
/// draft, refuses the start, with the reason on stderr, and exits 1.
pub(crate) fn serve(threadings: &[PathBuf], port: u16) -> ExitCode {
    let lookup = |name: &str| std::env::var(name).ok();
    let looms: Result<Vec<Watched>, String> = threadings
        .iter()
        .map(|threading| watched(threading, lookup))
        .collect();
    match looms.and_then(|looms| listen(looms, port)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loom: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Serve the dashboard for `looms` on `127.0.0.1:<port>` until the process
/// is told to stop.
#[tokio::main]
async fn listen(looms: Vec<Watched>, port: u16) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(PATIENCE)
        .build()
        // Uncovered: a client with a time limit and rustls is always built.
        .map_err(|error| error.to_string())?;
    for loom in &looms {
        println!("dash: {} is at {}", loom.threading, loom.base);
    }
    let dash = Arc::new(Dash { looms, client });
    let app = Router::new()
        .route("/", get(page))
        .route("/looms", get(looms_now))
        .with_state(dash);
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .map_err(|error| format!("dash cannot listen on 127.0.0.1:{port}: {error}"))?;
    let bound = listener
        .local_addr()
        // Uncovered: a listener just bound has an address.
        .map_err(|error| error.to_string())?;
    println!("dash listening on http://{bound}");
    axum::serve(listener, app)
        .with_graceful_shutdown(super::told_to_stop())
        .await
        // Uncovered: axum 0.8 returns no error from serving.
        .map_err(|error| error.to_string())
}

/// The loom the threading at `path` says, its token read by `lookup`.
fn watched(path: &Path, lookup: impl Fn(&str) -> Option<String>) -> Result<Watched, String> {
    let document = host::read(path).map_err(|error| error.to_string())?;
    let Some(draft) = document.loom else {
        return Err(format!(
            "{}: the threading names no draft (\"loom\")",
            path.display()
        ));
    };
    let listen = document
        .listen
        .unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    let port = document.port.unwrap_or(DEFAULT_PORT);
    let named = document.token.as_ref().map(|named| named.env.clone());
    let token = document
        .token
        .map(|named| named.value(&lookup, "the token"))
        .transpose();
    Ok(Watched {
        threading: path.display().to_string(),
        base: base_url(&listen, port),
        named,
        token,
        draft: PathBuf::from(draft),
    })
}

/// The address a loom listening on `listen` and `port` is asked at: one
/// that listens on every interface is asked on loopback.
fn base_url(listen: &str, port: u16) -> String {
    let host = match listen {
        "0.0.0.0" => "127.0.0.1".to_string(),
        "::" | "[::]" => "[::1]".to_string(),
        other if other.contains(':') && !other.starts_with('[') => format!("[{other}]"),
        other => other.to_string(),
    };
    format!("http://{host}:{port}")
}

/// `GET /`: the page, told how often to ask again.
async fn page() -> Html<String> {
    Html(PAGE.replace("{{EVERY}}", &(EVERY_SECONDS * 1000).to_string()))
}

/// `GET /looms`: each loom as it is now, all asked at once, in the order
/// the threadings were given.
async fn looms_now(State(dash): State<Arc<Dash>>) -> Json<Vec<Seen>> {
    let asking: Vec<_> = dash
        .looms
        .iter()
        .map(|loom| {
            let (client, loom) = (dash.client.clone(), loom.clone());
            tokio::spawn(async move { see(&client, &loom).await })
        })
        .collect();
    let mut seen = Vec::with_capacity(asking.len());
    for asked in asking {
        // Uncovered when none fails: `see` does not panic, and a task that
        // did would be left out rather than fail the page.
        if let Ok(one) = asked.await {
            seen.push(one);
        }
    }
    Json(seen)
}

/// One loom as it is now: its health, its draft here, what it holds, and
/// the drawing with the counts in it.
async fn see(client: &reqwest::Client, loom: &Watched) -> Seen {
    let (health, held) = tokio::join!(health(client, loom), held(client, loom));
    let text = std::fs::read(&loom.draft);
    let draft = match &text {
        Ok(bytes) => {
            let here = sha256(bytes);
            let same = health
                .get("sha256")
                .and_then(Value::as_str)
                .map(|there| there == here);
            serde_json::json!({
                "path": loom.draft.display().to_string(),
                "sha256": here,
                "same": same,
            })
        }
        Err(error) => serde_json::json!({
            "path": loom.draft.display().to_string(),
            "error": error.to_string(),
        }),
    };
    let drawing = match &text {
        Ok(bytes) => drawn(bytes, held.get("states")),
        Err(error) => serde_json::json!({ "faults": [error.to_string()] }),
    };
    Seen {
        threading: loom.threading.clone(),
        address: loom.base.clone(),
        token: loom.named.clone(),
        health,
        draft,
        held,
        drawing,
    }
}

/// What the loom's `GET /health` says: `up` and what it runs, or `up`
/// false and why. Asked without the token, as a host serves it.
async fn health(client: &reqwest::Client, loom: &Watched) -> Value {
    let down = |reason: String| serde_json::json!({ "up": false, "reason": reason });
    let reply = match client.get(format!("{}/health", loom.base)).send().await {
        Ok(reply) => reply,
        Err(error) => return down(said(&error)),
    };
    let status = reply.status();
    if !status.is_success() {
        return down(format!("GET /health answered {status}"));
    }
    let Ok(body) = reply.json::<Value>().await else {
        return down("GET /health answered with what is not JSON".to_string());
    };
    if body.get("status").and_then(Value::as_str) != Some("pass") {
        return down(format!("GET /health says {body}"));
    }
    let draft = body.get("draft");
    serde_json::json!({
        "up": true,
        "release": body.get("releaseId"),
        "version": body.get("version"),
        "name": draft.and_then(|draft| draft.get("name")),
        "sha256": draft.and_then(|draft| draft.get("sha256")),
    })
}

/// What the loom's `GET /held` says, counted by state: `states` and
/// `total`, or `error`. Asked with the token, when the loom has one.
async fn held(client: &reqwest::Client, loom: &Watched) -> Value {
    let failed = |error: String| serde_json::json!({ "error": error });
    let token = match &loom.token {
        Ok(token) => token,
        Err(reason) => return failed(reason.clone()),
    };
    let mut request = client.get(format!("{}/held", loom.base));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let reply = match request.send().await {
        Ok(reply) => reply,
        Err(error) => return failed(said(&error)),
    };
    let status = reply.status();
    if !status.is_success() {
        return failed(format!("GET /held answered {status}"));
    }
    let Ok(records) = reply.json::<Vec<Value>>().await else {
        return failed("GET /held answered with what is not a list".to_string());
    };
    let mut states: BTreeMap<String, usize> = BTreeMap::new();
    for record in &records {
        let state = record.get("state").and_then(Value::as_str).unwrap_or("");
        *states.entry(state.to_string()).or_default() += 1;
    }
    serde_json::json!({ "states": states, "total": records.len() })
}

/// `error` with each error under it, as `a: b: c`: reqwest's own says
/// only that a request was not sent, and the one under it why.
fn said(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut under = error.source();
    while let Some(error) = under {
        text.push_str(": ");
        text.push_str(&error.to_string());
        under = error.source();
    }
    text
}

/// The draft whose bytes are `bytes` drawn as SVG, each state with the
/// number `states` counts held in it on a line under its command; with no
/// count when `states` is `None`. A draft with faults is not drawn: its
/// faults are said instead.
fn drawn(bytes: &[u8], states: Option<&Value>) -> Value {
    let text = String::from_utf8_lossy(bytes);
    let drawing = Definition::from_json(&text)
        .map_err(|error| vec![error.to_string()])
        .and_then(|definition| {
            Drawing::of(&definition)
                .map_err(|faults| faults.iter().map(ToString::to_string).collect())
        });
    let mut drawing = match drawing {
        Ok(drawing) => drawing,
        Err(faults) => return serde_json::json!({ "faults": faults }),
    };
    if let Some(states) = states {
        for state in &mut drawing.states {
            let count = states.get(&state.name).and_then(Value::as_u64).unwrap_or(0);
            let line = format!("{count} held");
            state.command = Some(match state.command.take() {
                Some(command) => format!("{command}\n{line}"),
                None => line,
            });
        }
    }
    match super::svg(&drawing.dot()) {
        Ok(svg) => serde_json::json!({ "svg": svg }),
        // Uncovered: the engine writes only DOT that `layout-rs` parses.
        Err(fault) => serde_json::json!({ "faults": [fault] }),
    }
}

#[cfg(test)]
#[path = "dash/tests.rs"]
mod tests;
