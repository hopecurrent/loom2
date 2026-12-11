//! What the Worker's host replies to a request it has read.
//!
//! **`STOE-http-held`**, **`STOE-http-submit`.** What a request asks, and
//! how one is refused, is read in `stoe-host` (`crates/host/tests/request.rs`);
//! the replies to these requests are compared with the native host's in
//! `native.rs`. Here is what the Worker does with a post that names a
//! state, and with what it holds.

mod support;

use std::error::Error;

use serde_json::{Value, json};
use stoe_host::AsItStands;
use stoe_worker::host::{Config, Host};
use stoe_worker::http::Request;

use support::{Post, Sqlite, carrying};

/// The dev example's weave: what a Worker is handed as its
/// `WEAVE`.
const DEV: &str = include_str!("../../../examples/weaves/dev.sto.json");

/// **`STOE-side-channel`** / **`STOE-http-submit`.** On the Worker, a post
/// with `?state=` lands in that state; a post with none lands at the
/// start; a post to a state the sto does not have is 422, names the
/// state, and nothing is held for it. A record placed where the dev
/// example runs a command stays there until the command is said to end.
#[test]
fn stoe_side_channel_a_post_lands_in_the_state_it_names() -> Result<(), Box<dyn Error>> {
    let config = Config::read(DEV, "https://sto.test");
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let mut post = |query: &str, id: &str| {
        let work_item = carrying(
            Post::new(id),
            json!({
                "id": id,
                "kind": "fix",
                "red_tests": ["weave-login"],
                "allowed_paths": [],
                "state": "queued"
            }),
        );
        let mut request = work_item.request();
        request.query = Some(query.to_string());
        let (response, _) = host.fetch(&request, 2_000);
        Ok::<_, serde_json::Error>(response)
    };

    assert_eq!(post("state=done", "wi-named")?.status, 201);
    assert_eq!(post("state=%63hecking", "wi-escaped")?.status, 201);
    assert_eq!(post("", "wi-unnamed")?.status, 201);
    let refused = post("state=nowhere", "wi-nowhere")?;
    assert_eq!(refused.status, 422);
    let body: Value = serde_json::from_str(&refused.body)?;
    assert_eq!(body["error"], "\"nowhere\" is not a state the sto has");

    let (response, _) = host.fetch(&Request::get("/held"), 2_000);
    assert_eq!(response.status, 200);
    let held: Vec<AsItStands> = serde_json::from_str(&response.body)?;
    let mut states: Vec<(String, Value)> = held
        .into_iter()
        .map(|one| (one.id, Value::String(one.state)))
        .collect();
    states.sort_by(|a, b| a.0.cmp(&b.0));
    // Held under the IDs the store handed out, in the order posted. Sent
    // to no state: placed at the start, `queued`, where `work` is started.
    assert_eq!(
        states,
        [
            ("1".to_string(), json!("done")),
            ("2".to_string(), json!("checking")),
            ("3".to_string(), json!("queued")),
        ]
    );
    Ok(())
}

/// **`STOE-entry`** / **`STOE-start`** / **`STOE-http-held`.** On the
/// Worker a post needs no `type`, and its type is not read: a record
/// posted with none, or with one the sto was never told of, is placed at
/// the start as a work item is (R13). `GET /held` serves every record the
/// sto holds, each as it stands, with its ID and its state;
/// `GET /held/{anything}` is 404.
#[test]
fn stoe_http_held_serves_every_record_and_a_post_needs_no_type() -> Result<(), Box<dyn Error>> {
    let config = Config::read(DEV, "https://sto.test");
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let mut held_as = Vec::new();
    for (id, record_type) in [
        ("wi-typed", "work-item"),
        ("wi-untyped", ""),
        ("wi-weather", "weather"),
    ] {
        let work_item = carrying(
            Post::new(id),
            json!({ "id": id, "kind": "fix", "red_tests": ["weave-login"], "allowed_paths": [] }),
        );
        let mut work_item = work_item;
        if !record_type.is_empty() {
            work_item.record["type"] = json!(record_type);
        }
        let (response, _) = host.fetch(&work_item.request(), 2_000);
        assert_eq!(response.status, 201, "{id}: {}", response.body);
        held_as.push(serde_json::from_str::<Value>(&response.body)?["id"].clone());
    }
    // Each reply is the ID the store handed out for the record.
    assert_eq!(held_as, [json!("1"), json!("2"), json!("3")]);

    let (response, _) = host.fetch(&Request::get("/held"), 2_000);
    assert_eq!(response.status, 200);
    let held: Vec<AsItStands> = serde_json::from_str(&response.body)?;
    let mut states: Vec<(String, Value)> = held
        .into_iter()
        .map(|one| (one.id, Value::String(one.state)))
        .collect();
    states.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        states,
        [
            ("1".to_string(), json!("queued")),
            ("2".to_string(), json!("queued")),
            ("3".to_string(), json!("queued")),
        ]
    );
    for by_type in ["/held/work-item", "/held/weather", "/held/anything"] {
        let (response, _) = host.fetch(&Request::get(by_type), 2_000);
        assert_eq!(response.status, 404, "{by_type}");
    }
    Ok(())
}

/// **Decision 0025, point 7.** On the Worker, a record ID that is not
/// UTF-8 once its escapes are read is 400, in words, and was 404 before
/// the owner chose (2026-12-11): "400 - it's an \"i don't get you\",
/// right?"
#[test]
fn stoe_http_a_record_id_not_utf8_is_400_on_the_worker() -> Result<(), Box<dyn Error>> {
    let config = Config::read(DEV, "https://sto.test");
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let (response, _) = host.fetch(&Request::get("/records/%E2%82"), 2_000);
    assert_eq!(
        (
            response.status,
            response.content_type,
            response.body.as_str()
        ),
        (
            400,
            Some("text/plain; charset=utf-8"),
            "Failed to read the record ID in the path: %E2%82 is not UTF-8 once its escapes are read"
        )
    );
    Ok(())
}
