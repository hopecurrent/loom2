//! The one shared token, on the Worker: the host handed the secret
//! `STOL_TOKEN` as its config's token, and asked with plain requests. What
//! the host does with a token is tested once, in `crates/host/tests/host.rs`.
//!
//! The spec has no requirement id for the token yet: these tests cite
//! decision 0025, point 9.

mod support;

use std::error::Error;

use serde_json::json;
use stol_worker::host::{Config, Host};
use stol_worker::http::Request;

use support::{Post, Sqlite, carrying, dev};

const ENDPOINT: &str = "https://stol.test";

/// A work item to post.
fn work_item(id: &str) -> Result<Vec<u8>, serde_json::Error> {
    let item = carrying(
        Post::new(id),
        json!({ "id": id, "kind": "fix", "red_tests": [], "allowed_paths": [] }),
    );
    serde_json::to_vec(&item.record)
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
