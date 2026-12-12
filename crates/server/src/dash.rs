//! `stol dash <threading>…`: one page, on `127.0.0.1`, that shows each stol
//! its threadings name (decision 0026, point 5; item 24.12).
//!
//! From each threading the dashboard learns the stol's address (`listen`
//! and `port`, as a host settles them), the variable its token is read
//! from, and its weave's file. It serves two things:
//!
//! - `GET /` — the page, built into the binary. It loads nothing from the
//!   network: it asks `GET /stols` of the dashboard every
//!   [`EVERY_SECONDS`] seconds and draws what comes back.
//! - `GET /stols` — what each stol says now, one object a stol, in the
//!   order the threadings were given ([`Seen`]), the records that have
//!   waited longest in their state among it (item 24.13).
//! - `GET /stols/{n}/records/{id}` — the record held under `id` by the
//!   `n`th stol, counted from 0, with its log, as that stol's
//!   `GET /records/{id}` serves it (decision 0025, point 7; item 24.13).
//!
//! For each stol the dashboard asks `GET /health` and `GET /records`, with
//! the stol's token, and, when a record's log is asked for,
//! `GET /records/{id}`; nothing else: it changes nothing on any stol, and
//! no token reaches the page. A stol that does not answer is shown as
//! down, and the others are shown as ever. The drawing is the engine's
//! ([`Drawing`]), of the weave's file on this machine, with the number of
//! records held in each state as a line of its own under the state's
//! command (decision 0028); every state is drawn, as `stol graph` draws it
//! (item 24.18), and laid out as SVG inside the binary, as
//! `stol graph --format svg` lays it out.
//!
//! What happened is read from where the stol's adapters wrote it, never
//! from the stol (decision 0023, point 3; decision 0026, point 6; item
//! 24.14): the file `adapters/append-to-file` appends to, and ClickHouse's
//! `stol_events` (`adapters/clickhouse/migrations`), at the adapter's
//! address and asked as a reader, its user in [`READER_USER`] and its key
//! in [`READER_KEY`] (decision 0037; finding 134). The adapter's own
//! headers are a writer's, which may not read, and are not sent. Neither
//! an adapter's address, a header nor the reader's key reaches the page.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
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
use serde::Serialize;
use serde_json::Value;
use stol_engine::define::Weave;
use stol_host::event::rfc3339;
use stol_host::serve::sha256;
use stol_host::threading::{Adapter, AdapterTo};
use stol_server::threading::{self, DEFAULT_LISTEN, DEFAULT_PORT};
use stol_tools::graph::Drawing;

/// The port the dashboard serves on when it is told none: the one after a
/// stol's own, so the two can run side by side as each is told nothing.
pub(crate) const DASH_PORT: u16 = 3001;

/// How often the page asks again, in seconds.
pub(crate) const EVERY_SECONDS: u64 = 3;

/// How many of a stol's records, those waiting longest, are shown.
pub(crate) const LONGEST: usize = 5;

/// How many of a stol's events, the newest, are shown from each adapter.
pub(crate) const RECENT: usize = 20;

/// How much of the end of an events file is read, in bytes: more than
/// [`RECENT`] events, each with its stderr kept whole at the most a host
/// keeps by default.
const TAIL: u64 = 1 << 20;

/// What ClickHouse is asked: the newest events of one source, its time in
/// milliseconds, one JSON object a line. `{source:String}` is a query
/// parameter, sent apart from the query, never written into it.
const NEWEST: &str = "SELECT id, type, toUnixTimestamp64Milli(time) AS ms, subject, data \
FROM stol_events WHERE source = {source:String} ORDER BY time DESC LIMIT 20 FORMAT JSONEachRow";

/// The variable that holds the user `stol dash` reads ClickHouse as: a
/// reader, the first line `adapters/clickhouse/setup credentials reader`
/// writes.
pub(crate) const READER_USER: &str = "CLICKHOUSE_READER_USER";

/// The variable that holds that reader's key, the second line.
pub(crate) const READER_KEY: &str = "CLICKHOUSE_READER_KEY";

/// How long a stol is waited for before it is shown as down.
const PATIENCE: Duration = Duration::from_secs(2);

/// The page, built into the binary. `{{EVERY}}` is how often it asks
/// again, in milliseconds.
const PAGE: &str = include_str!("dash/page.html");

/// One stol the dashboard watches, as its threading says.
#[derive(Debug, Clone)]
struct Watched {
    /// The threading's path, as it was given.
    threading: String,
    /// The stol's address: `http://`, its host and its port.
    base: String,
    /// The token's variable, when the threading names one.
    named: Option<String>,
    /// The token: `None` for a stol with none, the reason when the variable
    /// the threading names is not set.
    token: Result<Option<String>, String>,
    /// The weave's file on this machine, found beside the threading as a
    /// host finds it ([`threading::beside`]).
    weave: PathBuf,
    /// Where its adapters keep what happened, those the dashboard can read,
    /// in the order the threading lists them.
    kept: Vec<Kept>,
}

/// Where an adapter keeps a stol's events, as the dashboard reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kept {
    /// The file `adapters/append-to-file` appends to.
    File(PathBuf),
    /// ClickHouse, at `base`: the adapter's address with no path, query or
    /// user, or why it could not be read from the variable that holds it
    /// (decision 0031, point 2). Asked as `reader`, the user and key read
    /// from [`READER_USER`] and [`READER_KEY`], or which is not set.
    ClickHouse {
        base: Result<reqwest::Url, String>,
        reader: Result<Reader, String>,
    },
}

/// The user ClickHouse is read as, and its key.
#[derive(Clone, PartialEq, Eq)]
struct Reader {
    user: String,
    key: String,
}

/// Said without the key.
impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// What the dashboard and every request it serves share.
#[derive(Debug)]
struct Dash {
    stols: Vec<Watched>,
    client: reqwest::Client,
}

/// What `GET /stols` says of one stol.
#[derive(Debug, Serialize)]
struct Seen {
    /// The threading's path.
    threading: String,
    /// The stol's address.
    address: String,
    /// The variable its token is read from, if any. Never the token.
    token: Option<String>,
    /// What `GET /health` says: `up` true with what it runs, or `up` false
    /// and why.
    health: Value,
    /// The weave's file on this machine: its `path`, its `sha256`, and
    /// `same`, whether the stol says it runs those bytes; or `error`.
    weave: Value,
    /// What `GET /records` says, counted: `states`, each state's count,
    /// `total`; or `error`.
    held: Value,
    /// The [`LONGEST`] records that have been in their state longest, the
    /// longest first: empty when `held` is an error.
    waiting: Vec<Waiting>,
    /// The weave drawn as SVG with the counts in it: `svg`, or the
    /// `faults` it was not drawn for.
    drawing: Value,
    /// What happened, from each adapter the dashboard can read, in the
    /// order the threading lists them: empty when there is none.
    history: Vec<History>,
}

/// What one adapter says happened to a stol, as `GET /stols` says it.
#[derive(Debug, Serialize, PartialEq)]
struct History {
    /// `file` or `clickhouse`.
    adapter: &'static str,
    /// The file's path; `ClickHouse` for ClickHouse, whose address is not
    /// said.
    at: String,
    /// The [`RECENT`] newest events of the stol, the newest first: each
    /// `id`, `type`, `time`, `subject`, `data`, and `held`, whether the
    /// stol holds the record now.
    events: Vec<Value>,
    /// Why the events could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// One record of those waiting longest, as `GET /stols` says it.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct Waiting {
    /// The ID the record is held under.
    id: String,
    /// The state it is in.
    state: String,
    /// Since when, as the stol says it.
    since: String,
    /// How long it has been in the state, in milliseconds, by this
    /// machine's clock; none when `since` cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    waited_ms: Option<u64>,
    /// When the state's `after` way out opens for it, written as `since`
    /// is: the soonest, when the state has more than one; none when it has
    /// none, in the weave here.
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
}

/// `stol dash <threading>… [--port N] [--events FILE]`: learn each stol
/// from its threading, serve the page on `127.0.0.1:<port>`, and stop when
/// the process is told to. `events`, when given, is the file each stol's
/// events are read from, over what its threading says. A threading that
/// cannot be read, or names no weave, refuses the start, with the reason
/// on stderr, and exits 1.
pub(crate) fn serve(threadings: &[PathBuf], port: u16, events: Option<&Path>) -> ExitCode {
    let lookup = |name: &str| std::env::var(name).ok();
    let stols: Result<Vec<Watched>, String> = threadings
        .iter()
        .map(|threading| watched(threading, lookup, events))
        .collect();
    match stols.and_then(|stols| listen(stols, port)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("stol: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Serve the dashboard for `stols` on `127.0.0.1:<port>` until the process
/// is told to stop.
#[tokio::main]
async fn listen(stols: Vec<Watched>, port: u16) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(PATIENCE)
        .build()
        // Uncovered: a client with a time limit and rustls is always built.
        .map_err(|error| error.to_string())?;
    for stol in &stols {
        println!("dash: {} is at {}", stol.threading, stol.base);
    }
    let dash = Arc::new(Dash { stols, client });
    let app = Router::new()
        .route("/", get(page))
        .route("/stols", get(stols_now))
        .route("/stols/{n}/records/{id}", get(record_log))
        .route("/looms", get(old_path))
        .route("/looms/{*rest}", get(old_path))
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

/// The stol the threading at `path` says, its token, its adapters'
/// addresses and ClickHouse's reader read by `lookup`; its events read from `events` when given.
fn watched(
    path: &Path,
    lookup: impl Fn(&str) -> Option<String>,
    events: Option<&Path>,
) -> Result<Watched, String> {
    let document = threading::read(path).map_err(|error| error.to_string())?;
    let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let kept = kept(&document.adapters, &folder, events, &lookup);
    let Some(weave) = document.weave else {
        return Err(format!(
            "{}: the threading names no weave (\"weave\")",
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
        weave: PathBuf::from(weave),
        kept,
    })
}

/// Where `adapters`, listed in a threading in `folder`, keep the events,
/// those the dashboard can read, each once: a file adapter's file, over
/// which `events` stands when given, and ClickHouse. With `events` given
/// and no file adapter listed, the file is read all the same.
fn kept(
    adapters: &[Adapter],
    folder: &Path,
    events: Option<&Path>,
    lookup: impl Fn(&str) -> Option<String>,
) -> Vec<Kept> {
    let mut kept = Vec::new();
    for adapter in adapters {
        let one = match &adapter.to {
            AdapterTo::Command(line) => file_of(line).map(|file| {
                Kept::File(events.map_or_else(|| folder.join(file), Path::to_path_buf))
            }),
            AdapterTo::Url { .. } => match adapter.url(&lookup) {
                Ok(url) => url
                    .as_deref()
                    .and_then(clickhouse_of)
                    .map(|base| Kept::ClickHouse {
                        base: Ok(base),
                        reader: reader(&lookup),
                    }),
                Err(why) => Some(Kept::ClickHouse {
                    base: Err(format!("adapter {}: {why}", adapter.label())),
                    reader: reader(&lookup),
                }),
            },
        };
        if let Some(one) = one.filter(|one| !kept.contains(one)) {
            kept.push(one);
        }
    }
    if let Some(events) = events
        && !kept.iter().any(|one| matches!(one, Kept::File(_)))
    {
        kept.insert(0, Kept::File(events.to_path_buf()));
    }
    kept
}

/// The reader ClickHouse is asked as, its user and key read by `lookup`
/// from [`READER_USER`] and [`READER_KEY`]; or which of the two is not
/// set, by its name, never a value.
fn reader(lookup: impl Fn(&str) -> Option<String>) -> Result<Reader, String> {
    let (user, key) = (lookup(READER_USER), lookup(READER_KEY));
    let unset: Vec<&str> = [(READER_USER, user.is_none()), (READER_KEY, key.is_none())]
        .into_iter()
        .filter_map(|(name, unset)| unset.then_some(name))
        .collect();
    match (user, key) {
        (Some(user), Some(key)) => Ok(Reader { user, key }),
        _ => Err(format!(
            "{} not set: stol dash reads ClickHouse as a reader, its user in \
             {READER_USER} and its key in {READER_KEY}, the two lines \
             `adapters/clickhouse/setup credentials reader` writes",
            match unset.as_slice() {
                [one] => format!("the environment variable {one} is"),
                _ => format!("the environment variables {} are", unset.join(" and ")),
            }
        )),
    }
}

/// The file the command line `line` appends events to, when it runs
/// `adapters/append-to-file`: `STOL_EVENTS_FILE` as the line sets it before
/// the command, else `events.jsonl`. None for any other command. The line
/// is read as words split at spaces, an assignment's value unquoted.
fn file_of(line: &str) -> Option<String> {
    let mut file = "events.jsonl".to_string();
    let mut words = line.split_whitespace().skip_while(|word| *word == "env");
    loop {
        let word = words.next()?;
        match word.split_once('=') {
            Some((name, value)) if !name.is_empty() && !name.contains('/') => {
                if name == "STOL_EVENTS_FILE" {
                    file = unquoted(value).to_string();
                }
            }
            _ => {
                let program = unquoted(word);
                return (Path::new(program).file_name()? == "append-to-file").then_some(file);
            }
        }
    }
}

/// `word` without the quotes around it, when it has a pair.
fn unquoted(word: &str) -> &str {
    ['\'', '"']
        .iter()
        .find_map(|quote| word.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(word)
}

/// The address ClickHouse is asked at, when `url` is where events are
/// inserted into `stol_events`: its scheme, host and port, nothing else.
fn clickhouse_of(url: &str) -> Option<reqwest::Url> {
    let mut base = reqwest::Url::parse(url).ok()?;
    let inserts = base
        .query_pairs()
        .any(|(name, value)| name == "query" && value.to_ascii_lowercase().contains("stol_events"));
    if !inserts {
        return None;
    }
    base.set_query(None);
    base.set_fragment(None);
    base.set_path("/");
    base.set_username("").ok()?;
    base.set_password(None).ok()?;
    Some(base)
}

/// The address a stol listening on `listen` and `port` is asked at: one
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

/// `GET /stols`: each stol as it is now, all asked at once, in the order
/// the threadings were given.
async fn stols_now(State(dash): State<Arc<Dash>>) -> Json<Vec<Seen>> {
    let asking: Vec<_> = dash
        .stols
        .iter()
        .map(|stol| {
            let (client, stol) = (dash.client.clone(), stol.clone());
            tokio::spawn(async move { see(&client, &stol).await })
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

/// One stol as it is now: its health, its weave here, what it holds, and
/// the drawing with the counts in it.
async fn see(client: &reqwest::Client, stol: &Watched) -> Seen {
    let (health, records) = tokio::join!(health(client, stol), held(client, stol));
    let text = std::fs::read(&stol.weave);
    let held = match &records {
        Ok(records) => counted(records),
        Err(error) => serde_json::json!({ "error": error }),
    };
    let waiting = match (&records, &text) {
        (Ok(records), Ok(bytes)) => longest(records, &afters(bytes), now_ms()),
        (Ok(records), Err(_)) => longest(records, &BTreeMap::new(), now_ms()),
        (Err(_), _) => Vec::new(),
    };
    let weave = match &text {
        Ok(bytes) => {
            let here = sha256(bytes);
            let same = health
                .get("sha256")
                .and_then(Value::as_str)
                .map(|there| there == here);
            serde_json::json!({
                "path": stol.weave.display().to_string(),
                "sha256": here,
                "same": same,
            })
        }
        Err(error) => serde_json::json!({
            "path": stol.weave.display().to_string(),
            "error": error.to_string(),
        }),
    };
    let drawing = match &text {
        Ok(bytes) => drawn(bytes, held.get("states")),
        Err(error) => serde_json::json!({ "faults": [error.to_string()] }),
    };
    let source = health
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| threading::name_of(&stol.weave), str::to_string);
    let holds: BTreeSet<&str> = records
        .iter()
        .flatten()
        .filter_map(|record| record.get("id").and_then(Value::as_str))
        .collect();
    let mut history = Vec::with_capacity(stol.kept.len());
    for kept in &stol.kept {
        history.push(happened(client, kept, &source, &holds).await);
    }
    Seen {
        threading: stol.threading.clone(),
        address: stol.base.clone(),
        token: stol.named.clone(),
        health,
        weave,
        held,
        waiting,
        drawing,
        history,
    }
}

/// What `kept` says happened to the stol whose events' `source` is
/// `source`: its [`RECENT`] newest events, the newest first, each marked
/// `held` when its record's ID is among `holds`.
async fn happened(
    client: &reqwest::Client,
    kept: &Kept,
    source: &str,
    holds: &BTreeSet<&str>,
) -> History {
    let (adapter, at, events) = match kept {
        Kept::File(path) => ("file", path.display().to_string(), from_file(path, source)),
        Kept::ClickHouse { base, reader } => (
            "clickhouse",
            "ClickHouse".to_string(),
            from_clickhouse(client, base, reader, source).await,
        ),
    };
    let (events, error) = match events {
        Ok(events) => (events, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    let events = events
        .into_iter()
        .map(|mut event| {
            let held = event
                .get("subject")
                .and_then(Value::as_str)
                .is_some_and(|id| holds.contains(id));
            if let Some(fields) = event.as_object_mut() {
                fields.insert("held".to_string(), Value::Bool(held));
            }
            event
        })
        .collect();
    History {
        adapter,
        at,
        events,
        error,
    }
}

/// The [`RECENT`] newest events of `source` in the JSON Lines file at
/// `path`, as `adapters/append-to-file` writes it, oldest first: the
/// newest first, each in [`shaped`]. Only its last [`TAIL`] bytes are
/// read; a line that is not an event is passed over.
fn from_file(path: &Path, source: &str) -> Result<Vec<Value>, String> {
    let said = |error: std::io::Error| format!("{}: {error}", path.display());
    let mut file = std::fs::File::open(path).map_err(said)?;
    let length = file.metadata().map_err(said)?.len();
    let from = length.saturating_sub(TAIL);
    file.seek(SeekFrom::Start(from)).map_err(said)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(said)?;
    let text = String::from_utf8_lossy(&bytes);
    // A tail that starts inside a line starts after it.
    let skip = usize::from(from > 0);
    Ok(text
        .lines()
        .skip(skip)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event.get("source").and_then(Value::as_str) == Some(source))
        .take(RECENT)
        .map(|event| {
            let time = event.get("time").cloned().unwrap_or(Value::Null);
            shaped(&event, time)
        })
        .collect())
}

/// The [`RECENT`] newest events of `source` in ClickHouse at `base`,
/// asked as `reader`, the newest first, each in [`shaped`]. The user and
/// key are sent as `adapters/clickhouse/setup` sends them, in
/// `X-ClickHouse-User` and `X-ClickHouse-Key`. Neither the address nor
/// the key is in what is said when it fails.
async fn from_clickhouse(
    client: &reqwest::Client,
    base: &Result<reqwest::Url, String>,
    reader: &Result<Reader, String>,
    source: &str,
) -> Result<Vec<Value>, String> {
    let mut url = base.as_ref().map_err(Clone::clone)?.clone();
    let reader = reader.as_ref().map_err(Clone::clone)?;
    url.query_pairs_mut()
        .append_pair("query", NEWEST)
        .append_pair("param_source", source)
        .append_pair("output_format_json_quote_64bit_integers", "0");
    let request = client
        .get(url)
        .header("X-ClickHouse-User", &reader.user)
        .header("X-ClickHouse-Key", &reader.key);
    let failed = |error: reqwest::Error| format!("ClickHouse: {}", said(&error.without_url()));
    let reply = request.send().await.map_err(failed)?;
    let status = reply.status();
    let body = reply.text().await.map_err(failed)?;
    if !status.is_success() {
        let reason: String = body.trim().chars().take(300).collect();
        return Err(format!("ClickHouse answered {status}: {reason}"));
    }
    Ok(body
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|row| {
            let ms = row.get("ms").and_then(|ms| {
                ms.as_u64()
                    .or_else(|| ms.as_str().and_then(|ms| ms.parse().ok()))
            });
            shaped(
                &row,
                ms.map_or(Value::Null, |ms| Value::String(rfc3339(ms))),
            )
        })
        .collect())
}

/// One event as the page is told it: its `id`, `type`, `subject`, `time`
/// as given, and `data` with no field that is `null`; `data` written as a
/// string of JSON is read.
fn shaped(event: &Value, time: Value) -> Value {
    let field = |name: &str| event.get(name).cloned().unwrap_or(Value::Null);
    let mut data = field("data");
    if let Some(text) = data.as_str() {
        data = serde_json::from_str(text).unwrap_or(data);
    }
    if let Some(fields) = data.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    serde_json::json!({
        "id": field("id"),
        "type": field("type"),
        "time": time,
        "subject": field("subject"),
        "data": data,
    })
}

/// What the stol's `GET /health` says: `up` and what it runs, or `up`
/// false and why. Asked without the token, as a host serves it.
async fn health(client: &reqwest::Client, stol: &Watched) -> Value {
    let down = |reason: String| serde_json::json!({ "up": false, "reason": reason });
    let reply = match client.get(format!("{}/health", stol.base)).send().await {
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
    let weave = body.get("weave");
    serde_json::json!({
        "up": true,
        "release": body.get("releaseId"),
        "version": body.get("version"),
        "name": weave.and_then(|weave| weave.get("name")),
        "sha256": weave.and_then(|weave| weave.get("sha256")),
    })
}

/// What the stol's `GET /records` says: each record held, or why not.
/// Asked with the token, when the stol has one.
async fn held(client: &reqwest::Client, stol: &Watched) -> Result<Vec<Value>, String> {
    let token = stol.token.as_ref().map_err(Clone::clone)?;
    let mut request = client.get(format!("{}/records", stol.base));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let reply = match request.send().await {
        Ok(reply) => reply,
        Err(error) => return Err(said(&error)),
    };
    let status = reply.status();
    if !status.is_success() {
        return Err(format!("GET /records answered {status}"));
    }
    reply
        .json::<Vec<Value>>()
        .await
        .map_err(|_| "GET /records answered with what is not a list".to_string())
}

/// The records `GET /records` said, counted by state: `states` and `total`.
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

/// For each state of the weave whose bytes are `bytes` that has an
/// `after` way out, the soonest it opens, in milliseconds. None for a
/// weave with faults: its drawing says them.
fn afters(bytes: &[u8]) -> BTreeMap<String, u64> {
    let mut afters = BTreeMap::new();
    let parts = Weave::from_json(&String::from_utf8_lossy(bytes))
        .ok()
        .and_then(|weave| weave.parts::<Value, ()>("dash").ok());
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

/// The time `since` says, as a stol writes it (`2026-12-10T23:22:32.868Z`),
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

/// `GET /looms` and what is under it, the paths `/stols` had before
/// decision 0033: 404, in words that say the path to ask.
async fn old_path() -> Response {
    let error = "/looms is not served: ask /stols";
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": error })),
    )
        .into_response()
}

/// `GET /stols/{n}/records/{id}`: what the `n`th stol's
/// `GET /records/{id}` answers, with its token, its status kept: the
/// record with its log, or why not. 404 for a stol the dashboard does not
/// watch; 502, with `error`, when the stol does not answer, or answers
/// what is not JSON, or its token's variable is not set.
async fn record_log(
    State(dash): State<Arc<Dash>>,
    Asked((n, id)): Asked<(usize, String)>,
) -> Response {
    let failed = |status: StatusCode, error: String| {
        (status, Json(serde_json::json!({ "error": error }))).into_response()
    };
    let Some(stol) = dash.stols.get(n) else {
        return failed(StatusCode::NOT_FOUND, format!("dash watches no stol {n}"));
    };
    let token = match &stol.token {
        Ok(token) => token,
        Err(reason) => return failed(StatusCode::BAD_GATEWAY, reason.clone()),
    };
    // The ID is one segment of the stol's path, never a way out of it.
    if id == "." || id == ".." {
        return failed(
            StatusCode::NOT_FOUND,
            format!("no record is held under {id}"),
        );
    }
    let Ok(mut url) = reqwest::Url::parse(&stol.base) else {
        // Uncovered: `base_url` writes only addresses that parse.
        return failed(
            StatusCode::BAD_GATEWAY,
            format!("{} is no address", stol.base),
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

/// The weave whose bytes are `bytes` drawn as SVG, each state with the
/// number `states` counts held in it on a line under its command; with no
/// count when `states` is `None`. A weave with faults is not drawn: its
/// faults are said instead.
fn drawn(bytes: &[u8], states: Option<&Value>) -> Value {
    let text = String::from_utf8_lossy(bytes);
    let drawing = Weave::from_json(&text)
        .map_err(|error| vec![error.to_string()])
        .and_then(|weave| {
            Drawing::of(&weave).map_err(|faults| faults.iter().map(ToString::to_string).collect())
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
