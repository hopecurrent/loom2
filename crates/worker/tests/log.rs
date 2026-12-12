//! The Worker keeps each record's log and serves it at `GET /records/{id}`
//! (item 23.7b).
//!
//! The spec has no requirement id for the log yet: each test cites
//! decisions 0024 and 0025, points 5 to 7. The host is plain Rust, so a
//! test drives it as the Durable Object does: a post, and the time. A
//! Worker runs no command (decision 0045), so the log of a command's end
//! is tested where commands run: the host alone and the laptop.

mod support;

use std::error::Error;

use serde_json::{Value, json};
use stol_core::Expr;
use stol_engine::define::Weave;
use stol_host::threading::Token;
use stol_worker::host::{Config, Host};
use stol_worker::http::Request;

use support::{Sqlite, carrying};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://changes.example.workers.dev";

/// A change goes on to `landed` when it is green, else to `parked`.
#[rustfmt::skip]
fn changes() -> String {
    Weave::from(
        Weave::new()
            .start("posted")
            .state("posted")
                .when(Expr::field("green")).go("landed")
                .otherwise("parked")
            .state("parked")
            .state("landed"),
    )
    .to_json()
}

/// The host for `changes`, behind the token `t0ken`.
fn host(sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let config = Config {
        token: Token::new("t0ken"),
        ..Config::document("{}", &changes(), ENDPOINT)?
    };
    Host::start(&config, sql.clone())
}

/// `request`, carrying the token.
fn bearing(mut request: Request) -> Request {
    request.authorization = Some("Bearer t0ken".to_string());
    request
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

/// Decisions 0024 and 0025, points 5 to 7. On a Worker,
/// `GET /records/{id}` serves the record held under that ID with its log,
/// behind the token: being placed, then each move. An ID nothing is held
/// under is 404, in words; without the token, 401.
#[test]
fn a_record_keeps_its_log_on_a_worker() -> TestResult {
    let mut host = host(&Sqlite::new()?)?;
    let posted = bearing(carrying(support::Post::new("c1"), json!({ "green": false })).request());
    let (response, _) = host.fetch(&posted, 2_000);
    let reply: Value = serde_json::from_str(&response.body)?;
    let id = reply["id"].as_str().unwrap_or_default().to_string();

    let (status, served) = record(&mut host, &id)?;
    assert_eq!(status, 200);
    assert_eq!(served["id"], id.as_str());
    assert_eq!(served["state"], "parked");
    assert_eq!(served["record"], json!({ "green": false }));
    assert_eq!(
        entries(&served),
        [
            json!({ "to": "posted", "reason": "Posted" }),
            json!({ "from": "posted", "to": "parked", "reason": "Otherwise" }),
        ]
    );

    let (status, said) = record(&mut host, "99")?;
    assert_eq!(status, 404);
    assert_eq!(said, json!({ "error": "no record is held under \"99\"" }));
    let (response, _) = host.fetch(&Request::get(&format!("/records/{id}")), 9_000);
    assert_eq!(response.status, 401);
    Ok(())
}
