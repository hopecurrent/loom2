//! The HTTP surface a sto is served on: its manifest, submitting and
//! holding, over a real listener on port 0 (`STOE-http-manifest`,
//! `STOE-http-held`, `STOE-http-submit`).

mod example;
mod support;

use std::error::Error;

use axum::http::StatusCode;
use stoe_core::StoManifest;
use stoe_host::AsItStands;
use stoe_host::serve::WeaveId;
use stoe_server::command::Leaves;
use stoe_server::http::{self, HELD_PATH, MANIFEST_PATH, RECORDS_PATH, SubmitError};
use stoe_server::sto::HostConfig;
use stoe_server::threading;
use support::StandIn;

type TestResult = Result<(), Box<dyn Error>>;

fn sample_manifest() -> StoManifest {
    StoManifest {
        name: "dev-sto".into(),
        id: "dev-sto::test".into(),
        endpoint: "http://127.0.0.1:3001".into(),
    }
}

/// A real server bound to an ephemeral localhost port.
///
/// Dropping it aborts the serve task, so a test never leaves a listener
/// behind for the next test on the same runtime.
struct Server {
    base: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Bind `127.0.0.1:0`, learn the assigned port, and serve `router` there.
async fn start(manifest: StoManifest, records: StandIn) -> Result<Server, Box<dyn Error>> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    let weave = WeaveId {
        name: manifest.name.clone(),
        sha256: None,
    };
    let app = http::router(manifest, records, weave);

    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(Server {
        base: format!("http://{address}"),
        task,
    })
}

// -----------------------------------------------------------------------
// **`STOE-manifest`** / **`STOE-http-manifest`.** `GET
// /.well-known/stoe.json` returns the manifest with name, id and endpoint.
// -----------------------------------------------------------------------

#[tokio::test]
async fn stoe_http_manifest_returns_200_with_every_manifest_field() -> TestResult {
    let expected = sample_manifest();
    let server = start(expected.clone(), StandIn::new()).await?;

    let response = reqwest::Client::new()
        .get(format!("{}{MANIFEST_PATH}", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);

    let manifest: StoManifest = serde_json::from_str(&response.text().await?)?;
    assert_eq!(manifest.name, expected.name);
    assert_eq!(manifest.id, expected.id);
    assert_eq!(manifest.endpoint, expected.endpoint);
    Ok(())
}

/// **`STOE-http-held`.** `GET /held` replies to a poisoned store with 500
/// and the JSON error body a refused submit gets.
#[tokio::test]
async fn stoe_http_held_poisoned_store_replies_500() -> TestResult {
    let records = StandIn::new();
    records.poison();

    let server = start(sample_manifest(), records).await?;
    let response = reqwest::Client::new()
        .get(format!("{}{HELD_PATH}", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 500);

    let body: serde_json::Value = serde_json::from_str(&response.text().await?)?;
    assert_eq!(
        body.get("error").and_then(|error| error.as_str()),
        Some("record store poisoned")
    );
    Ok(())
}

// -----------------------------------------------------------------------
// **`STOE-http-submit`.** `POST /records` ingests the record that is its
// body, replies 201 with its ID, and keeps only one copy of a post whose
// `Idempotency-Key` it was sent before (`STOE-arrival`).
// -----------------------------------------------------------------------

#[tokio::test]
async fn stoe_http_submit_returns_201_and_duplicate_id_is_idempotent() -> TestResult {
    let records = StandIn::new();
    let server = start(sample_manifest(), records.clone()).await?;
    let client = reqwest::Client::new();
    let body = serde_json::to_vec(&serde_json::json!({ "id": "ev-001" }))?;

    for _ in 0..2 {
        let response = client
            .post(format!("{}{RECORDS_PATH}", server.base))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("Idempotency-Key", r#""ev-001""#)
            .body(body.clone())
            .send()
            .await?;

        assert_eq!(response.status().as_u16(), 201);

        let submitted: serde_json::Value = serde_json::from_str(&response.text().await?)?;
        assert_eq!(
            submitted.get("id").and_then(|id| id.as_str()),
            Some("ev-001")
        );
    }

    let kept = records.kept();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].0, "ev-001");
    Ok(())
}

/// A store of records alone holds no record in a state: what it keeps it
/// does not hold.
#[tokio::test]
async fn stoe_http_plain_store_holds_nothing() -> TestResult {
    let records = StandIn::new();
    records.hold("known", serde_json::json!({ "id": "known" }));

    let server = start(sample_manifest(), records).await?;
    let response = reqwest::Client::new()
        .get(format!("{}{HELD_PATH}", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);
    let held: Vec<AsItStands> = serde_json::from_str(&response.text().await?)?;
    assert!(held.is_empty());
    Ok(())
}

// -----------------------------------------------------------------------
// **`STOE-http-submit`.** A shape error replies with 400 and says what is
// wrong.
// -----------------------------------------------------------------------

#[test]
fn stoe_http_submit_shape_error_is_400_and_says_what_is_wrong() {
    let error = SubmitError::Shape {
        message: "invalid record".into(),
    };

    assert_eq!(error.status(), StatusCode::BAD_REQUEST.as_u16());
    assert_eq!(error.to_string(), "invalid record");
}

// -----------------------------------------------------------------------
// **`STOE-http-submit`.** A gate error replies with 422 and carries the gate's
// message.
// -----------------------------------------------------------------------

#[test]
fn stoe_http_submit_gate_error_is_422_and_carries_the_message() {
    let error = SubmitError::Gate {
        message: "tests are red".into(),
    };

    assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY.as_u16());
    assert_eq!(error.to_string(), "tests are red");
}

// **`STOE-http-submit`.** A body that is not a JSON object, or an
// `Idempotency-Key` that is not a Structured Field String, is refused as
// malformed: 400, and the body says what is wrong in words. The gate is
// never asked (decision 0025, the standing rule).
// -----------------------------------------------------------------------

/// POST `body` with `key` and check it is refused as a shape error saying
/// `said`, with nothing stored.
async fn assert_shape_refusal(body: &str, key: Option<&str>, said: &str) -> TestResult {
    let records = StandIn::new();
    let server = start(sample_manifest(), records.clone()).await?;

    let mut request = reqwest::Client::new()
        .post(format!("{}{RECORDS_PATH}", server.base))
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

    assert!(records.kept().is_empty());
    Ok(())
}

/// **`STOE-http-submit`.** A body that is not a JSON object is refused,
/// in words.
#[tokio::test]
async fn stoe_http_submit_a_body_not_an_object_replies_400_in_words() -> TestResult {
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

/// **`STOE-arrival`.** An `Idempotency-Key` that is not a Structured Field
/// String is refused, in words: the weave makes it one.
#[tokio::test]
async fn stoe_http_submit_a_key_not_a_string_replies_400_in_words() -> TestResult {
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
async fn stoe_http_unknown_path_returns_404() -> TestResult {
    let server = start(sample_manifest(), StandIn::new()).await?;
    let response = reqwest::Client::new()
        .get(format!("{}/not-a-sto-path", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 404);
    Ok(())
}

// -----------------------------------------------------------------------
// **`STOE-side-channel`** / **`STOE-http-submit`.** A sender names the
// state a record is placed in with `?state=`.
// -----------------------------------------------------------------------

/// A work item, `id`, as the dev example's sto reads one.
fn work_item(id: &str) -> serde_json::Value {
    example::work_item(id, "fix", &["weave-login"], &[])
}

/// **`STOE-side-channel`** / **`STOE-http-submit`.** On the native host, a
/// post with `?state=` lands in that state, its value percent-decoded; a
/// post with none lands at the start; a post to a state the sto does not
/// have is 422, names the state, and nothing is held for it. The dev
/// example's two commands here run until the sto stops, so a record placed
/// where one runs stays there.
#[tokio::test]
async fn stoe_side_channel_a_post_lands_in_the_state_it_names() -> TestResult {
    let config = HostConfig {
        leaves: Leaves::none()
            .with("work", "sleep 600")
            .with("check", "sleep 600"),
        ..HostConfig::default()
    };
    let sto = threading::start_at(&example::path("dev"), ("127.0.0.1", 0), None, config).await?;
    let client = reqwest::Client::new();
    let post = |query: &str, id: &str| {
        client
            .post(format!("{}{RECORDS_PATH}{query}", sto.base_url()))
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
    assert_eq!(body["error"], "\"nowhere\" is not a state the sto has");

    let held: Vec<AsItStands> = client
        .get(format!("{}{HELD_PATH}", sto.base_url()))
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
    sto.shutdown().await;
    Ok(())
}

/// **`STOE-entry`** / **`STOE-start`** / **`STOE-http-held`.** On the
/// native host a post needs no `type`, and its type is not read: a record
/// posted with none, or with one the sto was never told of, is placed at
/// the start as a work item is (R13). `GET /held` serves every record the
/// sto holds, each as it stands, with its ID and its state;
/// `GET /held/{anything}` is 404. **`STOE-no-produce`.** Nothing produced
/// is served: `GET /records/{anything}` is 404 too.
#[tokio::test]
async fn stoe_http_held_serves_every_record_and_a_post_needs_no_type() -> TestResult {
    let config = HostConfig {
        leaves: Leaves::none()
            .with("work", "sleep 600")
            .with("check", "sleep 600"),
        ..HostConfig::default()
    };
    let sto = threading::start_at(&example::path("dev"), ("127.0.0.1", 0), None, config).await?;
    let client = reqwest::Client::new();
    let base = sto.base_url();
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
        .get(format!("{base}{HELD_PATH}"))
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
            .get(format!("{base}{HELD_PATH}/{by_type}"))
            .send()
            .await?;
        assert_eq!(response.status().as_u16(), 404, "{by_type}");
        let response = client
            .get(format!("{base}{RECORDS_PATH}/{by_type}?since=0"))
            .send()
            .await?;
        assert_eq!(response.status().as_u16(), 404, "{by_type}");
    }
    sto.shutdown().await;
    Ok(())
}

// -----------------------------------------------------------------------
// **Decision 0035, point 4.** The laptop reads a request as every host
// does: `stoe-host`'s `route` decides 404, 405, 415 and 400, and axum only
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

#[tokio::test]
async fn stoe_http_the_laptop_refuses_a_request_as_route_does() -> TestResult {
    let server = start(sample_manifest(), StandIn::new()).await?;
    let base = server.base.as_str();
    let text = Some("text/plain; charset=utf-8".to_string());
    let json = Some("application/json");

    assert_eq!(
        asked(base, "PUT", "/nowhere", None, String::new()).await?,
        (404, None, None, String::new())
    );
    assert_eq!(
        asked(base, "GET", RECORDS_PATH, None, String::new()).await?,
        (405, Some("POST".to_string()), None, String::new())
    );
    assert_eq!(
        asked(base, "POST", HELD_PATH, json, "{}".to_string()).await?,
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
    // Over the limit: a post of JSON is 413; one that is not JSON is 415
    // before its body is read; a body nothing reads is not looked at.
    let large = format!("{{\"id\":\"{}\"}}", "x".repeat(3 * 1024 * 1024));
    assert_eq!(
        asked(base, "POST", RECORDS_PATH, json, large.clone()).await?,
        (
            413,
            None,
            text,
            "Failed to buffer the request body: length limit exceeded".to_string()
        )
    );
    assert_eq!(
        asked(
            base,
            "POST",
            RECORDS_PATH,
            Some("text/plain"),
            large.clone()
        )
        .await?
        .0,
        415
    );
    assert_eq!(asked(base, "GET", HELD_PATH, None, large).await?.0, 200);
    let head = asked(base, "HEAD", MANIFEST_PATH, None, String::new()).await?;
    assert_eq!((head.0, head.3), (200, String::new()));
    Ok(())
}
