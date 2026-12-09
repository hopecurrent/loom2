//! The submit gate end to end: a refusal answers 422, an admitted record is
//! polled back.
//!
//! **`LOOM-walk`** / **`LOOM-http-submit`** / **`LOOM-http-poll`.** The gate is
//! the table a store is built over: `walk()` runs the first matching row, its
//! guard errors, and the submit is refused before anything is stored. The
//! refusal travels a real HTTP surface on port 0, and a poll afterwards
//! returns an empty array. A well-formed record the dev loom's gate admits is
//! answered 201, and a poll returns that same envelope.

use std::error::Error;

use loom_core::{Envelope, LoomManifest, Times, Transition};
use loom_server::{
    construct::Binding,
    domains::{self, dev::WorkItem},
    http::{self, EnvelopeView, RECORDS_PATH},
    weave::HostConfig,
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// The gate's refusal, distinctive so the body cannot pass by accident.
const GATE_MESSAGE: &str = "tests still red: weave-login";

/// A well-formed work-item envelope in `state`.
fn work_item_envelope(id: &str, state: &str) -> Result<Envelope, serde_json::Error> {
    let mut item = WorkItem::new(id, "fix", vec!["weave-login".to_string()], vec![]);
    item.state = state.to_string();

    Ok(Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: "work-item".to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: serde_json::to_value(item)?,
    })
}

/// A gate table that errors on every envelope with [`GATE_MESSAGE`].
///
/// It is the shape a loom's table takes at the envelope level: one row that
/// matches every record, whose guard refuses. `store_with` takes it for the
/// life of the server, which is why it is leaked.
fn gate_table() -> &'static [Transition<EnvelopeView, ()>] {
    Box::leak(
        vec![Transition {
            from: "*".to_string(),
            event: "*".to_string(),
            guard: Some(Box::new(
                |_view: &EnvelopeView, _input: Option<&Envelope>, _params: &(), _at: Times| {
                    Some(GATE_MESSAGE.to_string())
                },
            )),
            to: Some("stored".to_string()),
            effects: Vec::new(),
        }]
        .into_boxed_slice(),
    )
}

/// The manifest of a dev-shaped loom at `base_url`.
fn dev_manifest(base_url: &str) -> LoomManifest {
    LoomManifest {
        name: "dev-loom".to_string(),
        id: format!("dev-loom::{base_url}"),
        consumes: vec!["work-item".to_string()],
        produces: vec!["candidate".to_string()],
        gate: "tests green, allowed paths only".to_string(),
        endpoint: base_url.to_string(),
    }
}

/// A server bound to an ephemeral port; dropping it aborts the serve task.
struct Server {
    base_url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Serve `records` behind a dev-shaped manifest on `127.0.0.1:0`.
async fn start_server() -> Result<Server, std::io::Error> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let base_url = format!("http://{}", listener.local_addr()?);
    let app = http::router(dev_manifest(&base_url), http::store_with(gate_table()));

    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(Server { base_url, task })
}

/// **`LOOM-walk`** / **`LOOM-http-submit`** / **`LOOM-http-poll`.** A
/// well-formed envelope the gate errors on answers 422 with the gate's
/// message, and a poll afterwards returns nothing.
#[tokio::test]
async fn loom_walk_gate_error_answers_422_with_its_message_and_stores_nothing() -> TestResult {
    let server = start_server().await?;
    let client = reqwest::Client::new();
    let body = serde_json::to_vec(&work_item_envelope("wi-gated", "done")?)?;

    let response = client
        .post(format!("{}{RECORDS_PATH}", server.base_url))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await?;

    assert_eq!(response.status().as_u16(), 422);

    let refusal: serde_json::Value = response.json().await?;
    assert_eq!(
        refusal.get("error").and_then(|error| error.as_str()),
        Some(GATE_MESSAGE)
    );

    let poll = client
        .get(format!(
            "{}{RECORDS_PATH}/work-item?since=0",
            server.base_url
        ))
        .send()
        .await?;
    assert_eq!(poll.status().as_u16(), 200);

    let polled: Vec<Envelope> = poll.json().await?;
    assert!(polled.is_empty(), "the refused record was stored");

    Ok(())
}

/// **`LOOM-http-submit`** / **`LOOM-http-poll`.** A well-formed work-item
/// envelope the dev loom's gate admits answers 201, and polling
/// `/records/work-item?since=0` returns that same envelope with the same id.
#[tokio::test]
async fn loom_submit_poll_admits_a_queued_work_item_and_returns_it() -> TestResult {
    let posted = [Binding::posted("work-item", "queued")];
    let config = HostConfig::default();
    let loom = domains::start_at("dev", ("127.0.0.1", 0), None, &posted, config).await?;
    let client = reqwest::Client::new();
    let submitted = work_item_envelope("wi-admitted", "queued")?;

    let response = client
        .post(format!("{}{RECORDS_PATH}", loom.base_url()))
        .json(&submitted)
        .send()
        .await?;
    assert_eq!(response.status().as_u16(), 201);

    let poll = client
        .get(format!(
            "{}{RECORDS_PATH}/work-item?since=0",
            loom.base_url()
        ))
        .send()
        .await?;
    assert_eq!(poll.status().as_u16(), 200);

    let polled: Vec<Envelope> = poll.json().await?;
    assert_eq!(polled.len(), 1, "the admitted record was not stored once");
    assert_eq!(polled[0].id, submitted.id);

    Ok(())
}
