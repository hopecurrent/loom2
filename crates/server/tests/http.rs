//! The HTTP surface a stol is served on: its manifest, submitting and
//! holding, over a real listener on port 0 (`STOL-http-manifest`,
//! `STOL-http-held`, `STOL-http-submit`).

mod example;
mod support;

use std::error::Error;

use axum::http::StatusCode;
use serde_json::Value;
use stol_host::AsItStands;
use stol_server::command::Leaves;
use stol_server::http::{MANIFEST_PATH, RECORDS_PATH, SubmitError};
use stol_server::stol::{self, HostConfig, RunningStol};
use stol_server::threading;
use support::Failing;

type TestResult = Result<(), Box<dyn Error>>;

/// What the dev example's stol is told here: its two commands run until the
/// stol stops, so a record placed where one runs stays there.
fn config() -> HostConfig {
    HostConfig {
        leaves: Leaves::none()
            .with("work", "sleep 600")
            .with("check", "sleep 600"),
        ..HostConfig::default()
    }
}

/// The dev example's stol on `127.0.0.1:0`, its records in memory: the
/// laptop's host, axum and all, as `stol` runs it (decision 0035, point 2).
async fn start() -> Result<RunningStol, Box<dyn Error>> {
    Ok(threading::start_at(&example::path("dev"), ("127.0.0.1", 0), None, config()).await?)
}

/// The records the stol at `base` holds, as `GET /records` serves them.
async fn held(base: &str) -> Result<Vec<AsItStands>, Box<dyn Error>> {
    Ok(reqwest::get(format!("{base}{RECORDS_PATH}"))
        .await?
        .json()
        .await?)
}

/// A work item, `id`, as the dev example's stol reads one.
fn work_item(id: &str) -> serde_json::Value {
    example::work_item(id, "fix", &["weave-login"], &[])
}

// -----------------------------------------------------------------------
// **`STOL-manifest`** / **`STOL-http-manifest`.** `GET
// /.well-known/stol.json` returns the manifest with name, id and endpoint.
// -----------------------------------------------------------------------

#[tokio::test]
async fn stol_http_manifest_returns_200_with_every_manifest_field() -> TestResult {
    let stol = start().await?;

    let response = reqwest::Client::new()
        .get(format!("{}{MANIFEST_PATH}", stol.base_url()))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);

    let manifest: Value = serde_json::from_str(&response.text().await?)?;
    assert_eq!(manifest["name"], "dev");
    assert_eq!(manifest["id"], format!("dev::{}", stol.base_url()));
    assert_eq!(manifest["endpoint"], stol.base_url());
    stol.shutdown().await;
    Ok(())
}

/// **`STOL-http-held`.** `GET /records` replies to a store that cannot be read
/// with 500 and the JSON error body a refused submit gets, in the store's
/// words.
#[tokio::test]
async fn stol_http_held_a_store_that_cannot_be_read_replies_500() -> TestResult {
    let parts = example::weave("dev")?
        .parts("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    let stol = stol::start_at(("127.0.0.1", 0), parts, Failing::unreadable(), config()).await?;
    let response = reqwest::Client::new()
        .get(format!("{}{RECORDS_PATH}", stol.base_url()))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 500);

    let body: Value = serde_json::from_str(&response.text().await?)?;
    assert_eq!(
        body.get("error").and_then(|error| error.as_str()),
        Some("the disk failed")
    );
    stol.shutdown().await;
    Ok(())
}

// -----------------------------------------------------------------------
// **`STOL-http-submit`.** `POST /records` ingests the record that is its
// body, replies 201 with its ID, and keeps only one copy of a post whose
// `Idempotency-Key` it was sent before (`STOL-arrival`).
// -----------------------------------------------------------------------

#[tokio::test]
async fn stol_http_submit_returns_201_and_duplicate_id_is_idempotent() -> TestResult {
    let stol = start().await?;
    let client = reqwest::Client::new();
    let body = serde_json::to_vec(&work_item("ev-001"))?;

    for _ in 0..2 {
        let response = client
            .post(format!("{}{RECORDS_PATH}", stol.base_url()))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("Idempotency-Key", r#""ev-001""#)
            .body(body.clone())
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 201);

        // The ID the store handed out, both times.
        let submitted: Value = serde_json::from_str(&response.text().await?)?;
        assert_eq!(submitted.get("id").and_then(|id| id.as_str()), Some("1"));
    }

    let kept = held(stol.base_url()).await?;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, "1");
    stol.shutdown().await;
    Ok(())
}

/// A stol that was posted nothing holds nothing.
#[tokio::test]
async fn stol_http_a_stol_posted_nothing_holds_nothing() -> TestResult {
    let stol = start().await?;
    let response = reqwest::Client::new()
        .get(format!("{}{RECORDS_PATH}", stol.base_url()))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);
    let held: Vec<AsItStands> = serde_json::from_str(&response.text().await?)?;
    assert!(held.is_empty());
    stol.shutdown().await;
    Ok(())
}

// -----------------------------------------------------------------------
// **`STOL-http-submit`.** A shape error replies with 400 and says what is
// wrong.
// -----------------------------------------------------------------------

#[test]
fn stol_http_submit_shape_error_is_400_and_says_what_is_wrong() {
    let error = SubmitError::Shape {
        message: "invalid record".into(),
    };

    assert_eq!(error.status(), StatusCode::BAD_REQUEST.as_u16());
    assert_eq!(error.to_string(), "invalid record");
}

// -----------------------------------------------------------------------
// **`STOL-http-submit`.** A gate error replies with 422 and carries the gate's
// message.
// -----------------------------------------------------------------------

#[test]
fn stol_http_submit_gate_error_is_422_and_carries_the_message() {
    let error = SubmitError::Gate {
        message: "tests are red".into(),
    };

    assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY.as_u16());
    assert_eq!(error.to_string(), "tests are red");
}

// **`STOL-http-submit`.** A body that is not a JSON object, or an
// `Idempotency-Key` that is not a Structured Field String, is refused as
// malformed: 400, and the body says what is wrong in words. The gate is
// never asked (decision 0025, the standing rule).
// -----------------------------------------------------------------------

/// POST `body` with `key` and check it is refused as a shape error saying
/// `said`, with nothing stored.
async fn assert_shape_refusal(body: &str, key: Option<&str>, said: &str) -> TestResult {
    let stol = start().await?;

    let mut request = reqwest::Client::new()
        .post(format!("{}{RECORDS_PATH}", stol.base_url()))
        .header(reqwest::header::CONTENT_TYPE, "application/json");
    if let Some(key) = key {
        request = request.header("Idempotency-Key", key);
    }
    let response = request.body(body.to_string()).send().await?;

    assert_eq!(response.status().as_u16(), 400);
    let body: serde_json::Value = serde_json::from_str(&response.text().await?)?;
    assert_eq!(
        body.get("error").and_then(|error| error.as_str()),
        Some(said)
    );

    assert!(held(stol.base_url()).await?.is_empty());
    stol.shutdown().await;
    Ok(())
}

/// **`STOL-http-submit`.** A body that is not a JSON object is refused,
/// in words.
#[tokio::test]
async fn stol_http_submit_a_body_not_an_object_replies_400_in_words() -> TestResult {
    let said = "the body is the record, and a record is a JSON object, not";
    for (body, kind) in [
        ("7", "a number"),
        ("[]", "an array"),
        (r#""w""#, "a string"),
        ("true", "a boolean"),
        ("null", "null"),
    ] {
        assert_shape_refusal(body, None, &format!("{said} {kind}")).await?;
    }
    Ok(())
}

/// **`STOL-arrival`.** An `Idempotency-Key` that is not a Structured Field
/// String is refused, in words: the weave makes it one.
#[tokio::test]
async fn stol_http_submit_a_key_not_a_string_replies_400_in_words() -> TestResult {
    let said =
        r#"Idempotency-Key is a string in double quotes, as Idempotency-Key: "8e03978e", not"#;
    for key in ["ev-001", r#""ev-001"#, r#""a\b""#, "\"a\tb\""] {
        assert_shape_refusal("{}", Some(key), &format!("{said} {key}")).await?;
    }
    Ok(())
}

// -----------------------------------------------------------------------
// A path the router does not serve replies with 404.
// -----------------------------------------------------------------------

#[tokio::test]
async fn stol_http_unknown_path_returns_404() -> TestResult {
    let stol = start().await?;
    let response = reqwest::Client::new()
        .get(format!("{}/not-a-stol-path", stol.base_url()))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 404);
    stol.shutdown().await;
    Ok(())
}

// -----------------------------------------------------------------------
// **`STOL-side-channel`** / **`STOL-http-submit`.** A sender names the
// state a record is placed in with `?state=`.
// -----------------------------------------------------------------------

/// **`STOL-side-channel`** / **`STOL-http-submit`.** On the native host, a
/// post with `?state=` lands in that state, its value percent-decoded; a
/// post with none lands at the start; a post to a state the stol does not
/// have is 422, names the state, and nothing is held for it. The dev
/// example's two commands here run until the stol stops, so a record placed
/// where one runs stays there.
#[tokio::test]
async fn stol_side_channel_a_post_lands_in_the_state_it_names() -> TestResult {
    let stol = start().await?;
    let client = reqwest::Client::new();
    let post = |query: &str, id: &str| {
        client
            .post(format!("{}{RECORDS_PATH}{query}", stol.base_url()))
            .json(&work_item(id))
            .send()
    };

    assert_eq!(
        post("?state=done", "wi-named").await?.status().as_u16(),
        201
    );
    assert_eq!(
        post("?state=%63hecking", "wi-escaped")
            .await?
            .status()
            .as_u16(),
        201
    );
    assert_eq!(post("", "wi-unnamed").await?.status().as_u16(), 201);
    let refused = post("?state=nowhere", "wi-nowhere").await?;
    assert_eq!(refused.status().as_u16(), 422);
    let body: serde_json::Value = refused.json().await?;
    assert_eq!(body["error"], "\"nowhere\" is not a state the stol has");

    let held: Vec<AsItStands> = client
        .get(format!("{}{RECORDS_PATH}", stol.base_url()))
        .send()
        .await?
        .json()
        .await?;
    let mut states: Vec<(String, String)> = held
        .iter()
        .map(|one| (one.id.clone(), one.state.clone()))
        .collect();
    states.sort();
    // Held under the IDs the store handed out, in the order posted. Sent
    // to no state: placed at the start, `queued`, where `work` runs.
    assert_eq!(
        states,
        [
            ("1".to_string(), "done".to_string()),
            ("2".to_string(), "checking".to_string()),
            ("3".to_string(), "queued".to_string()),
        ]
    );
    stol.shutdown().await;
    Ok(())
}

/// **`STOL-entry`** / **`STOL-start`** / **`STOL-http-held`.** On the
/// native host a post needs no `type`, and its type is not read: a record
/// posted with none, or with one the stol was never told of, is placed at
/// the start as a work item is (R13). `GET /records` serves every record the
/// stol holds, each as it stands, with its ID and its state.
/// **`STOL-no-produce`.** Nothing produced is served, by type or otherwise:
/// `GET /records/{a type}` asks for the record held under that ID, and is
/// 404 when none is.
#[tokio::test]
async fn stol_http_held_serves_every_record_and_a_post_needs_no_type() -> TestResult {
    let stol = start().await?;
    let client = reqwest::Client::new();
    let base = stol.base_url();
    let mut typed = work_item("wi-typed");
    typed["type"] = "work-item".into();
    let mut weather = work_item("wi-weather");
    weather["type"] = "weather".into();
    for (record, id) in [(typed, "1"), (work_item("wi-untyped"), "2"), (weather, "3")] {
        let posted = client
            .post(format!("{base}{RECORDS_PATH}"))
            .json(&record)
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201, "{}", record["id"]);
        // The reply is the ID the store handed out for the record.
        let reply: serde_json::Value = posted.json().await?;
        assert_eq!(reply, serde_json::json!({ "id": id }));
    }

    let held: Vec<AsItStands> = client
        .get(format!("{base}{RECORDS_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    let mut states: Vec<(String, String)> = held
        .iter()
        .map(|one| (one.id.clone(), one.state.clone()))
        .collect();
    states.sort();
    assert_eq!(
        states,
        [
            ("1".to_string(), "queued".to_string()),
            ("2".to_string(), "queued".to_string()),
            ("3".to_string(), "queued".to_string()),
        ]
    );
    for by_type in ["work-item", "weather", "anything"] {
        let response = client
            .get(format!("{base}{RECORDS_PATH}/{by_type}"))
            .send()
            .await?;
        assert_eq!(response.status().as_u16(), 404, "{by_type}");
        let response = client
            .get(format!("{base}{RECORDS_PATH}/{by_type}?since=0"))
            .send()
            .await?;
        assert_eq!(response.status().as_u16(), 404, "{by_type}");
    }
    stol.shutdown().await;
    Ok(())
}

// -----------------------------------------------------------------------
// **Decision 0035, point 4.** The laptop reads a request as every host
// does: `stol-host`'s `route` decides 404, 405, 415 and 400, and axum only
// carries the bytes. A post of JSON over the body limit is still 413.
// -----------------------------------------------------------------------

/// Send `method` to `target` with `content_type` and `body`, and say the
/// status, the `Allow`, the `Content-Type` and the body that come back.
async fn asked(
    base: &str,
    method: &str,
    target: &str,
    content_type: Option<&str>,
    body: String,
) -> Result<(u16, Option<String>, Option<String>, String), Box<dyn Error>> {
    let mut request = reqwest::Client::new().request(
        reqwest::Method::from_bytes(method.as_bytes())?,
        format!("{base}{target}"),
    );
    if let Some(content_type) = content_type {
        request = request.header(reqwest::header::CONTENT_TYPE, content_type);
    }
    let response = request.body(body).send().await?;
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    };
    let (allow, content_type) = (header("allow"), header("content-type"));
    Ok((
        response.status().as_u16(),
        allow,
        content_type,
        response.text().await?,
    ))
}

/// Send the head of `method` to `target` with `content_type`, saying a
/// body of 3 MiB follows, and of that body only `sent`: the reply's
/// status, its `content-type` and its body.
///
/// A stol that answers before it has read the whole body closes the
/// connection, and a byte it never read makes that close a reset, which
/// can come before the reply is read (findings 128 and 139). So no more is
/// sent than the stol reads before it answers: none of a body it does not
/// read, and of one past the limit, one byte past it.
async fn partly_sent(
    base: &str,
    method: &str,
    target: &str,
    content_type: &str,
    sent: &[u8],
) -> Result<(u16, Option<String>, String), Box<dyn Error>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let address = base.trim_start_matches("http://");
    let mut stream = tokio::net::TcpStream::connect(address).await?;
    let head = format!(
        "{method} {target} HTTP/1.1\r\nHost: {address}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
        3 * 1024 * 1024
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(sent).await?;
    let mut read = Vec::new();
    let mut chunk = [0_u8; 1024];
    let ends = |read: &[u8]| {
        let end = read.windows(4).position(|end| end == b"\r\n\r\n")?;
        let head = String::from_utf8_lossy(read.get(..end)?).to_lowercase();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|length| length.trim().parse::<usize>().ok())
            .unwrap_or_default();
        (read.len() >= end + 4 + length).then_some(end)
    };
    let end = loop {
        if let Some(end) = ends(&read) {
            break end;
        }
        let count =
            tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut chunk))
                .await??;
        if count == 0 {
            return Err(
                format!("the reply ended early: {}", String::from_utf8_lossy(&read)).into(),
            );
        }
        read.extend_from_slice(chunk.get(..count).unwrap_or_default());
    };
    let head = String::from_utf8_lossy(read.get(..end).unwrap_or_default()).into_owned();
    let body = String::from_utf8_lossy(read.get(end + 4..).unwrap_or_default()).into_owned();
    let status = head.split(' ').nth(1).unwrap_or_default().parse()?;
    let content_type = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("content-type")
            .then(|| value.trim().to_string())
    });
    Ok((status, content_type, body))
}

#[tokio::test]
async fn stol_http_the_laptop_refuses_a_request_as_route_does() -> TestResult {
    let stol = start().await?;
    let base = stol.base_url();
    let text = Some("text/plain; charset=utf-8".to_string());
    let json = Some("application/json");

    assert_eq!(
        asked(base, "PUT", "/nowhere", None, String::new()).await?,
        (404, None, None, String::new())
    );
    assert_eq!(
        asked(base, "PUT", RECORDS_PATH, json, "{}".to_string()).await?,
        (405, Some("GET,HEAD,POST".to_string()), None, String::new())
    );
    assert_eq!(
        asked(base, "POST", "/weave", json, "{}".to_string()).await?,
        (405, Some("GET,HEAD".to_string()), None, String::new())
    );
    assert_eq!(
        asked(
            base,
            "POST",
            RECORDS_PATH,
            Some("text/plain"),
            "{}".to_string()
        )
        .await?,
        (
            415,
            None,
            text.clone(),
            "Expected request with `Content-Type: application/json`".to_string()
        )
    );
    assert_eq!(
        asked(base, "POST", RECORDS_PATH, json, "{\"id\": }".to_string()).await?,
        (
            400,
            None,
            text.clone(),
            "Failed to parse the request body as JSON: expected value at line 1 column 8"
                .to_string()
        )
    );
    assert_eq!(
        asked(base, "GET", "/records/%E2%82", None, String::new()).await?,
        (
            400,
            None,
            text.clone(),
            "Failed to read the record ID in the path: %E2%82 is not UTF-8 once its escapes are read"
                .to_string()
        )
    );
    // Over the limit: a post of JSON is 413 once one byte past the limit is
    // read; one that is not JSON is 415 before its body is read; a body
    // nothing reads is not looked at. Each is sent no more than is read.
    let mut large = b"{\"id\":\"".to_vec();
    large.resize(stol_host::request::BODY_LIMIT + 1, b'x');
    assert_eq!(
        partly_sent(base, "POST", RECORDS_PATH, "application/json", &large).await?,
        (
            413,
            text,
            "Failed to buffer the request body: length limit exceeded".to_string()
        )
    );
    assert_eq!(
        partly_sent(base, "POST", RECORDS_PATH, "text/plain", &[])
            .await?
            .0,
        415
    );
    assert_eq!(
        partly_sent(base, "GET", RECORDS_PATH, "application/json", &[])
            .await?
            .0,
        200
    );
    let head = asked(base, "HEAD", MANIFEST_PATH, None, String::new()).await?;
    assert_eq!((head.0, head.3), (200, String::new()));
    stol.shutdown().await;
    Ok(())
}
