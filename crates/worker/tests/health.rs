//! `GET /health` on the Worker: a stol says it is running and what it is,
//! to anyone, token or none.
//!
//! The spec has no requirement id for it yet: these tests cite decision
//! 0025 ("the health reply").

mod support;

use std::error::Error;

use serde_json::{Value, json};
use stol_host::serve::{release_id, sha256};
use stol_host::threading::Token;
use stol_worker::host::{Config, Host};
use stol_worker::http::{Request, Response, Route, route};

use support::{Sqlite, dev};

/// Decision 0025. `GET /health` replies 200 as `application/health+json`:
/// `status` `pass`, `releaseId` the build, `version` the weavecode
/// version, and the weave's name and the SHA-256 of the weave as the
/// Worker was handed it. It is served without the token, where `GET /records`
/// is not.
#[test]
fn health_says_the_stol_runs_and_what_it_is_on_the_worker() -> Result<(), Box<dyn Error>> {
    let config = Config {
        token: Token::new("s3cret"),
        ..Config::read(&dev(), "https://issues.example.workers.dev")
    };
    let mut host = Host::start(&config, Sqlite::new()?)?;

    let (health, alarm) = host.fetch(&Request::get("/health"), 2_000);
    assert_eq!(health.status, 200);
    assert_eq!(health.content_type, Some("application/health+json"));
    assert_eq!(alarm, None);
    // The weavecode version is the number 0.1, written so (decision 0039,
    // point 17).
    assert!(health.body.contains(r#""version":0.1"#), "{}", health.body);
    let body: Value = serde_json::from_str(&health.body)?;
    assert_eq!(
        body,
        json!({
            "status": "pass",
            "releaseId": release_id(),
            "version": 0.1,
            "weave": { "name": "issues", "sha256": sha256(dev().as_bytes()) },
        })
    );

    let (held, _) = host.fetch(&Request::get("/records"), 2_000);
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

/// **`STOL-host`**, decision 0032, with decision 0025. The Worker starts
/// from a `HOST` threading and a weave that each say `"$schema"`, read and
/// set aside. `/health` says the SHA-256 of the weave as the Worker was
/// handed it, the `$schema` key with it, so not that of the same weave
/// without the key.
#[test]
fn health_hashes_a_weave_that_says_its_schema_on_the_worker() -> Result<(), Box<dyn Error>> {
    let weave = dev().replacen(
        '{',
        "{ \"$schema\": \"https://example.com/weavecode.schema.json\",",
        1,
    );
    let threading = json!({
        "$schema": "https://example.com/threading.schema.json",
        "leaves": { "work": { "command": "true" } },
    });
    let config = Config::document(
        &threading.to_string(),
        &weave,
        "https://issues.example.workers.dev",
    )?;
    let mut host = Host::start(&config, Sqlite::new()?)?;

    let (health, _) = host.fetch(&Request::get("/health"), 2_000);
    assert_eq!(health.status, 200);
    let body: Value = serde_json::from_str(&health.body)?;
    assert_eq!(body["weave"]["sha256"], json!(sha256(weave.as_bytes())));
    assert_ne!(body["weave"]["sha256"], json!(sha256(dev().as_bytes())));

    let numbered = Config::document(
        r#"{ "$schema": 1 }"#,
        &weave,
        "https://issues.example.workers.dev",
    )
    .err()
    .unwrap_or_default();
    assert!(
        numbered.starts_with("HOST: invalid type: integer `1`, expected a string"),
        "{numbered}"
    );
    Ok(())
}
