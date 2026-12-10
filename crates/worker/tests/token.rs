//! The one shared token, on the Worker: the host handed the secret
//! `STOE_TOKEN` as its config's token, and asked with plain requests.
//!
//! The spec has no requirement id for the token yet: these tests cite
//! decision 0025, point 9.

mod support;

use std::error::Error;

use loom_engine::AsItStands;
use loom_engine::host::Token;
use loom_worker::host::{Config, Host};
use loom_worker::http::Request;
use serde_json::json;

use support::{Sqlite, carrying, dev, envelope};

const ENDPOINT: &str = "https://loom.test";

/// `request`, carrying `authorization`.
fn carrying_header(mut request: Request, authorization: &str) -> Request {
    request.authorization = Some(authorization.to_string());
    request
}

/// A work item to post.
fn work_item(id: &str) -> Result<Vec<u8>, serde_json::Error> {
    let item = carrying(
        envelope(id, "work-item", 1_000, &[]),
        json!({ "id": id, "kind": "fix", "red_tests": [], "allowed_paths": [] }),
    );
    serde_json::to_vec(&item)
}

/// Decision 0025, point 9. With a token, every request but `GET /health`
/// that does not carry `Authorization: Bearer <token>` is answered 401
/// with `WWW-Authenticate: Bearer`, no body and no alarm, and nothing is
/// done: a post refused is not held. One that carries it is served as
/// before. `GET /health` is not refused for want of it.
#[test]
fn token_guards_every_request_on_the_worker() -> Result<(), Box<dyn Error>> {
    let config = Config {
        token: Token::new("s3cret"),
        ..Config::read(&dev(), ENDPOINT)
    };
    let mut host = Host::start(&config, Sqlite::new()?)?;

    for request in [
        Request::get("/held"),
        Request::get("/.well-known/loom.json"),
        Request::post("/records", work_item("wi-refused")?),
        Request::get("/nowhere"),
        Request::post("/health", Vec::new()),
        carrying_header(Request::get("/held"), "Bearer wrong"),
        carrying_header(Request::get("/held"), "Basic s3cret"),
        carrying_header(
            Request::post("/records", work_item("wi-wrong")?),
            "Bearer s3cre",
        ),
    ] {
        let (response, alarm) = host.fetch(&request, 2_000);
        assert_eq!(response.status, 401, "{request:?}");
        assert_eq!(response.challenge, Some("Bearer"), "{request:?}");
        assert_eq!(response.body, "", "{request:?}");
        assert_eq!(alarm, None, "{request:?}");
    }

    let (health, _) = host.fetch(&Request::get("/health"), 2_000);
    assert_ne!(health.status, 401);

    let post = carrying_header(
        Request::post("/records", work_item("wi-1")?),
        "Bearer s3cret",
    );
    let (posted, _) = host.fetch(&post, 2_000);
    assert_eq!(posted.status, 201);
    assert_eq!(posted.challenge, None);
    let (held, _) = host.fetch(
        &carrying_header(Request::get("/held"), "bearer s3cret"),
        2_000,
    );
    assert_eq!(held.status, 200);
    let held: Vec<AsItStands> = serde_json::from_str(&held.body)?;
    // Only the post that carried the token was taken.
    assert_eq!(held.len(), 1, "{held:?}");
    Ok(())
}

/// Decision 0025, point 9. With no token, the Worker serves as before: a
/// post with no `Authorization` is taken.
#[test]
fn token_none_serves_every_request_on_the_worker() -> Result<(), Box<dyn Error>> {
    let config = Config::read(&dev(), ENDPOINT);
    assert_eq!(config.token, None);
    let mut host = Host::start(&config, Sqlite::new()?)?;

    let (posted, _) = host.fetch(&Request::post("/records", work_item("wi-1")?), 2_000);
    assert_eq!(posted.status, 201);
    Ok(())
}
