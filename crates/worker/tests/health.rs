//! `GET /health` on the Worker: a loom says it is running and what it is,
//! to anyone, token or none.
//!
//! The spec has no requirement id for it yet: these tests cite decision
//! 0025 ("the health reply").

mod support;

use std::error::Error;

use serde_json::{Value, json};
use stoe_engine::host::Token;
use stoe_engine::serve::{release_id, sha256};
use stoe_worker::host::{Config, Host};
use stoe_worker::http::{Request, Response, Route, route};

use support::{Sqlite, dev};

/// Decision 0025. `GET /health` replies 200 as `application/health+json`:
/// `status` `pass`, `releaseId` the build, `version` the weavecode
/// version, and the draft's name and the SHA-256 of the definition as the
/// Worker was handed it. It is served without the token, where `GET /held`
/// is not.
#[test]
fn health_says_the_loom_runs_and_what_it_is_on_the_worker() -> Result<(), Box<dyn Error>> {
    let config = Config {
        token: Token::new("s3cret"),
        ..Config::read(&dev(), "https://issues.example.workers.dev")
    };
    let mut host = Host::start(&config, Sqlite::new()?)?;

    let (health, alarm) = host.fetch(&Request::get("/health"), 2_000);
    assert_eq!(health.status, 200);
    assert_eq!(health.content_type, Some("application/health+json"));
    assert_eq!(alarm, None);
    let body: Value = serde_json::from_str(&health.body)?;
    assert_eq!(
        body,
        json!({
            "status": "pass",
            "releaseId": release_id(),
            "version": "1",
            "draft": { "name": "issues", "sha256": sha256(dev().as_bytes()) },
        })
    );

    let (held, _) = host.fetch(&Request::get("/held"), 2_000);
    assert_eq!(held.status, 401);
    Ok(())
}

/// Decision 0025. `/health` is read with `GET` or `HEAD`; another method
/// is 405 and says which it takes, as on the laptop.
#[test]
fn health_takes_get_and_head_only() {
    assert_eq!(route(&Request::get("/health")), Ok(Route::Health));
    let head = Request {
        method: "HEAD".to_string(),
        ..Request::get("/health")
    };
    assert_eq!(route(&head), Ok(Route::Health));
    assert_eq!(
        route(&Request::post("/health", Vec::new())),
        Err(Response {
            status: 405,
            content_type: None,
            body: String::new(),
            allow: Some("GET,HEAD"),
            challenge: None,
        })
    );
}
