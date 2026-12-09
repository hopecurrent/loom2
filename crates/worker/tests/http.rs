//! What a request asks, read with no Worker type in reach.
//!
//! **`LOOM-http-manifest`**, **`LOOM-http-poll`**, **`LOOM-http-submit`.**
//! The answers to these requests are compared with the native host's in
//! `native.rs`; here are the corners of reading one.

mod support;

use loom_worker::http::{Request, Response, Route, route};

use support::envelope;

fn poll(target: &str) -> Result<Route, Response> {
    route(&Request::get(target))
}

fn polled(record_type: &str, since: u64) -> Result<Route, Response> {
    Ok(Route::Poll {
        record_type: record_type.to_string(),
        since,
    })
}

fn status(routed: Result<Route, Response>) -> Option<u16> {
    routed.err().map(|response| response.status)
}

#[test]
fn looms_http_poll_reads_the_type_and_since() {
    assert_eq!(poll("/records/lease"), polled("lease", 0));
    assert_eq!(poll("/records/lease?since=42"), polled("lease", 42));
    assert_eq!(
        poll("/records/lease?other=1&since=42&x"),
        polled("lease", 42)
    );
    assert_eq!(poll("/records/lease?since=1&since=2"), polled("lease", 2));
    assert_eq!(poll("/records/lease?"), polled("lease", 0));
    assert_eq!(status(poll("/records/lease?since=-1")), Some(400));
    assert_eq!(status(poll("/records/lease?since=")), Some(400));
}

#[test]
fn looms_http_poll_reads_an_escaped_type() {
    assert_eq!(poll("/records/work%2Ditem"), polled("work-item", 0));
    assert_eq!(poll("/records/caf%C3%A9"), polled("café", 0));
    // An escape that is not one, and bytes that are not text, are left.
    assert_eq!(poll("/records/100%"), polled("100%", 0));
    assert_eq!(poll("/records/%zz"), polled("%zz", 0));
    assert_eq!(poll("/records/%ff"), polled("%ff", 0));
}

/// What a loom holds is read by type, escaped as a poll is, and with no
/// `since`: a query string is not read.
#[test]
fn looms_http_held_reads_the_type() {
    let held = |record_type: &str| Ok(Route::Held(record_type.to_string()));
    assert_eq!(poll("/held/lease"), held("lease"));
    assert_eq!(poll("/held/lease?since=42"), held("lease"));
    assert_eq!(poll("/held/work%2Ditem"), held("work-item"));
    assert_eq!(status(poll("/held")), Some(404));
    assert_eq!(status(poll("/held/")), Some(404));
    assert_eq!(status(poll("/held/lease/w1")), Some(404));
}

#[test]
fn looms_http_manifest_and_poll_answer_head_as_get() {
    let head = |path: &str| {
        let mut request = Request::get(path);
        request.method = "HEAD".to_string();
        route(&request)
    };

    assert_eq!(head("/.well-known/loom.json"), Ok(Route::Manifest));
    assert_eq!(head("/records/lease"), polled("lease", 0));
}

#[test]
fn looms_http_submit_reads_json_of_any_json_kind() -> Result<(), serde_json::Error> {
    let posted = envelope("w1", "work-item", 1_000, &[]);
    let typed = |content_type: Option<&str>| {
        let mut request = Request::post("/records", serde_json::to_vec(&posted)?);
        request.content_type = content_type.map(str::to_string);
        Ok::<_, serde_json::Error>(route(&request))
    };

    let taken = Ok(Route::Submit(posted.clone()));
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
    assert_eq!(allowed("PUT", "/records/lease"), refused("GET,HEAD"));
    assert_eq!(allowed("POST", "/held/lease"), refused("GET,HEAD"));
    assert_eq!(
        allowed("PUT", "/nowhere"),
        Some((404, None, None, String::new()))
    );
}
