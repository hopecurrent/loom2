//! The Worker's host beside the native one: the same requests, the same
//! results; and the two woven together.
//!
//! **`LOOM-host`.** A loom is the same loom whatever hosts it. The native
//! host here is `loom-server`, serving a definition's JSON document over
//! real HTTP; the Worker's host is handed the same document and the same
//! requests.

mod support;

use std::error::Error;
use std::time::Duration;

use loom_engine::construct::Binding;
use loom_server::host::{self, HostDocument};
use loom_server::weave::{HostConfig, Poll, RunningLoom};
use loom_worker::host::{Alarm, Config, Host};
use loom_worker::http::{Request, Response};
use loom_worker::leaf::Start;
use loom_worker::upstream::{self, Fetch};
use serde_json::{Value, json};

use support::{Sqlite, example};

type TestResult = Result<(), Box<dyn Error>>;

/// The example definition's document the Worker is handed, as a file for
/// the native host to read.
fn definition(name: &str) -> String {
    format!(
        "{}/../../examples/definitions/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    )
}

/// **`LOOM-entry`.** What both hosts are told of the dev loom's posted
/// records, as a Worker's `SOURCES` writes it.
const POSTED: &str = r#"{ "posted": { "work-item": "queued" } }"#;

/// The native host serving the definition `name` on a free local port,
/// told what [`POSTED`] says.
async fn native(name: &str) -> std::io::Result<RunningLoom> {
    let config = HostConfig {
        poll: Poll::Every(Duration::from_millis(20)),
        ..HostConfig::default()
    };
    let posted = [Binding::posted("work-item", "queued")];
    let path = definition(name);
    host::start_at(
        std::path::Path::new(&path),
        ("127.0.0.1", 0),
        None,
        &posted,
        config,
    )
    .await
}

/// The time now, in Unix milliseconds.
fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

/// A request to send to both hosts.
struct Asked {
    method: &'static str,
    target: &'static str,
    content_type: Option<&'static str>,
    body: &'static str,
}

const fn get(target: &'static str) -> Asked {
    Asked {
        method: "GET",
        target,
        content_type: None,
        body: "",
    }
}

const fn post(body: &'static str) -> Asked {
    Asked {
        method: "POST",
        target: "/records",
        content_type: Some("application/json"),
        body,
    }
}

/// A reply, as far as two hosts can be asked to agree on it: the status,
/// what kind of body, and the body.
#[derive(Debug, PartialEq)]
struct Finished {
    status: u16,
    content_type: Option<String>,
    body: Body,
}

#[derive(Debug, PartialEq)]
enum Body {
    Json(Value),
    Text(String),
}

/// The kind of a `Content-Type`, without its parameters.
fn kind(content_type: Option<&str>) -> Option<String> {
    let kind = content_type?.split(';').next()?;
    Some(kind.trim().to_string())
}

/// A body as JSON when it is JSON, else the text up to its first colon.
/// What only a clock decides is taken out of the JSON: when a record
/// entered its state, when an envelope was produced by the loom asked and
/// the time its ID ends with, and when a lease runs out.
fn read(body: &str, by: &str) -> Body {
    let Ok(mut value) = serde_json::from_str::<Value>(body) else {
        // A line of text says what is wrong, then a colon, then where: the
        // where is each host's JSON reader's own words.
        let what = body.split(':').next().unwrap_or_default();
        return Body::Text(what.to_string());
    };
    for envelope in value.as_array_mut().into_iter().flatten() {
        if envelope["producedBy"] == by {
            envelope["producedAt"] = Value::Null;
            // What the loom produced is named by when its record entered
            // the state it left: the ID, less that time.
            let id = envelope["id"].as_str().unwrap_or_default();
            let named = id.rsplit_once("::").map_or(id, |(named, _)| named);
            envelope["id"] = Value::from(named);
        }
        if let Some(record) = envelope["record"].as_object_mut() {
            record.remove("entered_at");
            record.remove("lease_expiry");
        }
    }
    Body::Json(value)
}

async fn ask_native(
    client: &reqwest::Client,
    loom: &RunningLoom,
    asked: &Asked,
) -> Result<Finished, reqwest::Error> {
    let method = reqwest::Method::from_bytes(asked.method.as_bytes()).unwrap_or_default();
    let mut request = client.request(method, format!("{}{}", loom.base_url(), asked.target));
    if let Some(content_type) = asked.content_type {
        request = request.header(reqwest::header::CONTENT_TYPE, content_type);
    }
    let response = request.body(asked.body).send().await?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    Ok(Finished {
        status: response.status().as_u16(),
        content_type: kind(content_type.as_deref()),
        body: read(&response.text().await?, &loom.manifest().id),
    })
}

fn ask_worker(host: &mut Host<Sqlite>, asked: &Asked) -> (Response, Option<u64>) {
    let mut request = Request::get(asked.target);
    request.method = asked.method.to_string();
    request.content_type = asked.content_type.map(str::to_string);
    request.body = asked.body.as_bytes().to_vec();
    host.fetch(&request, now())
}

const WORK_ITEM: &str = r#"{"id":"w1","type":"work-item","schemaVersion":1,"producedBy":"inbox",
    "producedAt":1000,"dependsOn":[],"record":{"id":"w1","repository":"loom2","red_tests":["a"]}}"#;

/// The requests: each route, asked rightly and wrongly.
const ASKED: [Asked; 40] = [
    get("/.well-known/loom.json"),
    get("/records/work-item"),
    post(WORK_ITEM),
    post(WORK_ITEM),
    // The shape of an envelope.
    post(
        r#"{"id":"","type":"work-item","schemaVersion":1,"producedBy":"inbox","producedAt":1000,"dependsOn":[],"record":{}}"#,
    ),
    post(
        r#"{"id":"w2","type":"","schemaVersion":1,"producedBy":"inbox","producedAt":1000,"dependsOn":[],"record":{}}"#,
    ),
    post(
        r#"{"id":"w2","type":"work-item","schemaVersion":1,"producedBy":"inbox","producedAt":0,"dependsOn":[],"record":{}}"#,
    ),
    post(
        r#"{"id":"w2","type":"work-item","schemaVersion":1,"producedBy":"inbox","producedAt":1000,"dependsOn":[],"record":7}"#,
    ),
    // The gate.
    post(
        r#"{"id":"w2","type":"weather","schemaVersion":1,"producedBy":"inbox","producedAt":1000,"dependsOn":[],"record":{}}"#,
    ),
    // A body that is not an envelope.
    post("{"),
    post(""),
    post(r#"{"id":"w2"}"#),
    post(
        r#"{"id":7,"type":"work-item","schemaVersion":1,"producedBy":"inbox","producedAt":1000,"dependsOn":[],"record":{}}"#,
    ),
    post("[]"),
    Asked {
        method: "POST",
        target: "/records",
        content_type: None,
        body: WORK_ITEM,
    },
    Asked {
        method: "POST",
        target: "/records",
        content_type: Some("text/plain"),
        body: WORK_ITEM,
    },
    // Polls.
    get("/records/work-item"),
    get("/records/work-item?since=999"),
    get("/records/work-item?since=1000"),
    get("/records/lease"),
    get("/records/weather"),
    get("/records/work-item?since=soon"),
    // What the loom holds, beside what it produced.
    get("/held/work-item"),
    get("/held/work-item?since=5000"),
    get("/held/lease"),
    get("/held/weather"),
    get("/held/work%2Ditem"),
    // A notification: from nobody's upstream, and one that is not one.
    Asked {
        method: "POST",
        target: "/notify",
        content_type: Some("application/json"),
        body: r#"{"from":"http://stranger.test"}"#,
    },
    Asked {
        method: "POST",
        target: "/notify",
        content_type: None,
        body: "{",
    },
    get("/notify"),
    Asked {
        method: "DELETE",
        target: "/notify",
        content_type: None,
        body: "",
    },
    // What no loom serves.
    get("/"),
    get("/records"),
    get("/records/"),
    get("/records/work-item/w1"),
    get("/held"),
    get("/held/"),
    get("/held/work-item/w1"),
    Asked {
        method: "POST",
        target: "/held/work-item",
        content_type: Some("application/json"),
        body: WORK_ITEM,
    },
    Asked {
        method: "DELETE",
        target: "/records/work-item",
        content_type: None,
        body: "",
    },
];

/// **`LOOM-http-manifest`**, **`LOOM-http-submit`**, **`LOOM-http-poll`.**
/// Every request gets from the Worker's host the status, the kind of body
/// and the body the native host gives it.
#[tokio::test]
async fn looms_host_worker_replies_as_the_native_host_does() -> TestResult {
    let native = native("dev").await?;
    let client = reqwest::Client::new();
    let mut config = Config::read(example("dev"), native.base_url(), POSTED, "", "")?;
    // Both hosts serve the loom `dev`: the native one names it after its
    // definition's file, and the Worker is told the name.
    config.name = "dev".to_string();
    let mut worker = Host::start(&config, Sqlite::new()?)?;

    for (number, asked) in ASKED.iter().enumerate() {
        let said = ask_native(&client, &native, asked).await?;
        let (response, alarm) = ask_worker(&mut worker, asked);
        // The native host steps a record on by itself; here the alarm does.
        if alarm.is_some() {
            worker.alarm(Vec::new(), now());
            // And the native host is given the moment to.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let replied = Finished {
            status: response.status,
            content_type: kind(response.content_type),
            body: read(&response.body, &worker.manifest().id),
        };

        assert_eq!(
            replied, said,
            "request {number}: {} {}",
            asked.method, asked.target
        );
    }

    native.shutdown().await;
    Ok(())
}

/// The Worker's `fetch`, stood in for by a real HTTP client.
struct Client(reqwest::Client);

impl Fetch for Client {
    async fn get(&self, url: &str) -> Result<String, String> {
        let sent = self.0.get(url).send().await;
        let response = sent
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| error.to_string())?;
        response.text().await.map_err(|error| error.to_string())
    }

    async fn post(&self, url: &str, body: String) -> Result<(), String> {
        let sent = self.0.post(url).body(body).send().await;
        sent.and_then(reqwest::Response::error_for_status)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

/// **`LOOM-weave-no-orchestrator`.** A loom on the Worker's host polls a
/// loom on the native host over real HTTP, by its manifest, and takes what
/// it consumes: a lease the dev loom produced is a record the runner holds.
#[tokio::test]
async fn looms_weave_worker_host_polls_a_native_loom() -> TestResult {
    let dev = native("dev").await?;
    let client = reqwest::Client::new();
    let posted = client
        .post(format!("{}/records", dev.base_url()))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(WORK_ITEM)
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);

    let sources = json!({ "upstreams": { dev.base_url(): { "lease": "queued" } } });
    let config = Config::read(
        example("runner"),
        "https://runner.test",
        &sources.to_string(),
        "1s",
        "",
    )?;
    let mut runner = Host::start(&config, Sqlite::new()?)?;
    let fetch = Client(client);

    let polled = upstream::poll(&fetch, runner.polls()).await;
    let alarm = runner.alarm(polled, now());

    let (leases, _) = runner.fetch(&Request::get("/held/lease"), now());
    let leases: Vec<Value> = serde_json::from_str(&leases.body)?;
    assert_eq!(leases.len(), 1);
    let id = leases[0]["id"].as_str().unwrap_or_default();
    assert!(id.starts_with("w1::lease::"), "{id}");
    assert_eq!(leases[0]["producedBy"], dev.manifest().id);
    assert_eq!(leases[0]["record"]["state"], "working");
    assert_eq!(leases[0]["record"]["red_tests"], json!(["a"]));
    assert!(matches!(alarm, Alarm::At(_)));

    // The same lease polled again is the same record.
    let polled = upstream::poll(&fetch, runner.polls()).await;
    assert!(polled[0].arrivals.is_empty());

    // A loom that has stopped is one that cannot be asked.
    dev.shutdown().await;
    let polled = upstream::poll(&fetch, runner.polls()).await;
    assert!(polled[0].arrivals.is_empty());
    Ok(())
}

/// A question is asked at once, by `ask`, whose one result is `ask-done`,
/// and is closed by it. A nudge that names an asked question sends it to
/// `nudged`, from where it is asked again at once, by a second run of
/// `ask`. What `ask` gives is a record of its own, placed in `heard`; a
/// nudge is placed in `notes`, and so is an `ask-failed` someone posts.
const DESK: &str = r#"{
    "entries": ["new", "heard", "notes"],
    "state": {
        "new": { "move": [{ "go": "asked", "run": [{ "effect": "ask", "results": ["ask-done"] }] }] },
        "asked": { "move": [
            { "when": { "arrived": "ask-done" }, "go": "closed" },
            { "when": { "failed": "ask" }, "go": "unresolved" },
            { "when": { "arrived": "nudge" }, "go": "nudged" }
        ] },
        "nudged": { "move": [{ "go": "asked", "run": [{ "effect": "ask", "results": ["ask-done"] }] }] },
        "heard": {}, "notes": {}, "closed": {}, "unresolved": {}
    },
    "consumes": ["question", "nudge", "ask-failed"],
    "produces": []
}"#;

/// The question `q1`.
const QUESTION: &str = r#"{"id":"q1","type":"question","schemaVersion":1,"producedBy":"counter",
    "producedAt":1000,"dependsOn":[],"record":{"text":"is it open?"}}"#;

/// The nudge `n1`, which names the question `q1`.
const NUDGE: &str = r#"{"id":"n1","type":"nudge","schemaVersion":1,"producedBy":"counter",
    "producedAt":1000,"dependsOn":["q1"],"record":{}}"#;

/// An `ask-failed` that someone posts, naming the question `q1`.
const FORGED: &str = r#"{"id":"f1","type":"ask-failed","schemaVersion":1,"producedBy":"counter",
    "producedAt":1000,"dependsOn":["q1"],"record":{"failure_reason":"forged"}}"#;

/// A path in the temporary directory, removed when dropped.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let file = format!("loom-native-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        let _ = std::fs::remove_dir_all(&path);
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The host document of the desk on either host, `listen` and all: a posted question is
/// placed in `new`, and a nudge and an `ask-failed` in `notes`; the leaf
/// of `ask` runs
/// `command` and places its result in `heard`.
fn desk_document(loom: &str, command: &str) -> Value {
    json!({
        "loom": loom,
        "port": 0,
        "listen": "127.0.0.1",
        "poll": "off",
        "posted": { "question": "new", "nudge": "notes", "ask-failed": "notes" },
        "leaves": { "ask": { "command": command, "results": { "ask-done": "heard" } } },
    })
}

/// The records of `record_type` the native host at `base` holds.
async fn native_held(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Value>, Box<dyn Error>> {
    Ok(client
        .get(format!("{base}/held/{record_type}"))
        .send()
        .await?
        .json()
        .await?)
}

/// The state of the record `id` among `held`, when it is there.
fn state_of(held: &[Value], id: &str) -> Option<String> {
    held.iter()
        .find(|envelope| envelope["id"] == id)
        .and_then(|envelope| envelope["record"]["state"].as_str())
        .map(str::to_string)
}

/// Ask the native host at `base` until the record `id` of `record_type`
/// is in `state`: a bounded wait.
async fn native_reaches(
    client: &reqwest::Client,
    base: &str,
    (record_type, id, state): (&str, &str, &str),
) -> TestResult {
    let mut last = None;
    for _ in 0..1_000 {
        last = state_of(&native_held(client, base, record_type).await?, id);
        if last.as_deref() == Some(state) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Err(format!("{id} never reached {state:?}: {last:?}").into())
}

/// Post `body` to the native host at `base`, and reply with the status.
async fn native_post(
    client: &reqwest::Client,
    base: &str,
    body: &str,
) -> Result<u16, Box<dyn Error>> {
    let posted = client
        .post(format!("{base}/records"))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await?;
    Ok(posted.status().as_u16())
}

/// The state of the record `id` of `record_type` the Worker's host holds.
fn worker_state(host: &mut Host<Sqlite>, record_type: &str, id: &str) -> Option<String> {
    let (response, _) = host.fetch(&Request::get(&format!("/held/{record_type}")), now());
    let held: Vec<Value> = serde_json::from_str(&response.body).ok()?;
    state_of(&held, id)
}

/// Post `body` to the Worker's host at `at`, step what that left due, and
/// reply with the status.
fn worker_post(host: &mut Host<Sqlite>, body: &str, at: u64) -> u16 {
    let request = Request::post("/records", body.as_bytes().to_vec());
    let (response, alarm) = host.fetch(&request, at);
    if alarm.is_some() {
        host.alarm(Vec::new(), at);
    }
    response.status
}

/// What a container object says of `start`: the command printed `{}`.
fn printed_nothing_but(start: &Start) -> Vec<u8> {
    let ran = json!({ "ran": { "status": 0, "stdout": "{}", "stderr": "" } });
    json!({ "effect": start.effect, "ended": ran })
        .to_string()
        .into_bytes()
}

/// **`LOOM-result-input`.** On both hosts a result is the input only to
/// the stay that ran its effect. The question is asked, nudged and asked
/// again; the result to the first run comes after that. It is held where
/// the leaf places it, and the question, in another stay, does not hear
/// it. The result to the second run closes the question.
#[tokio::test]
async fn looms_result_input_is_for_the_stay_that_ran_it_on_both_hosts() -> TestResult {
    // The native host: the first run is quick and the second slow, so the
    // first result arrives while the question is in its second stay.
    let definition = Scratch::new("desk.json");
    std::fs::write(&definition.0, DESK)?;
    let first_run = Scratch::new("first-run");
    let command = format!(
        "cat >/dev/null; if mkdir {} 2>/dev/null; then sleep 0.3; else sleep 1.5; fi; echo '{{}}'",
        first_run.path()
    );
    let document = desk_document(&definition.path(), &command);
    let native = host::settle(HostDocument::from_json(&document.to_string())?)?
        .start()
        .await?;
    let base = native.base_url().to_string();
    let client = reqwest::Client::new();

    assert_eq!(native_post(&client, &base, QUESTION).await?, 201);
    // A moment, so the second stay is not begun in the millisecond the
    // first was: see the Worker's part below.
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert_eq!(native_post(&client, &base, NUDGE).await?, 201);
    let mut stale = None;
    for _ in 0..1_000 {
        let heard = native_held(&client, &base, "ask-done").await?;
        if let Some(result) = heard.first() {
            stale = result["id"].as_str().map(str::to_string);
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let stale = stale.ok_or("the first run gave no result")?;
    let questions = native_held(&client, &base, "question").await?;
    assert_eq!(state_of(&questions, "q1"), Some("asked".to_string()));
    native_reaches(&client, &base, ("question", "q1", "closed")).await?;
    let heard = native_held(&client, &base, "ask-done").await?;
    assert_eq!(state_of(&heard, &stale), Some("heard".to_string()));
    native.shutdown().await;

    // The Worker's host: the container objects say how each run ended, the
    // first after the question was asked again. The nudge comes a moment
    // after the question: a stay is known by the time the stay before it
    // began, so a record that left and came back within the millisecond
    // it began in would run the same effect envelope again.
    let document = desk_document("desk.json", "ask").to_string();
    let config = Config::document(&document, DESK, "https://desk.test")?;
    let mut worker = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(worker_post(&mut worker, QUESTION, 2_000), 201);
    let first = worker.starts().remove(0);
    assert_eq!(worker_post(&mut worker, NUDGE, 2_010), 201);
    let second = worker.starts().remove(0);
    assert_eq!(first.effect.id, "q1::ask::2000");
    assert_eq!(second.effect.id, "q1::ask::2010");

    let (response, _) = worker.finished(&printed_nothing_but(&first), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    let stale = format!("{}::result", first.effect.id);
    assert_eq!(
        worker_state(&mut worker, "ask-done", &stale),
        Some("heard".to_string())
    );
    assert_eq!(
        worker_state(&mut worker, "question", "q1"),
        Some("asked".to_string())
    );
    worker.finished(&printed_nothing_but(&second), 4_000);
    assert_eq!(
        worker_state(&mut worker, "question", "q1"),
        Some("closed".to_string())
    );
    Ok(())
}

/// **`LOOM-failed`.** On both hosts only the host makes a failure. An
/// `ask-failed` posted while the question is asked is an ordinary record
/// of that type: it is held where the host binds it, and the question,
/// shown it as its input, stays asked, because `failed("ask")` does not
/// see it. When the command of `ask` breaks, the host's own `ask-failed`
/// leaves the question unresolved.
#[tokio::test]
async fn looms_failed_is_made_only_by_the_host_on_both_hosts() -> TestResult {
    // The native host: the command takes a moment, then breaks.
    let definition = Scratch::new("desk-failed.json");
    std::fs::write(&definition.0, DESK)?;
    let command = "cat >/dev/null; sleep 0.5; exit 3";
    let document = desk_document(&definition.path(), command);
    let native = host::settle(HostDocument::from_json(&document.to_string())?)?
        .start()
        .await?;
    let base = native.base_url().to_string();
    let client = reqwest::Client::new();

    assert_eq!(native_post(&client, &base, QUESTION).await?, 201);
    assert_eq!(native_post(&client, &base, FORGED).await?, 201);
    let forged = native_held(&client, &base, "ask-failed").await?;
    assert_eq!(state_of(&forged, "f1"), Some("notes".to_string()));
    let questions = native_held(&client, &base, "question").await?;
    assert_eq!(state_of(&questions, "q1"), Some("asked".to_string()));
    native_reaches(&client, &base, ("question", "q1", "unresolved")).await?;
    native.shutdown().await;

    // The Worker's host: the container object says the command ran out of
    // time.
    let document = desk_document("desk.json", "ask").to_string();
    let config = Config::document(&document, DESK, "https://desk.test")?;
    let mut worker = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(worker_post(&mut worker, QUESTION, 2_000), 201);
    let start = worker.starts().remove(0);
    assert_eq!(worker_post(&mut worker, FORGED, 2_010), 201);
    assert_eq!(
        worker_state(&mut worker, "ask-failed", "f1"),
        Some("notes".to_string())
    );
    assert_eq!(
        worker_state(&mut worker, "question", "q1"),
        Some("asked".to_string())
    );
    let limit = json!({ "effect": start.effect, "ended": "limit" }).to_string();
    let (response, _) = worker.finished(limit.as_bytes(), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert_eq!(
        worker_state(&mut worker, "question", "q1"),
        Some("unresolved".to_string())
    );
    Ok(())
}
