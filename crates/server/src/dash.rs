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
//!   order the threadings were given ([`Seen`]), the records that have
//!   waited longest in their state among it (item 24.13).
//! - `GET /looms/{n}/records/{id}` — the record held under `id` by the
//!   `n`th loom, counted from 0, with its log, as that loom's
//!   `GET /records/{id}` serves it (decision 0025, point 7; item 24.13).
//!
//! For each loom the dashboard asks `GET /health` and `GET /held`, with
//! the loom's token, and, when a record's log is asked for,
//! `GET /records/{id}`; nothing else: it changes nothing on any loom, and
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
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{Path as Asked, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::get;
use loom_engine::define::Definition;
use loom_engine::event::rfc3339;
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

/// How many of a loom's records, those waiting longest, are shown.
pub(crate) const LONGEST: usize = 5;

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
    /// The draft's file on this machine, found beside the threading as a
    /// host finds it ([`host::beside`]).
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
    /// The [`LONGEST`] records that have been in their state longest, the
    /// longest first: empty when `held` is an error.
    waiting: Vec<Waiting>,
    /// The draft drawn as SVG with the counts in it: `svg`, or the
    /// `faults` it was not drawn for.
    drawing: Value,
}

/// One record of those waiting longest, as `GET /looms` says it.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct Waiting {
    /// The ID the record is held under.
    id: String,
    /// The state it is in.
    state: String,
    /// Since when, as the loom says it.
    since: String,
    /// How long it has been in the state, in milliseconds, by this
    /// machine's clock; none when `since` cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    waited_ms: Option<u64>,
    /// When the state's `after` way out opens for it, written as `since`
    /// is: the soonest, when the state has more than one; none when it has
    /// none, in the draft here.
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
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
        .route("/looms/{n}/records/{id}", get(record_log))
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
    let (health, records) = tokio::join!(health(client, loom), held(client, loom));
    let text = std::fs::read(&loom.draft);
    let held = match &records {
        Ok(records) => counted(records),
        Err(error) => serde_json::json!({ "error": error }),
    };
    let waiting = match (&records, &text) {
        (Ok(records), Ok(bytes)) => longest(records, &afters(bytes), now_ms()),
        (Ok(records), Err(_)) => longest(records, &BTreeMap::new(), now_ms()),
        (Err(_), _) => Vec::new(),
    };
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
        waiting,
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

/// What the loom's `GET /held` says: each record held, or why not.
/// Asked with the token, when the loom has one.
async fn held(client: &reqwest::Client, loom: &Watched) -> Result<Vec<Value>, String> {
    let token = loom.token.as_ref().map_err(Clone::clone)?;
    let mut request = client.get(format!("{}/held", loom.base));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let reply = match request.send().await {
        Ok(reply) => reply,
        Err(error) => return Err(said(&error)),
    };
    let status = reply.status();
    if !status.is_success() {
        return Err(format!("GET /held answered {status}"));
    }
    reply
        .json::<Vec<Value>>()
        .await
        .map_err(|_| "GET /held answered with what is not a list".to_string())
}

/// The records `GET /held` said, counted by state: `states` and `total`.
fn counted(records: &[Value]) -> Value {
    let mut states: BTreeMap<String, usize> = BTreeMap::new();
    for record in records {
        let state = record.get("state").and_then(Value::as_str).unwrap_or("");
        *states.entry(state.to_string()).or_default() += 1;
    }
    serde_json::json!({ "states": states, "total": records.len() })
}

/// The [`LONGEST`] of `records` that have been in their state longest,
/// the longest first, each with how long by `now` and, where its state
/// has a time in `afters`, when that way out opens. `since` is written
/// in one form, so the earliest sorts first as text.
fn longest(records: &[Value], afters: &BTreeMap<String, u64>, now: u64) -> Vec<Waiting> {
    let text = |record: &Value, key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let mut waiting: Vec<Waiting> = records
        .iter()
        .map(|record| {
            let (state, since) = (text(record, "state"), text(record, "since"));
            let at = millis_of(&since);
            Waiting {
                id: text(record, "id"),
                waited_ms: at.map(|at| now.saturating_sub(at)),
                due: at
                    .zip(afters.get(&state))
                    .map(|(at, after)| rfc3339(at.saturating_add(*after))),
                state,
                since,
            }
        })
        .collect();
    waiting.sort_by(|one, other| one.since.cmp(&other.since));
    waiting.truncate(LONGEST);
    waiting
}

/// For each state of the draft whose bytes are `bytes` that has an
/// `after` way out, the soonest it opens, in milliseconds. None for a
/// draft with faults: its drawing says them.
fn afters(bytes: &[u8]) -> BTreeMap<String, u64> {
    let mut afters = BTreeMap::new();
    let parts = Definition::from_json(&String::from_utf8_lossy(bytes))
        .ok()
        .and_then(|definition| definition.parts::<Value, ()>("dash").ok());
    for timeout in parts.map(|parts| parts.timeouts).unwrap_or_default() {
        afters
            .entry(timeout.state)
            .and_modify(|soonest: &mut u64| *soonest = (*soonest).min(timeout.after))
            .or_insert(timeout.after);
    }
    afters
}

/// Now, in milliseconds since 1970 began, by this machine's clock.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The time `since` says, as a loom writes it (`2026-12-10T23:22:32.868Z`),
/// in milliseconds since 1970 began; none for any other form.
fn millis_of(since: &str) -> Option<u64> {
    let bytes = since.as_bytes();
    let shape = bytes.len() == 24
        && bytes.iter().enumerate().all(|(at, byte)| match at {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            19 => *byte == b'.',
            23 => *byte == b'Z',
            _ => byte.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let number = |from: usize, to: usize| since.get(from..to)?.parse::<u64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from a civil date, after Howard Hinnant's `days_from_civil`,
    // for dates on or after 1970-01-01.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year / 400;
    let of_era = year - era * 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = (era * 146_097 + of_era_days).checked_sub(719_468)?;
    let of_day = number(11, 13)? * 3_600_000
        + number(14, 16)? * 60_000
        + number(17, 19)? * 1_000
        + number(20, 23)?;
    Some(days * 86_400_000 + of_day)
}

/// `GET /looms/{n}/records/{id}`: what the `n`th loom's
/// `GET /records/{id}` answers, with its token, its status kept: the
/// record with its log, or why not. 404 for a loom the dashboard does not
/// watch; 502, with `error`, when the loom does not answer, or answers
/// what is not JSON, or its token's variable is not set.
async fn record_log(
    State(dash): State<Arc<Dash>>,
    Asked((n, id)): Asked<(usize, String)>,
) -> Response {
    let failed = |status: StatusCode, error: String| {
        (status, Json(serde_json::json!({ "error": error }))).into_response()
    };
    let Some(loom) = dash.looms.get(n) else {
        return failed(StatusCode::NOT_FOUND, format!("dash watches no loom {n}"));
    };
    let token = match &loom.token {
        Ok(token) => token,
        Err(reason) => return failed(StatusCode::BAD_GATEWAY, reason.clone()),
    };
    // The ID is one segment of the loom's path, never a way out of it.
    if id == "." || id == ".." {
        return failed(
            StatusCode::NOT_FOUND,
            format!("no record is held under {id}"),
        );
    }
    let Ok(mut url) = reqwest::Url::parse(&loom.base) else {
        // Uncovered: `base_url` writes only addresses that parse.
        return failed(
            StatusCode::BAD_GATEWAY,
            format!("{} is no address", loom.base),
        );
    };
    if let Ok(mut path) = url.path_segments_mut() {
        path.pop_if_empty().push("records").push(&id);
    }
    let mut request = dash.client.get(url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let reply = match request.send().await {
        Ok(reply) => reply,
        Err(error) => return failed(StatusCode::BAD_GATEWAY, said(&error)),
    };
    let status = StatusCode::from_u16(reply.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    match reply.json::<Value>().await {
        Ok(body) => (status, Json(body)).into_response(),
        Err(_) => failed(
            StatusCode::BAD_GATEWAY,
            format!("GET /records/{id} answered {status} with what is not JSON"),
        ),
    }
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
