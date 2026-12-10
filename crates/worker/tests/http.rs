//! What a request asks, read with no Worker type in reach.
//!
//! **`LOOM-http-manifest`**, **`LOOM-http-held`**, **`LOOM-http-submit`.**
//! The replies to these requests are compared with the native host's in
//! `native.rs`; here are the corners of reading one.

mod support;

use std::error::Error;

use loom_engine::AsItStands;
use loom_worker::host::{Config, Host};
use loom_worker::http::{Request, Response, Route, route};
use serde_json::{Value, json};

use support::{Post, Sqlite, carrying};

fn get(target: &str) -> Result<Route, Response> {
    route(&Request::get(target))
}

fn status(routed: Result<Route, Response>) -> Option<u16> {
    routed.err().map(|response| response.status)
}

/// **`LOOM-no-produce`.** Nothing produced is served: a path under
/// `/records/` deeper than one segment is a path the loom does not serve,
/// whatever the method or the query. **Decision 0025, point 7.** One
/// segment is a record's ID, percent-decoded, read with `GET` or `HEAD`
/// only: whether a record is held under it is the host's to say.
#[test]
fn looms_no_produce_records_by_type_is_not_served() {
    for target in [
        "/records/lease/w1",
        "/records/lease/w1?since=42",
        "/records/",
    ] {
        assert_eq!(status(get(target)), Some(404), "{target}");
    }
    let record = |id: &str| Ok(Route::Record { id: id.to_string() });
    assert_eq!(get("/records/lease"), record("lease"));
    assert_eq!(get("/records/a%2Db?since=42"), record("a-b"));
    let mut put = Request::get("/records/lease");
    put.method = "PUT".to_string();
    assert_eq!(status(route(&put)), Some(405));
}

/// **`LOOM-http-held`.** What a loom holds is read whole, at `/held`, and
/// with no `since`: a query string is not read. `/held/{anything}` is a
/// path the loom does not serve: there is no record type to ask by.
#[test]
fn looms_http_held_is_every_record_and_not_by_type() {
    assert_eq!(get("/held"), Ok(Route::Held));
    assert_eq!(get("/held?since=42"), Ok(Route::Held));
    assert_eq!(status(get("/held/")), Some(404));
    assert_eq!(status(get("/held/lease")), Some(404));
    assert_eq!(status(get("/held/work%2Ditem")), Some(404));
    assert_eq!(status(get("/held/lease/w1")), Some(404));
}

#[test]
fn looms_http_manifest_and_held_take_head_as_get() {
    let head = |path: &str| {
        let mut request = Request::get(path);
        request.method = "HEAD".to_string();
        route(&request)
    };

    assert_eq!(head("/.well-known/loom.json"), Ok(Route::Manifest));
    assert_eq!(head("/held"), Ok(Route::Held));
    assert_eq!(
        head("/records/7"),
        Ok(Route::Record {
            id: "7".to_string()
        })
    );
}

#[test]
fn looms_http_submit_reads_json_of_any_json_kind() -> Result<(), serde_json::Error> {
    let posted = Post::new("w1");
    let typed = |content_type: Option<&str>| {
        let mut request = posted.request();
        request.content_type = content_type.map(str::to_string);
        Ok::<_, serde_json::Error>(route(&request))
    };

    let taken = Ok(Route::Submit {
        body: posted.record.clone(),
        key: Some(posted.key()),
        state: None,
    });
    assert_eq!(typed(Some("application/json"))?, taken);
    assert_eq!(typed(Some("Application/JSON; charset=utf-8"))?, taken);
    assert_eq!(typed(Some("application/cloudevents+json"))?, taken);
    assert_eq!(status(typed(Some("text/json"))?), Some(415));
    assert_eq!(status(typed(Some("application/jsonl"))?), Some(415));
    assert_eq!(status(typed(None)?), Some(415));
    Ok(())
}

#[test]
fn looms_http_method_a_path_does_not_take_is_405_and_says_which_it_does() {
    let allowed = |method: &str, path: &str| {
        let mut request = Request::get(path);
        request.method = method.to_string();
        route(&request).err().map(|response| {
            (
                response.status,
                response.allow,
                response.content_type,
                response.body,
            )
        })
    };
    let refused = |allow| Some((405, Some(allow), None, String::new()));

    assert_eq!(
        allowed("POST", "/.well-known/loom.json"),
        refused("GET,HEAD")
    );
    assert_eq!(allowed("GET", "/records"), refused("POST"));
    assert_eq!(allowed("POST", "/held"), refused("GET,HEAD"));
    assert_eq!(
        allowed("PUT", "/nowhere"),
        Some((404, None, None, String::new()))
    );
}

/// **`LOOM-side-channel`** / **`LOOM-http-submit`.** The state a post
/// names is read from its query string, as the native host reads one:
/// percent-decoded, `+` a space, the last of two, and none when it names
/// none.
#[test]
fn looms_side_channel_a_post_names_its_state_in_the_query() -> Result<(), serde_json::Error> {
    let posted = Post::new("w1");
    let sent = |query: Option<&str>| {
        let mut request = posted.request();
        request.query = query.map(str::to_string);
        Ok::<_, serde_json::Error>(route(&request))
    };
    let to = |state: Option<&str>| {
        Ok(Route::Submit {
            body: posted.record.clone(),
            key: Some(posted.key()),
            state: state.map(str::to_string),
        })
    };

    assert_eq!(sent(None)?, to(None));
    assert_eq!(sent(Some(""))?, to(None));
    assert_eq!(sent(Some("since=4&other"))?, to(None));
    assert_eq!(sent(Some("state=admitted"))?, to(Some("admitted")));
    assert_eq!(sent(Some("x=1&%73tate=%63hecking"))?, to(Some("checking")));
    assert_eq!(sent(Some("state=a+b"))?, to(Some("a b")));
    assert_eq!(sent(Some("state=a&state=b"))?, to(Some("b")));
    assert_eq!(sent(Some("state"))?, to(Some("")));
    Ok(())
}

/// The dev example's definition: what a Worker is handed as its
/// `DEFINITION`.
const DEV: &str = include_str!("../../../examples/definitions/dev.json");

/// **`LOOM-side-channel`** / **`LOOM-http-submit`.** On the Worker, a post
/// with `?state=` lands in that state; a post with none lands at the
/// start; a post to a state the loom does not have is 422, names the
/// state, and nothing is held for it. A record placed where the dev
/// example runs a command stays there until the command is said to end.
#[test]
fn looms_side_channel_a_post_lands_in_the_state_it_names() -> Result<(), Box<dyn Error>> {
    let config = Config::read(DEV, "https://loom.test");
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
    assert_eq!(body["error"], "\"nowhere\" is not a state the loom has");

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

/// **`LOOM-entry`** / **`LOOM-start`** / **`LOOM-http-held`.** On the
/// Worker a post needs no `type`, and its type is not read: a record
/// posted with none, or with one the loom was never told of, is placed at
/// the start as a work item is (R13). `GET /held` serves every record the
/// loom holds, each as it stands, with its ID and its state;
/// `GET /held/{anything}` is 404.
#[test]
fn looms_http_held_serves_every_record_and_a_post_needs_no_type() -> Result<(), Box<dyn Error>> {
    let config = Config::read(DEV, "https://loom.test");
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
