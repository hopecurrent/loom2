//! The Worker keeps each record's log and serves it at `GET /records/{id}`
//! (item 23.7b).
//!
//! The spec has no requirement id for the log yet: each test cites
//! decisions 0024 and 0025, points 5 to 7. The host is plain Rust, so a
//! test drives it as the Durable Object does: a post, then how its command
//! ended, as a container object says it.

mod support;

use std::error::Error;

use loom_core::Expr;
use loom_engine::define::Definition;
use loom_engine::host::Token;
use loom_worker::host::{Config, Host};
use loom_worker::http::Request;
use loom_worker::leaf::{Ended, Finished};
use serde_json::{Value, json};

use support::{Sqlite, carrying};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://changes.example.workers.dev";

/// A change runs `./check`: completed is `landed`, failed `parked`.
#[rustfmt::skip]
fn changes() -> String {
    Definition::from(
        Definition::new()
            .start("posted")
            .state("posted")
                .when(Expr::field("green")).go("checking")
                .otherwise("parked")
            .state("checking")
                .run("./check")
                .completed("landed")
                .failed("parked")
            .state("parked")
            .state("landed"),
    )
    .to_json()
}

/// The host for `changes` whose threading keeps 8 bytes of a command's
/// stderr and posts every event to one address, behind the token `t0ken`.
fn host(sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let threading = json!({
        "log_keep": "8b",
        "adapters": [{ "url": "https://hooks.test/events" }]
    });
    let config = Config {
        token: Token::new("t0ken"),
        ..Config::document(&threading.to_string(), &changes(), ENDPOINT)?
    };
    Host::start(&config, sql.clone())
}

/// `request`, carrying the token.
fn bearing(mut request: Request) -> Request {
    request.authorization = Some("Bearer t0ken".to_string());
    request
}

/// Post `record` with the `Idempotency-Key` `key`, at `now`, and say how
/// its command ended, `ended`, at `now` and a second: the record's ID.
fn ran(
    host: &mut Host<Sqlite>,
    key: &str,
    ended: Ended,
    now: u64,
) -> Result<String, Box<dyn Error>> {
    let posted = bearing(carrying(support::Post::new(key), json!({ "green": true })).request());
    let (response, _) = host.fetch(&posted, now);
    let reply: Value = serde_json::from_str(&response.body)?;
    let number = host.commands()[0].number;
    host.ended(Finished { number, ended }, now + 1_000);
    Ok(reply["id"].as_str().unwrap_or_default().to_string())
}

/// `GET /records/{id}`, with the token: its status and its body as JSON.
fn record(host: &mut Host<Sqlite>, id: &str) -> Result<(u16, Value), Box<dyn Error>> {
    let (response, _) = host.fetch(&bearing(Request::get(&format!("/records/{id}"))), 9_000);
    Ok((response.status, serde_json::from_str(&response.body)?))
}

/// Each entry of a record's log, without its time.
fn entries(served: &Value) -> Vec<Value> {
    let mut log = served["log"].as_array().cloned().unwrap_or_default();
    for entry in &mut log {
        assert!(entry["at"].is_string(), "{entry}");
        entry.as_object_mut().map(|entry| entry.remove("at"));
    }
    log
}

/// Decisions 0024 and 0025, points 5 to 7, and findings 75 and 79. On a
/// Worker, `GET /records/{id}` serves the record held under that ID with
/// its log, behind the token: being placed, then each move, the move after
/// a command with its line, its exit and the end of its stderr, as much as
/// the threading's `log_keep` keeps, and `cut` when that was not all of
/// it; the event says the same stderr. A command that ran past its limit
/// is `TimedOut` in the log and in the events alike. An ID nothing is held
/// under is 404, in words; without the token, 401.
#[test]
fn a_record_keeps_its_log_on_a_worker() -> TestResult {
    let mut host = host(&Sqlite::new()?)?;
    let broke = Ended::Ran {
        status: 1,
        stdout: String::new(),
        stderr: "abcdefghij0123456789\n".to_string(),
    };
    let bad = ran(&mut host, "c1", broke, 2_000)?;
    let slow = ran(&mut host, "c2", Ended::Limit, 4_000)?;

    let (status, served) = record(&mut host, &bad)?;
    assert_eq!(status, 200);
    assert_eq!(served["id"], bad.as_str());
    assert_eq!(served["state"], "parked");
    assert_eq!(served["record"], json!({ "green": true }));
    assert_eq!(
        entries(&served),
        [
            json!({ "to": "posted", "reason": "Posted" }),
            json!({ "from": "posted", "to": "checking", "reason": "When" }),
            json!({
                "from": "checking", "to": "parked", "reason": "Failed",
                "command": "./check", "exit": 1, "stderr": "[cut]\n3456789", "cut": true
            }),
        ]
    );

    let (_, served) = record(&mut host, &slow)?;
    let log = entries(&served);
    assert_eq!(
        log.get(2),
        Some(&json!({
            "from": "checking", "to": "parked", "reason": "TimedOut", "command": "./check"
        }))
    );

    let events: Vec<Value> = host
        .posts()
        .iter()
        .map(|post| serde_json::from_str(&post.body))
        .collect::<Result<_, _>>()?;
    let of = |kind: &str, id: &str| {
        events
            .iter()
            .rev()
            .find(|event| event["type"] == kind && event["subject"] == id)
            .map(|event| event["data"].clone())
            .unwrap_or_default()
    };
    assert_eq!(
        of("stoelzl.command.ended", &bad)["stderr"],
        "[cut]\n3456789"
    );
    assert_eq!(of("stoelzl.record.moved", &slow)["reason"], "TimedOut");

    let (status, said) = record(&mut host, "99")?;
    assert_eq!(status, 404);
    assert_eq!(said, json!({ "error": "no record is held under \"99\"" }));
    let (response, _) = host.fetch(&Request::get(&format!("/records/{bad}")), 9_000);
    assert_eq!(response.status, 401);
    Ok(())
}
