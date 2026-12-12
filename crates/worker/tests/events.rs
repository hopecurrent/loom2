//! The Worker says each event to its addresses (item 23.14).
//!
//! The spec has no requirement id for events yet: each test cites decision
//! 0025, points 1 and 2, and its "Read without asking". The host is plain
//! Rust, so a test drives it as the Durable Object does and reads the posts
//! it says ([`Host::posts`]); the post itself is the Worker's, built for
//! WebAssembly alone.

mod support;

use std::error::Error;
use std::time::Duration;

use serde_json::{Value, json};
use stol_core::Expr;
use stol_engine::define::Weave;
use stol_host::event::{CONTENT_TYPE, Kind};
use stol_worker::host::{Config, Host, POST_LIMIT, Post};
use stol_worker::http::{Request, Response};
use stol_worker::leaf::{Ended, Finished};

use support::{Sqlite, carrying};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://changes.example.workers.dev";

/// A change is checked when it is green and parked when it is not. `./check`
/// runs in `checking`: a pass that is not `big` has no way out, so its
/// change is let go; a failure parks it.
#[rustfmt::skip]
fn changes() -> String {
    Weave::from(
        Weave::new()
            .start("posted")
            .state("posted")
                .when(Expr::field("green")).go("checking")
                .otherwise("parked")
            .state("parked")
                .after(Duration::from_secs(60)).go("posted")
            .state("checking")
                .run("./check")
                .completed("landed").when(Expr::field("big"))
                .failed("parked")
            .state("landed"),
    )
    .to_json()
}

/// A Worker's secrets and variables, as a header's `{ "env": … }` reads
/// them: `HOOK_KEY` alone is set.
fn secrets(name: &str) -> Option<String> {
    (name == "HOOK_KEY").then(|| "k-123".to_string())
}

/// The host for `changes`, its `HOST` the threading `adapters` lists, over
/// `sql`.
fn host_with(adapters: &Value, sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let threading = json!({ "adapters": adapters }).to_string();
    let config = Config::document_in(&threading, &changes(), ENDPOINT, secrets)?;
    Host::start(&config, sql.clone())
}

/// One address that hears the trace, with a header read from a secret
/// and one written.
fn every() -> Value {
    json!([{
        "url": "https://hooks.test/events?key=q",
        "headers": { "X-Key": { "env": "HOOK_KEY" }, "X-Team": "stol" }, "hears": ["trace"]
    }])
}

/// `POST /records` of `record`, its `Idempotency-Key` `id`.
fn post(id: &str, record: Value) -> Result<Request, serde_json::Error> {
    Ok(carrying(support::Post::new(id), record).request())
}

/// The body of each post, as JSON.
fn bodies(posts: &[Post]) -> Result<Vec<Value>, serde_json::Error> {
    posts
        .iter()
        .map(|post| serde_json::from_str(&post.body))
        .collect()
}

/// Each event's type, without its prefix.
fn types(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| {
            let name = event["type"].as_str().unwrap_or_default();
            name.rsplit('.').next().unwrap_or_default().to_string()
        })
        .collect()
}

/// How command `number` ran to its end with `status`.
fn ran(number: u64, status: i32, stderr: &str) -> Vec<u8> {
    let finished = Finished {
        number,
        ended: Ended::Ran {
            status,
            stdout: String::new(),
            stderr: stderr.to_string(),
        },
    };
    serde_json::to_vec(&finished).unwrap_or_default()
}

fn status(replied: (Response, Option<u64>)) -> u16 {
    replied.0.status
}

/// **Decision 0025, points 1 and 2.** Each of the six events is posted to
/// an address that takes them all: `POST` to its `url`, with
/// `Content-Type: application/cloudevents+json` and its headers, a header's
/// `{ "env": "NAME" }` read from the Worker's secret. The body is one
/// CloudEvent, version 1.0, whose `source` is the weave's name as the
/// Worker knows it and whose `subject` is the record's ID. Each is said
/// once, in the order it happened.
#[test]
fn decision_0025_a_worker_posts_each_of_the_six_events_to_its_address() -> TestResult {
    let mut host = host_with(&every(), &Sqlite::new()?)?;

    assert_eq!(
        status(host.fetch(&post("c1", json!({ "green": true }))?, 2_000)),
        201
    );
    let number = host.commands()[0].number;
    assert_eq!(status(host.finished(&ran(number, 0, "ok\n"), 2_500)), 204);
    let mut nowhere = post("c2", json!({ "green": true }))?;
    nowhere.query = Some("state=nowhere".to_string());
    assert_eq!(status(host.fetch(&nowhere, 3_000)), 422);

    let posts = host.posts();
    let events = bodies(&posts)?;
    assert_eq!(
        types(&events),
        ["posted", "moved", "started", "ended", "gone", "refused"]
    );
    for post in &posts {
        assert_eq!(post.url, "https://hooks.test/events?key=q");
        assert_eq!(
            post.headers,
            [
                ("X-Key".to_string(), "k-123".to_string()),
                ("X-Team".to_string(), "stol".to_string()),
            ]
        );
    }
    assert_eq!(Post::CONTENT_TYPE, CONTENT_TYPE);
    assert_eq!(CONTENT_TYPE, "application/cloudevents+json");
    for event in &events {
        assert_eq!(event["specversion"], "1.0");
        assert_eq!(event["source"], host.manifest().name);
        assert_eq!(event["source"], "changes");
    }
    let held = events[0]["subject"].clone();
    assert_eq!(
        events[0]["data"],
        json!({ "to": "posted", "reason": "Posted" })
    );
    assert_eq!(events[0]["time"], "1970-01-01T00:00:02.000Z");
    assert_eq!(
        events[1]["data"],
        json!({ "from": "posted", "to": "checking", "reason": "When" })
    );
    assert_eq!(
        events[2]["data"],
        json!({ "from": "checking", "command": "./check" })
    );
    assert_eq!(
        events[3]["data"],
        json!({
            "from": "checking", "command": "./check",
            "exit": 0, "stderr": "ok", "duration_ms": 500
        })
    );
    assert_eq!(
        events[4]["data"],
        json!({ "from": "checking", "reason": "Gone" })
    );
    for event in &events[..5] {
        assert_eq!(event["subject"], held);
    }
    // A record refused has no ID: it is called by the post's
    // `Idempotency-Key`, as on the laptop.
    assert_eq!(events[5]["subject"], "c2");
    assert_eq!(events[5]["data"]["reason"], "Refused");
    assert_eq!(
        events[5]["data"]["message"],
        "\"nowhere\" is not a state the stol has"
    );
    assert!(host.posts().is_empty(), "each is said once");
    Ok(())
}

/// **Decision 0025, point 2; `STOL-hears`.** An address is posted only
/// the events it hears: `trace` is all six, a type is that one. Each event
/// goes to every address that hears it.
#[test]
fn decision_0025_each_event_is_posted_to_every_address_that_hears_it() -> TestResult {
    let adapters = json!([
        { "url": "https://all.test/", "hears": ["trace"] },
        { "url": "https://moves.test/", "hears": ["stol.record.moved", "stol.record.gone"] }
    ]);
    let mut host = host_with(&adapters, &Sqlite::new()?)?;
    host.fetch(&post("c1", json!({ "green": false }))?, 2_000);

    let posts = host.posts();
    let to = |url: &str| -> Result<Vec<String>, serde_json::Error> {
        let posted: Vec<Post> = posts.iter().filter(|p| p.url == url).cloned().collect();
        Ok(types(&bodies(&posted)?))
    };
    assert_eq!(to("https://all.test/")?, ["posted", "moved"]);
    assert_eq!(to("https://moves.test/")?, ["moved"]);
    // One event, one ID, however many it is posted to.
    let moves: Vec<Value> = bodies(&posts)?
        .into_iter()
        .filter(|event| event["type"] == Kind::Moved.type_name())
        .collect();
    assert_eq!(moves.len(), 2);
    assert_eq!(moves[0], moves[1]);
    Ok(())
}

/// **Decision 0025, point 2: "A Worker takes only addresses".** A `command`
/// adapter is refused when the Worker reads its threading, in words that
/// say why and name it: the host does not start, and every request is
/// answered that it did not.
#[test]
fn decision_0025_a_command_adapter_is_refused_at_start_on_a_worker() {
    let threading = json!({
        "adapters": [{ "url": "https://all.test/", "hears": ["trace"] }, { "command": "adapters/append-to-file", "hears": ["trace"] }]
    })
    .to_string();
    let error = Config::document(&threading, &changes(), ENDPOINT)
        .err()
        .unwrap_or_default();
    assert!(error.starts_with("HOST: "), "{error}");
    assert!(error.contains("\"adapters/append-to-file\""), "{error}");
    assert!(error.contains("a Worker has no shell"), "{error}");
}

/// **`STOL-hears`.** Decision 0046, points 6 and 12. A Worker does not
/// start with an adapter that hears nothing, nor with one that hears a name
/// no way out of its weave says; the words begin `HOST: `, as each of the
/// threading's do.
#[test]
fn stol_hears_a_worker_does_not_start_with_an_adapter_that_hears_nothing() -> TestResult {
    for (adapters, words) in [
        (
            json!([{ "url": "https://all.test/" }]),
            "an adapter says what it hears, and is told only that",
        ),
        (
            json!([{ "url": "https://all.test/", "hears": ["answered"] }]),
            "it hears \"answered\", which no way out of the weave says",
        ),
    ] {
        let error = host_with(&adapters, &Sqlite::new()?)
            .err()
            .unwrap_or_default();
        assert!(error.starts_with("HOST: "), "{error}");
        assert!(error.contains(words), "{error}");
    }
    Ok(())
}

/// **Decision 0025: "A secret is never written in a threading".** A
/// header's `{ "env": "NAME" }` is the Worker's secret or variable `NAME`.
/// One that is not set stops the start, naming the variable and the header;
/// it is never sent as nothing. An address's `Debug` and a post's name no
/// header's value.
#[test]
fn decision_0025_a_header_reads_a_worker_secret_and_one_not_set_stops_the_start() -> TestResult {
    let config = Config::document_in(
        &json!({ "adapters": every() }).to_string(),
        &changes(),
        ENDPOINT,
        secrets,
    )?;
    let shown = format!("{:?}", config.adapters);
    assert!(shown.contains("X-Key"), "{shown}");
    assert!(!shown.contains("k-123"), "{shown}");
    assert!(!shown.contains("key=q"), "{shown}");
    assert_eq!(
        config.adapters[0].url(),
        Some("https://hooks.test/events?key=q")
    );

    let unset = json!({
        "adapters": [{ "url": "https://hooks.test/", "headers": { "X-Key": { "env": "NOT_SET" } }, "hears": ["trace"] }]
    })
    .to_string();
    let error = Config::document_in(&unset, &changes(), ENDPOINT, secrets)
        .err()
        .unwrap_or_default();
    assert!(
        error.starts_with("HOST: adapter https://hooks.test/"),
        "{error}"
    );
    assert!(error.contains("NOT_SET is not set"), "{error}");
    assert!(error.contains("the header X-Key"), "{error}");
    // `Config::document` reads no variable.
    assert!(Config::document(&unset, &changes(), ENDPOINT).is_err());

    let mut host = host_with(&every(), &Sqlite::new()?)?;
    host.fetch(&post("c1", json!({ "green": false }))?, 2_000);
    let shown = format!("{:?}", host.posts());
    assert!(!shown.contains("k-123"), "{shown}");
    Ok(())
}

/// **Decision 0031, point 2.** An adapter whose `url` is
/// `{ "env": "NAME" }` posts each event to the address the Worker's secret
/// or variable of that name holds; one not set stops the start, naming the
/// variable, as a header's does. The address is said nowhere: not in a
/// post's `Debug`, not in the line for a post that failed, not in an error.
#[test]
fn decision_0031_point_2_a_worker_reads_an_adapters_address_from_a_variable() -> TestResult {
    let address = "https://ch.example.com:8443/?query=INSERT%20INTO%20stol_events";
    let lookup = |name: &str| match name {
        "CLICKHOUSE_URL" => Some(address.to_string()),
        other => secrets(other),
    };
    let threading = json!({
        "adapters": [{
            "url": { "env": "CLICKHOUSE_URL" },
            "headers": { "X-Key": { "env": "HOOK_KEY" } }, "hears": ["trace"]
        }]
    })
    .to_string();
    let config = Config::document_in(&threading, &changes(), ENDPOINT, lookup)?;
    assert_eq!(config.adapters[0].url(), Some(address));
    let shown = format!("{:?}", config.adapters);
    assert!(shown.contains("$CLICKHOUSE_URL"), "{shown}");
    assert!(!shown.contains("ch.example.com"), "{shown}");

    let mut host = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(
        status(host.fetch(&post("c1", json!({ "green": true }))?, 2_000)),
        201
    );
    let posts = host.posts();
    assert!(!posts.is_empty());
    for post in &posts {
        assert_eq!(post.url, address);
        assert_eq!(post.read_from.as_deref(), Some("CLICKHOUSE_URL"));
        assert_eq!(post.headers, [("X-Key".to_string(), "k-123".to_string())]);
        let shown = format!("{post:?}");
        assert!(!shown.contains("ch.example.com"), "{shown}");
        let line = post.failed(&format!("could not reach {address}"));
        assert_eq!(
            line,
            "stol: adapter $CLICKHOUSE_URL: an event was not posted: could not reach $CLICKHOUSE_URL"
        );
    }

    let error = Config::document_in(&threading, &changes(), ENDPOINT, secrets)
        .err()
        .unwrap_or_default();
    assert_eq!(
        error,
        "HOST: adapter $CLICKHOUSE_URL: the environment variable CLICKHOUSE_URL is not set, and the address is read from it"
    );
    Ok(())
}

/// **Decision 0025.** A command that ran past its limit ends with
/// `TimedOut`, and why it has no exit; its record's move says `TimedOut`
/// where the step says `Failed`, as on the laptop.
#[test]
fn decision_0025_a_command_past_its_limit_says_timed_out_on_a_worker() -> TestResult {
    let mut host = host_with(&every(), &Sqlite::new()?)?;
    host.fetch(&post("c1", json!({ "green": true }))?, 2_000);
    let number = host.commands()[0].number;
    host.posts();

    let limit = Finished {
        number,
        ended: Ended::Limit,
    };
    assert_eq!(
        status(host.finished(&serde_json::to_vec(&limit)?, 9_000)),
        204
    );
    let events = bodies(&host.posts())?;
    assert_eq!(types(&events), ["ended", "moved"]);
    assert_eq!(events[0]["data"]["reason"], "TimedOut");
    assert_eq!(events[0]["data"]["duration_ms"], 7_000);
    assert!(
        events[0]["data"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("ran out of time")),
        "{}",
        events[0]
    );
    assert_eq!(events[0]["data"].get("exit"), None);
    assert_eq!(
        events[1]["data"],
        json!({ "from": "checking", "to": "parked", "reason": "TimedOut" })
    );

    // A command never started ends with why, and no exit.
    host.fetch(&post("c2", json!({ "green": true }))?, 10_000);
    let number = host.commands()[0].number;
    host.posts();
    let lost = Finished {
        number,
        ended: Ended::NotStarted("status 500".to_string()),
    };
    host.ended(lost, 10_100);
    let events = bodies(&host.posts())?;
    assert_eq!(types(&events), ["ended", "moved"]);
    assert_eq!(
        events[0]["data"]["message"],
        "the command could not be started: status 500"
    );
    assert_eq!(events[1]["data"]["reason"], "Failed");
    Ok(())
}

/// **Decision 0025, "Read without asking": an event's `id` is unique
/// within its source.** Each event a host says has an ID of its own; a
/// host started again over the same storage, as an object dropped from
/// memory is, says none it said before.
#[test]
fn decision_0025_event_ids_are_unique_across_restarts_of_the_object() -> TestResult {
    let sql = Sqlite::new()?;
    let mut ids = Vec::new();
    for (round, now) in [(1, 2_000), (2, 2_001), (3, 50_000)] {
        let mut host = host_with(&every(), &sql)?;
        for n in 0..3 {
            host.fetch(
                &post(&format!("c{round}-{n}"), json!({ "green": false }))?,
                now,
            );
        }
        for event in bodies(&host.posts())? {
            ids.push(event["id"].as_str().unwrap_or_default().to_string());
        }
    }
    assert_eq!(ids.len(), 18);
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "{ids:?}");
    Ok(())
}

/// **Decision 0025, point 2.** Saying an event changes nothing else: a
/// stol with an address replies to each request, and moves each record,
/// as one with none. What becomes of a post is not the host's to know; a
/// post not made is one line in the log, naming the address up to its
/// query, and each is given up after ten seconds, as on the laptop.
#[test]
fn decision_0025_a_post_stops_nothing_and_a_failed_one_is_one_line() -> TestResult {
    let mut told = host_with(&every(), &Sqlite::new()?)?;
    let mut quiet = host_with(&json!([]), &Sqlite::new()?)?;
    for host in [&mut told, &mut quiet] {
        let first = host.fetch(&post("c1", json!({ "green": true }))?, 2_000);
        assert_eq!(first.0.status, 201);
        let number = host.commands()[0].number;
        assert_eq!(status(host.finished(&ran(number, 1, ""), 2_500)), 204);
        let held = host.fetch(&Request::get("/records"), 3_000).0;
        let held: Value = serde_json::from_str(&held.body)?;
        assert_eq!(held[0]["state"], "parked");
    }
    assert!(!told.posts().is_empty());
    assert!(quiet.posts().is_empty(), "no address, no post");

    let posted = Post {
        url: "https://hooks.test/events?key=secret".to_string(),
        read_from: None,
        headers: Vec::new(),
        body: "{}".to_string(),
    };
    let line = posted.failed("the address answered 503: busy");
    assert_eq!(
        line,
        "stol: adapter https://hooks.test/events: an event was not posted: the address answered 503: busy"
    );
    assert_eq!(line.lines().count(), 1);
    assert_eq!(POST_LIMIT, Duration::from_secs(10));
    Ok(())
}
