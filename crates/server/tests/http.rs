//! The HTTP surface a loom is served on: its manifest, polling, submitting
//! and holding, over a real listener on port 0 (`LOOM-http-manifest`,
//! `LOOM-http-poll`, `LOOM-http-submit`).

mod support;

use std::error::Error;

use axum::http::StatusCode;
use loom_core::{Envelope, LoomManifest};
use loom_server::http::{self, HELD_PATH, MANIFEST_PATH, RECORDS_PATH, Records, SubmitError};
use support::StandIn;

type TestResult = Result<(), Box<dyn Error>>;

fn sample_manifest() -> LoomManifest {
    LoomManifest {
        name: "dev-loom".into(),
        id: "dev-loom::test".into(),
        consumes: vec!["work-item".into()],
        produces: vec!["candidate".into()],
        gate: "tests green, allowed paths only".into(),
        endpoint: "http://127.0.0.1:3001".into(),
    }
}

fn sample_envelope(id: &str, record_type: &str, produced_at: u64) -> Envelope {
    Envelope {
        input: None,
        id: id.into(),
        envelope_type: record_type.into(),
        schema_version: 1,
        produced_by: "dev-loom::test".into(),
        produced_at,
        depends_on: Vec::new(),
        record: serde_json::json!({"id": id}),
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
    let app = http::router(manifest, records);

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
// /.well-known/loom.json` returns the manifest with name, id, consumes,
// produces, gate, and endpoint.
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
    assert_eq!(manifest.consumes, expected.consumes);
    assert_eq!(manifest.produces, expected.produces);
    assert_eq!(manifest.gate, expected.gate);
    assert_eq!(manifest.endpoint, expected.endpoint);
    Ok(())
}

// -----------------------------------------------------------------------
// **`LOOM-envelope-poll`** / **`LOOM-http-poll`.** `GET
// /records/:type?since=<ts>` returns envelopes of that type produced
// strictly after the timestamp.
// -----------------------------------------------------------------------

#[tokio::test]
async fn loom_http_poll_returns_only_envelopes_produced_after_since() -> TestResult {
    let records = StandIn::new();
    records.hold(sample_envelope("old", "candidate", 100));
    records.hold(sample_envelope("new", "candidate", 200));
    records.hold(sample_envelope("other-type", "finding", 300));

    let server = start(sample_manifest(), records).await?;
    let response = reqwest::Client::new()
        .get(format!("{}{RECORDS_PATH}/candidate?since=100", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);

    let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
    assert_eq!(envelopes.len(), 1);
    assert_eq!(envelopes[0].id, "new");
    assert!(envelopes[0].produced_at > 100);
    Ok(())
}

/// **`LOOM-http-poll`.** The poll handler
/// replies to a poisoned store with 500 and the JSON error body a refused
/// submit gets.
#[tokio::test]
async fn looms_http_poll_poisoned_store_replies_500() -> TestResult {
    let records = StandIn::new();
    records.poison();

    let server = start(sample_manifest(), records).await?;
    let response = reqwest::Client::new()
        .get(format!("{}{RECORDS_PATH}/candidate", server.base))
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
// **`LOOM-http-submit`.** `POST /records` ingests an envelope, replies
// 201 with its ID, and keeps only one copy of a duplicate ID.
// -----------------------------------------------------------------------

#[tokio::test]
async fn loom_http_submit_returns_201_and_duplicate_id_is_idempotent() -> TestResult {
    let server = start(sample_manifest(), StandIn::new()).await?;
    let client = reqwest::Client::new();
    let envelope = sample_envelope("ev-001", "candidate", 100);
    let body = serde_json::to_vec(&envelope)?;

    for _ in 0..2 {
        let response = client
            .post(format!("{}{RECORDS_PATH}", server.base))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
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

    let response = client
        .get(format!("{}{RECORDS_PATH}/candidate?since=0", server.base))
        .send()
        .await?;
    let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
    assert_eq!(envelopes.len(), 1);
    assert_eq!(envelopes[0].id, "ev-001");
    Ok(())
}

// -----------------------------------------------------------------------
// **`LOOM-http-poll`.** Polling a record type with no stored envelopes
// returns an empty array, not an error and not 404.
// -----------------------------------------------------------------------

#[tokio::test]
async fn loom_http_poll_unknown_type_returns_empty_array() -> TestResult {
    let records = StandIn::new();
    records.hold(sample_envelope("known", "candidate", 100));

    let server = start(sample_manifest(), records).await?;
    let response = reqwest::Client::new()
        .get(format!("{}{RECORDS_PATH}/unknown-type", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);

    let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
    assert!(envelopes.is_empty());
    Ok(())
}

/// A store of envelopes alone holds no record in a state: what it
/// serves at `/records` it does not hold.
#[tokio::test]
async fn loom_http_plain_store_holds_nothing() -> TestResult {
    let records = StandIn::new();
    records.hold(sample_envelope("known", "candidate", 100));

    let server = start(sample_manifest(), records).await?;
    let response = reqwest::Client::new()
        .get(format!("{}{HELD_PATH}/candidate", server.base))
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 200);
    let envelopes: Vec<Envelope> = serde_json::from_str(&response.text().await?)?;
    assert!(envelopes.is_empty());
    Ok(())
}

// -----------------------------------------------------------------------
// **`LOOM-http-submit`.** A shape error replies with 400 and names the field.
// -----------------------------------------------------------------------

#[test]
fn loom_http_submit_shape_error_is_400_and_names_the_field() {
    let error = SubmitError::Shape { field: "id".into() };

    assert_eq!(error.status(), StatusCode::BAD_REQUEST.as_u16());
    assert_eq!(error.to_string(), "invalid id");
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

// -----------------------------------------------------------------------
// **`LOOM-envelope-fields`** / **`LOOM-http-submit`.** A well-formed JSON
// body whose envelope has an empty field is refused as malformed: 400, and
// the body names the field. The gate is never asked.
// -----------------------------------------------------------------------

/// POST `envelope` and check it is refused as a shape error naming `field`,
/// with nothing stored.
async fn assert_shape_refusal(envelope: Envelope, field: &str) -> TestResult {
    let records = StandIn::new();
    let server = start(sample_manifest(), records.clone()).await?;

    let response = reqwest::Client::new()
        .post(format!("{}{RECORDS_PATH}", server.base))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(serde_json::to_vec(&envelope)?)
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 400);

    let expected = format!("invalid {field}");
    let body: serde_json::Value = serde_json::from_str(&response.text().await?)?;
    assert_eq!(
        body.get("error").and_then(|error| error.as_str()),
        Some(expected.as_str())
    );

    assert!(records.poll(&envelope.envelope_type, 0)?.is_empty());
    Ok(())
}

/// **`LOOM-http-submit`.** An empty `id` is refused, and the body names it.
#[tokio::test]
async fn loom_http_submit_empty_id_replies_400_and_names_id() -> TestResult {
    let mut envelope = sample_envelope("ev-empty-id", "candidate", 100);
    envelope.id = String::new();

    assert_shape_refusal(envelope, "id").await
}

/// **`LOOM-http-submit`.** An empty `type` is refused, and the body names
/// it.
#[tokio::test]
async fn loom_http_submit_empty_type_replies_400_and_names_type() -> TestResult {
    let mut envelope = sample_envelope("ev-empty-type", "candidate", 100);
    envelope.envelope_type = String::new();

    assert_shape_refusal(envelope, "type").await
}

/// **`LOOM-http-submit`.** A `producedAt` of 0 is refused, and the body
/// names it.
#[tokio::test]
async fn loom_http_submit_zero_produced_at_replies_400_and_names_produced_at() -> TestResult {
    let envelope = sample_envelope("ev-zero-time", "candidate", 0);

    assert_shape_refusal(envelope, "producedAt").await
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
