//! A work item posted to the dev example is replied 201 and is then held.
//!
//! **`LOOM-http-submit`** / **`LOOM-http-poll`.** A well-formed work item the
//! dev loom admits is replied 201 over a real HTTP surface on port 0, and the
//! held records of its type are that same envelope.

mod example;

use std::error::Error;

use loom_core::Envelope;
use loom_engine::construct::Binding;
use loom_server::{
    host,
    http::{HELD_PATH, RECORDS_PATH},
    weave::HostConfig,
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A well-formed work-item envelope in `state`.
fn work_item_envelope(id: &str, state: &str) -> Result<Envelope, serde_json::Error> {
    let mut item = example::work_item(id, "fix", &["weave-login"], &[]);
    item["state"] = serde_json::json!(state);

    Ok(Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: "work-item".to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: item,
    })
}

/// **`LOOM-http-submit`** / **`LOOM-http-poll`.** A well-formed work-item
/// envelope the dev loom's gate admits replies with 201, and polling
/// `/records/work-item?since=0` returns that same envelope with the same id.
#[tokio::test]
async fn loom_submit_poll_admits_a_queued_work_item_and_returns_it() -> TestResult {
    let posted = [Binding::posted("work-item", "queued")];
    let config = HostConfig::default();
    let loom = host::start_at(
        &example::path("dev"),
        ("127.0.0.1", 0),
        None,
        &posted,
        config,
    )
    .await?;
    let client = reqwest::Client::new();
    let submitted = work_item_envelope("wi-admitted", "queued")?;

    let response = client
        .post(format!("{}{RECORDS_PATH}", loom.base_url()))
        .json(&submitted)
        .send()
        .await?;
    assert_eq!(response.status().as_u16(), 201);

    let poll = client
        .get(format!("{}{HELD_PATH}/work-item", loom.base_url()))
        .send()
        .await?;
    assert_eq!(poll.status().as_u16(), 200);

    let polled: Vec<Envelope> = poll.json().await?;
    assert_eq!(polled.len(), 1, "the admitted record was not stored once");
    assert_eq!(polled[0].id, submitted.id);

    Ok(())
}
