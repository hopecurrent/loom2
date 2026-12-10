//! The HTTP surface a loom is served on: its manifest, submitting and
//! holding, over a real listener on port 0 (`LOOM-http-manifest`,
//! `LOOM-http-held`, `LOOM-http-submit`).

mod example;
mod support;

use std::error::Error;

use axum::http::StatusCode;
use loom_core::LoomManifest;
use loom_engine::AsItStands;
use loom_engine::serve::Draft;
use loom_server::command::Leaves;
use loom_server::host;
use loom_server::http::{self, HELD_PATH, MANIFEST_PATH, RECORDS_PATH, SubmitError};
use loom_server::weave::HostConfig;
use support::StandIn;

type TestResult = Result<(), Box<dyn Error>>;

fn sample_manifest() -> LoomManifest {
    LoomManifest {
        name: "dev-loom".into(),
        id: "dev-loom::test".into(),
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
async fn start(manifest: LoomManifest, records: StandIn) -> Result<Server, Box<dyn Error>> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    let draft = Draft {
        name: manifest.name.clone(),
        sha256: None,
    };
    let app = http::router(manifest, records, draft);

    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(Server {
        base: format!("http://{address}"),
        task,
    })
}

// -----------------------------------------------------------------------
// **`LOOM-manifest`** / **`LOOM-http-manifest`.** `GET
// /.well-known/loom.json` returns the manifest with name, id and endpoint.
// -----------------------------------------------------------------------

#[tokio::test]
async fn loom_http_manifest_returns_200_with_every_manifest_field() -> TestResult {
    let expected = sample_manifest();
    let server = start(expected.clone(), StandIn::new()).await?;

    let response = reqwest::Client::new()
        .get(format!("{}{MANIFEST_PATH}", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);

    let manifest: LoomManifest = serde_json::from_str(&response.text().await?)?;
    assert_eq!(manifest.name, expected.name);
    assert_eq!(manifest.id, expected.id);
    assert_eq!(manifest.endpoint, expected.endpoint);
    Ok(())
}

/// **`LOOM-http-held`.** `GET /held` replies to a poisoned store with 500
/// and the JSON error body a refused submit gets.
#[tokio::test]
async fn looms_http_held_poisoned_store_replies_500() -> TestResult {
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
// **`LOOM-http-submit`.** `POST /records` ingests the record that is its
// body, replies 201 with its ID, and keeps only one copy of a post whose
// `Idempotency-Key` it was sent before (`LOOM-arrival`).
// -----------------------------------------------------------------------

#[tokio::test]
async fn loom_http_submit_returns_201_and_duplicate_id_is_idempotent() -> TestResult {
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
async fn loom_http_plain_store_holds_nothing() -> TestResult {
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
// **`LOOM-http-submit`.** A shape error replies with 400 and says what is
// wrong.
// -----------------------------------------------------------------------

#[test]
fn loom_http_submit_shape_error_is_400_and_says_what_is_wrong() {
    let error = SubmitError::Shape {
        message: "invalid record".into(),
    };

    assert_eq!(error.status(), StatusCode::BAD_REQUEST.as_u16());
    assert_eq!(error.to_string(), "invalid record");
}

// -----------------------------------------------------------------------
// **`LOOM-http-submit`.** A gate error replies with 422 and carries the gate's
// message.
// -----------------------------------------------------------------------

#[test]
fn loom_http_submit_gate_error_is_422_and_carries_the_message() {
    let error = SubmitError::Gate {
        message: "tests are red".into(),
    };

    assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY.as_u16());
    assert_eq!(error.to_string(), "tests are red");
}

// **`LOOM-http-submit`.** A body that is not a JSON object, or an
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

/// **`LOOM-http-submit`.** A body that is not a JSON object is refused,
/// in words.
#[tokio::test]
async fn loom_http_submit_a_body_not_an_object_replies_400_in_words() -> TestResult {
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

/// **`LOOM-arrival`.** An `Idempotency-Key` that is not a Structured Field
/// String is refused, in words: the draft makes it one.
#[tokio::test]
async fn loom_http_submit_a_key_not_a_string_replies_400_in_words() -> TestResult {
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
async fn loom_http_unknown_path_returns_404() -> TestResult {
    let server = start(sample_manifest(), StandIn::new()).await?;
    let response = reqwest::Client::new()
        .get(format!("{}/not-a-loom-path", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 404);
    Ok(())
}

// -----------------------------------------------------------------------
// **`LOOM-side-channel`** / **`LOOM-http-submit`.** A sender names the
// state a record is placed in with `?state=`.
// -----------------------------------------------------------------------

/// A work item, `id`, as the dev example's loom reads one.
fn work_item(id: &str) -> serde_json::Value {
    example::work_item(id, "fix", &["weave-login"], &[])
}

/// **`LOOM-side-channel`** / **`LOOM-http-submit`.** On the native host, a
/// post with `?state=` lands in that state, its value percent-decoded; a
/// post with none lands at the start; a post to a state the loom does not
/// have is 422, names the state, and nothing is held for it. The dev
/// example's two commands here run until the loom stops, so a record placed
/// where one runs stays there.
#[tokio::test]
async fn looms_side_channel_a_post_lands_in_the_state_it_names() -> TestResult {
    let config = HostConfig {
        leaves: Leaves::none()
            .with("work", "sleep 600")
            .with("check", "sleep 600"),
        ..HostConfig::default()
    };
    let loom = host::start_at(&example::path("dev"), ("127.0.0.1", 0), None, config).await?;
    let client = reqwest::Client::new();
    let post = |query: &str, id: &str| {
        client
            .post(format!("{}{RECORDS_PATH}{query}", loom.base_url()))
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
    assert_eq!(body["error"], "\"nowhere\" is not a state the loom has");

    let held: Vec<AsItStands> = client
        .get(format!("{}{HELD_PATH}", loom.base_url()))
        .send()
        .await?
        .json()
        .await?;
    let mut states: Vec<(String, String)> = held
        .iter()
        .map(|one| (one.id.clone(), one.record["state"].to_string()))
        .collect();
    states.sort();
    // Held under the IDs the store handed out, in the order posted. Sent
    // to no state: placed at the start, `queued`, where `work` runs.
    assert_eq!(
        states,
        [
            ("1".to_string(), "\"done\"".to_string()),
            ("2".to_string(), "\"checking\"".to_string()),
            ("3".to_string(), "\"queued\"".to_string()),
        ]
    );
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-start`** / **`LOOM-http-held`.** On the
/// native host a post needs no `type`, and its type is not read: a record
/// posted with none, or with one the loom was never told of, is placed at
/// the start as a work item is (R13). `GET /held` serves every record the
/// loom holds, each as it stands, with its ID and its state;
/// `GET /held/{anything}` is 404. **`LOOM-no-produce`.** Nothing produced
/// is served: `GET /records/{anything}` is 404 too.
#[tokio::test]
async fn looms_http_held_serves_every_record_and_a_post_needs_no_type() -> TestResult {
    let config = HostConfig {
        leaves: Leaves::none()
            .with("work", "sleep 600")
            .with("check", "sleep 600"),
        ..HostConfig::default()
    };
    let loom = host::start_at(&example::path("dev"), ("127.0.0.1", 0), None, config).await?;
    let client = reqwest::Client::new();
    let base = loom.base_url();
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
        .map(|one| (one.id.clone(), one.record["state"].to_string()))
        .collect();
    states.sort();
    assert_eq!(
        states,
        [
            ("1".to_string(), "\"queued\"".to_string()),
            ("2".to_string(), "\"queued\"".to_string()),
            ("3".to_string(), "\"queued\"".to_string()),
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
    loom.shutdown().await;
    Ok(())
}
