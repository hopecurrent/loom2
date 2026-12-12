//! The Worker's host beside the native one: the same requests, the same
//! results.
//!
//! **`STOL-host`.** A stol is the same stol whatever hosts it. The native
//! host here is `stol-server`, serving a weave's JSON document over
//! real HTTP; the Worker's host is handed the same document and the same
//! requests.

mod support;

use std::error::Error;
use std::time::Duration;

use serde_json::Value;
use stol_server::stol::{HostConfig, RunningStol};
use stol_server::threading;
use stol_worker::host::{Config, Host};
use stol_worker::http::{Request, Response};

use support::{Sqlite, dev};

type TestResult = Result<(), Box<dyn Error>>;

/// The native host serving the dev stol the Worker is handed ([`dev`]) on
/// a free local port, from a file `dev.json` in a folder of its own, so the
/// stol is called `dev`.
async fn native() -> std::io::Result<RunningStol> {
    let folder = std::env::temp_dir().join(format!("stol-native-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let path = folder.join("dev.json");
    std::fs::write(&path, dev())?;
    let started = threading::start_at(&path, ("127.0.0.1", 0), None, HostConfig::default()).await;
    let _ = std::fs::remove_dir_all(&folder);
    started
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
    /// The `Idempotency-Key` header, as it is sent.
    key: Option<&'static str>,
    body: &'static str,
}

const fn get(target: &'static str) -> Asked {
    Asked {
        method: "GET",
        target,
        content_type: None,
        key: None,
        body: "",
    }
}

const fn post(body: &'static str) -> Asked {
    Asked {
        method: "POST",
        target: "/records",
        content_type: Some("application/json"),
        key: None,
        body,
    }
}

/// A post of `body` with the `Idempotency-Key` `key`.
const fn keyed(key: &'static str, body: &'static str) -> Asked {
    Asked {
        key: Some(key),
        ..post(body)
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
/// entered its state, and when a lease runs out.
fn read(body: &str) -> Body {
    let Ok(mut value) = serde_json::from_str::<Value>(body) else {
        // A line of text says what is wrong, then a colon, then where: the
        // where is each host's JSON reader's own words.
        let what = body.split(':').next().unwrap_or_default();
        return Body::Text(what.to_string());
    };
    for held in value.as_array_mut().into_iter().flatten() {
        if let Some(beside) = held.as_object_mut() {
            beside.remove("since");
        }
        if let Some(record) = held["record"].as_object_mut() {
            record.remove("lease_expiry");
        }
    }
    Body::Json(value)
}

async fn ask_native(
    client: &reqwest::Client,
    stol: &RunningStol,
    asked: &Asked,
) -> Result<Finished, reqwest::Error> {
    let method = reqwest::Method::from_bytes(asked.method.as_bytes()).unwrap_or_default();
    let mut request = client.request(method, format!("{}{}", stol.base_url(), asked.target));
    if let Some(content_type) = asked.content_type {
        request = request.header(reqwest::header::CONTENT_TYPE, content_type);
    }
    if let Some(key) = asked.key {
        request = request.header("Idempotency-Key", key);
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
        body: read(&response.text().await?),
    })
}

fn ask_worker(host: &mut Host<Sqlite>, asked: &Asked) -> (Response, Option<u64>) {
    let mut request = Request::get(asked.target);
    request.method = asked.method.to_string();
    request.content_type = asked.content_type.map(str::to_string);
    request.idempotency_key = asked.key.map(str::to_string);
    request.body = asked.body.as_bytes().to_vec();
    host.fetch(&request, now())
}

const WORK_ITEM: &str = r#"{"id":"w1","repository":"stol","red_tests":["a"]}"#;

/// The body that was an envelope, before a post's body was the record: a
/// record like any other now (decision 0025, the standing rule).
const ENVELOPE: &str = r#"{"id":"w2","type":"work-item","schemaVersion":1,"producedBy":"inbox",
    "producedAt":1000,"dependsOn":[],"record":{"id":"w2"}}"#;

/// The requests: each route, asked rightly and wrongly.
const ASKED: [Asked; 39] = [
    get("/.well-known/stol.json"),
    get("/records/work-item"),
    // The same key twice is one record (`STOL-arrival`); no key is always
    // new.
    keyed("\"w1\"", WORK_ITEM),
    keyed("\"w1\"", WORK_ITEM),
    post(WORK_ITEM),
    keyed(r#""w\"1""#, WORK_ITEM),
    // A key that is not a Structured Field String.
    keyed("w1", WORK_ITEM),
    keyed("\"w1", WORK_ITEM),
    keyed(r#""w\1""#, WORK_ITEM),
    // Any JSON object is a record; a record needs no type (R13).
    post(ENVELOPE),
    post("{}"),
    post(r#"{"type":"weather"}"#),
    // A body that is not a record.
    post("{"),
    post(""),
    post("7"),
    post("[]"),
    post(r#""w2""#),
    Asked {
        method: "POST",
        target: "/records",
        content_type: None,
        key: None,
        body: WORK_ITEM,
    },
    Asked {
        method: "POST",
        target: "/records",
        content_type: Some("text/plain"),
        key: None,
        body: WORK_ITEM,
    },
    // A poll, which no stol serves: nothing produced is kept or served.
    get("/records/work-item"),
    get("/records/work-item?since=999"),
    get("/records/work-item?since=1000"),
    get("/records/lease"),
    get("/records/weather"),
    get("/records/work-item?since=soon"),
    // What the stol holds: all of it, or one state's, and never by type;
    // `/held` is gone (decision 0044).
    get("/records"),
    get("/records?since=5000"),
    get("/records?state=nowhere"),
    get("/held"),
    get("/held/work-item"),
    get("/records/work%2Ditem"),
    // What no stol serves, `/notify` among it.
    Asked {
        method: "POST",
        target: "/notify",
        content_type: None,
        key: None,
        body: "",
    },
    get("/"),
    get("/weave"),
    get("/records/"),
    get("/records/work-item/w1"),
    Asked {
        method: "POST",
        target: "/records",
        content_type: Some("application/json"),
        key: None,
        body: WORK_ITEM,
    },
    // A record not held is not deleted, and a patch that is no object is
    // refused (decision 0044).
    Asked {
        method: "DELETE",
        target: "/records/work-item",
        content_type: None,
        key: None,
        body: "",
    },
    Asked {
        method: "PATCH",
        target: "/records/1",
        content_type: Some("application/json"),
        key: None,
        body: "[]",
    },
];

/// **`STOL-http-manifest`**, **`STOL-http-submit`**, **`STOL-http-poll`.**
/// Every request gets from the Worker's host the status, the kind of body
/// and the body the native host gives it.
#[tokio::test]
async fn stol_host_worker_replies_as_the_native_host_does() -> TestResult {
    let native = native().await?;
    let client = reqwest::Client::new();
    let mut config = Config::read(&dev(), native.base_url());
    // Both hosts serve the stol `dev`: the native one names it after its
    // weave's file, and the Worker is told the name.
    config.name = "dev".to_string();
    let mut worker = Host::start(&config, Sqlite::new()?)?;

    for (number, asked) in ASKED.iter().enumerate() {
        let said = ask_native(&client, &native, asked).await?;
        let (response, alarm) = ask_worker(&mut worker, asked);
        // The native host steps a record on by itself; here the alarm does.
        if alarm.is_some() {
            worker.alarm(now());
            // And the native host is given the moment to.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let replied = Finished {
            status: response.status,
            content_type: kind(response.content_type),
            body: read(&response.body),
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
