//! What a request asks, and how one is refused, read once for every host.
//!
//! **`STOL-http-manifest`**, **`STOL-http-held`**, **`STOL-http-submit`.**
//! Decision 0035, point 4: the path, the method, the content type and the
//! status of each refusal are decided here, for the laptop and the Worker
//! alike. One test below for each status [`route`] gives.

use serde_json::{Value, json};
use stol_host::request::{BODY_LIMIT, Request, Response, Route, route};

fn get(target: &str) -> Result<Route, Response> {
    route(&Request::get(target))
}

fn status(routed: Result<Route, Response>) -> Option<u16> {
    routed.err().map(|response| response.status)
}

/// `request` with its method made `method`.
fn with_method(method: &str, mut request: Request) -> Request {
    request.method = method.to_string();
    request
}

/// A post of `{"id": "w1"}` with the key `"w1"`.
fn posted() -> (Request, Value) {
    let record = json!({ "id": "w1" });
    let mut request = Request::post("/records", record.to_string());
    request.idempotency_key = Some("\"w1\"".to_string());
    (request, record)
}

/// The route a post of `record` with the key `"w1"`, to `state`, is.
fn submit(record: &Value, state: Option<&str>) -> Result<Route, Response> {
    Ok(Route::Submit {
        body: record.clone(),
        key: Some("\"w1\"".to_string()),
        state: state.map(str::to_string),
    })
}

/// **`STOL-http-manifest`** / **`STOL-http-held`** / **decision 0025.**
/// What a stol serves is read as what it asks: its manifest, its health,
/// what it holds, a record by its ID, and a post.
#[test]
fn stol_http_each_path_a_stol_serves_is_read() {
    assert_eq!(get("/.well-known/stol.json"), Ok(Route::Manifest));
    assert_eq!(get("/health"), Ok(Route::Health));
    assert_eq!(get("/records"), Ok(Route::Records { state: None }));
    assert_eq!(get("/records/7"), Ok(Route::Record { id: "7".into() }));
    let (request, record) = posted();
    assert_eq!(route(&request), submit(&record, None));
}

/// **`STOL-no-produce`.** 404: nothing produced is served: a path under
/// `/records/` deeper than one segment is a path the stol does not serve,
/// whatever the method or the query. A path no stol serves is 404 whatever
/// the method, with no body and no `Allow`. **Decision 0025, point 7.**
/// One segment is a record's ID, percent-decoded: whether a record is held
/// under it is the host's to say.
#[test]
fn stol_no_produce_a_path_not_served_is_404() {
    for target in [
        "/records/lease/w1",
        "/records/lease/w1?since=42",
        "/records/",
        "/",
        "/notify",
    ] {
        assert_eq!(status(get(target)), Some(404), "{target}");
    }
    let record = |id: &str| Ok(Route::Record { id: id.to_string() });
    assert_eq!(get("/records/lease"), record("lease"));
    assert_eq!(get("/records/a%2Db?since=42"), record("a-b"));
    assert_eq!(
        route(&with_method("PUT", Request::get("/nowhere"))),
        Err(Response::empty(404, None))
    );
}

/// **`STOL-http-held`** (decision 0044). What a stol holds is read at
/// `/records`: whole, or by the `state` its query names, read as a post's
/// is; nothing else of a query is read. `/held` is gone: it is a path the
/// stol does not serve, as any other.
#[test]
fn stol_http_held_is_every_record_or_those_of_one_state() {
    let records = |state: Option<&str>| {
        Ok(Route::Records {
            state: state.map(str::to_string),
        })
    };
    assert_eq!(get("/records"), records(None));
    assert_eq!(get("/records?since=42"), records(None));
    assert_eq!(
        get("/records?state=in%20review"),
        records(Some("in review"))
    );
    assert_eq!(get("/records?state=a&state=b"), records(Some("b")));
    assert_eq!(get("/held"), Err(Response::empty(404, None)));
    assert_eq!(status(get("/held/lease")), Some(404));
    assert_eq!(status(get("/records/")), Some(404));
    assert_eq!(status(get("/records/lease/w1")), Some(404));
}

/// **`STOL-patch`** / **`STOL-delete`** (decision 0044). A patch of JSON
/// to a record is read with its body, refused as a post is when it is not
/// JSON, is too long or does not parse; a delete is read with none. The
/// weave is read at `/weave`.
#[test]
fn stol_patch_a_patch_a_delete_and_the_weave_are_read() {
    let patch = Request::patch("/records/a%2Db", r#"{"answer":42}"#);
    assert_eq!(
        route(&patch),
        Ok(Route::Patch {
            id: "a-b".to_string(),
            body: json!({ "answer": 42 }),
        })
    );
    let merge = Request {
        content_type: Some("application/merge-patch+json".to_string()),
        ..patch.clone()
    };
    assert!(route(&merge).is_ok());
    let text = Request {
        content_type: Some("text/plain".to_string()),
        ..patch.clone()
    };
    assert_eq!(status(route(&text)), Some(415));
    let long = Request::patch("/records/7", vec![b' '; BODY_LIMIT + 1]);
    assert_eq!(route(&long), Err(Response::too_large()));
    assert_eq!(status(route(&Request::patch("/records/7", "{"))), Some(400));
    assert_eq!(
        status(route(&Request::patch("/records/%FF", "{}"))),
        Some(400)
    );

    assert_eq!(
        route(&Request::delete("/records/7")),
        Ok(Route::Delete {
            id: "7".to_string()
        })
    );
    assert_eq!(status(route(&Request::delete("/records/%FF"))), Some(400));
    assert_eq!(get("/weave"), Ok(Route::Weave));
}

#[test]
fn stol_http_manifest_and_held_take_head_as_get() {
    let head = |path: &str| route(&with_method("HEAD", Request::get(path)));

    assert_eq!(head("/.well-known/stol.json"), Ok(Route::Manifest));
    assert_eq!(head("/health"), Ok(Route::Health));
    assert_eq!(head("/records"), Ok(Route::Records { state: None }));
    assert_eq!(head("/records/7"), Ok(Route::Record { id: "7".into() }));
}

/// 405: a method a path does not take, with the `Allow` the path does
/// take, and no body.
#[test]
fn stol_http_method_a_path_does_not_take_is_405_and_says_which_it_does() {
    let allowed = |method: &str, path: &str| {
        route(&with_method(method, Request::get(path)))
            .err()
            .map(|response| {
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
        allowed("POST", "/.well-known/stol.json"),
        refused("GET,HEAD")
    );
    assert_eq!(allowed("PUT", "/records"), refused("GET,HEAD,POST"));
    assert_eq!(allowed("DELETE", "/records"), refused("GET,HEAD,POST"));
    assert_eq!(allowed("POST", "/weave"), refused("GET,HEAD"));
    assert_eq!(allowed("DELETE", "/health"), refused("GET,HEAD"));
    assert_eq!(
        allowed("PUT", "/records/lease"),
        refused("GET,HEAD,PATCH,DELETE")
    );
    assert_eq!(
        allowed("POST", "/records/lease"),
        refused("GET,HEAD,PATCH,DELETE")
    );
}

/// **`STOL-http-submit`.** 415: a post that does not say its body is JSON,
/// in words. JSON of any kind is read: `application/json` or
/// `application/<anything>+json`, whatever parameters follow.
#[test]
fn stol_http_submit_a_post_not_json_is_415() {
    let (request, record) = posted();
    let typed = |content_type: Option<&str>| {
        let mut request = request.clone();
        request.content_type = content_type.map(str::to_string);
        route(&request)
    };

    assert_eq!(typed(Some("application/json")), submit(&record, None));
    assert_eq!(
        typed(Some("Application/JSON; charset=utf-8")),
        submit(&record, None)
    );
    assert_eq!(
        typed(Some("application/cloudevents+json")),
        submit(&record, None)
    );
    for content_type in [Some("text/json"), Some("application/jsonl"), None] {
        assert_eq!(
            typed(content_type),
            Err(Response::text(
                415,
                "Expected request with `Content-Type: application/json`".to_string()
            )),
            "{content_type:?}"
        );
    }
}

/// **`STOL-http-submit`** / finding 129. 413: a post of JSON whose body is
/// past [`BODY_LIMIT`], 2 MiB, before any of it is read as JSON, in the
/// words every place says it with; one of the limit exactly is read. One
/// not said to be JSON is 415 whatever its length.
#[test]
fn stol_http_submit_a_post_past_the_limit_is_413() {
    let at_limit = |extra: usize| {
        let body = format!("\"{}\"", "x".repeat(BODY_LIMIT + extra - 2));
        Request::post("/records", body)
    };
    assert_eq!(BODY_LIMIT, 2 * 1024 * 1024);
    assert!(route(&at_limit(0)).is_ok());
    assert_eq!(route(&at_limit(1)), Err(Response::too_large()));
    assert_eq!(
        Response::too_large(),
        Response::text(
            413,
            "Failed to buffer the request body: length limit exceeded".to_string()
        )
    );
    let mut untyped = at_limit(1);
    untyped.content_type = Some("text/plain".to_string());
    assert_eq!(status(route(&untyped)), Some(415));
}

/// **`STOL-http-submit`.** 400: a post said to be JSON that does not parse,
/// in words, the JSON reader's own after the colon.
#[test]
fn stol_http_submit_json_that_does_not_parse_is_400() {
    for body in ["{", "", "{\"id\": }"] {
        let refused = route(&Request::post("/records", body)).err();
        let said = refused.as_ref().map(|response| {
            let (words, _) = response.body.split_at(
                response
                    .body
                    .find(": ")
                    .map_or(response.body.len(), |at| at + 2),
            );
            (response.status, response.content_type, words.to_string())
        });
        assert_eq!(
            said,
            Some((
                400,
                Some("text/plain; charset=utf-8"),
                "Failed to parse the request body as JSON: ".to_string()
            )),
            "{body:?}"
        );
    }
}

/// **Decision 0025, point 7.** 400: a record ID that is not UTF-8 once
/// its escapes are read is not understood, in words that say where. The
/// owner, 2026-12-11: "400 - it's an \"i don't get you\", right?" A
/// method the path does not take is still 405.
#[test]
fn stol_http_record_id_not_utf8_is_400() {
    assert_eq!(
        get("/records/%E2%82"),
        Err(Response::text(
            400,
            "Failed to read the record ID in the path: %E2%82 is not UTF-8 once its escapes are read"
                .to_string()
        ))
    );
    assert_eq!(status(get("/records/a%E2%82b?since=1")), Some(400));
    assert_eq!(
        status(route(&with_method("PUT", Request::get("/records/%E2%82")))),
        Some(405)
    );
    assert_eq!(
        get("/records/%E2%82%AC"),
        Ok(Route::Record {
            id: "\u{20ac}".into()
        })
    );
    assert_eq!(get("/records/%ZZ"), Ok(Route::Record { id: "%ZZ".into() }));
}

/// **`STOL-side-channel`** / **`STOL-http-submit`.** The state a post
/// names is read from its query string, as a query is read: percent-decoded,
/// `+` a space, the last of two, and none when it names none.
#[test]
fn stol_side_channel_a_post_names_its_state_in_the_query() {
    let (request, record) = posted();
    let sent = |query: Option<&str>| {
        let mut request = request.clone();
        request.query = query.map(str::to_string);
        route(&request)
    };

    assert_eq!(sent(None), submit(&record, None));
    assert_eq!(sent(Some("")), submit(&record, None));
    assert_eq!(sent(Some("since=4&other")), submit(&record, None));
    assert_eq!(
        sent(Some("state=admitted")),
        submit(&record, Some("admitted"))
    );
    assert_eq!(
        sent(Some("x=1&%73tate=%63hecking")),
        submit(&record, Some("checking"))
    );
    assert_eq!(sent(Some("state=a+b")), submit(&record, Some("a b")));
    assert_eq!(sent(Some("state=a&state=b")), submit(&record, Some("b")));
    assert_eq!(sent(Some("state")), submit(&record, Some("")));
    assert_eq!(sent(Some("state=%E2%82")), submit(&record, Some("%E2%82")));
}
