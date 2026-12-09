//! The Worker's host beside the native one: the same requests, the same
//! answers; and the two woven together.
//!
//! **`LOOM-host`.** A loom is the same loom whatever hosts it. The native
//! host here is `loom-server`, serving a definition's JSON document over
//! real HTTP; the Worker's host is handed the same document and the same
//! requests.

mod support;

use std::error::Error;
use std::time::Duration;

use loom_server::construct::Binding;
use loom_server::domains;
use loom_server::weave::{HostConfig, Poll, RunningLoom};
use loom_worker::host::{Alarm, Config, Host};
use loom_worker::http::{Request, Response};
use loom_worker::upstream::{self, Fetch};
use serde_json::{Value, json};

use support::Sqlite;

type TestResult = Result<(), Box<dyn Error>>;

/// The definition's document the Worker bundles, as a file for the native
/// host to read.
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
    domains::start_at(&definition(name), ("127.0.0.1", 0), None, &posted, config).await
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

/// An answer, as far as two hosts can be asked to agree on it: the status,
/// what kind of body, and the body.
#[derive(Debug, PartialEq)]
struct Answered {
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
) -> Result<Answered, reqwest::Error> {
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
    Ok(Answered {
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
async fn looms_host_worker_answers_as_the_native_host_does() -> TestResult {
    let native = native("dev").await?;
    let client = reqwest::Client::new();
    let config = Config::read("dev", native.base_url(), POSTED, "", "")?;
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
        let answered = Answered {
            status: response.status,
            content_type: kind(response.content_type),
            body: read(&response.body, &worker.manifest().id),
        };

        assert_eq!(
            answered, said,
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
        "runner",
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
