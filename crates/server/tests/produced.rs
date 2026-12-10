//! What a loom produced and what it holds are two lists, served at two
//! addresses.
//!
//! **`LOOM-http-poll`.** `GET /records/{type}?since=` replies with what the
//! loom produced of the type.
//! `GET /held/{type}` replies with what the loom holds of the type, each
//! record as it stands. The loom here consumes and produces the same type,
//! so a downstream that took the held records too would take records the
//! loom decided against.

use std::error::Error;

use loom_core::{Envelope, Expr};
use loom_engine::MemoryStore;
use loom_engine::construct::{Binding, LoomParts};
use loom_engine::define::Definition;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::{self, ENTERED_AT, HostConfig, RunningLoom};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// An item is passed on when it is `good`, and refused when it is not. A
/// passed item is produced as an item again: the loom consumes and produces
/// the same type.
#[rustfmt::skip]
fn relay() -> Definition {
    Definition::new()
        .start("new")
        .state("new")
            .when(Expr::field("good")).go("passed")
            .otherwise("refused")
        .state("passed")
        .state("refused")
        .consumes("item")
        .produces("item").on_entering("passed")
}

/// A relay loom on a random localhost port. Its items are posted.
async fn serve() -> Result<RunningLoom, Failure> {
    let parts: LoomParts<Value> = relay()
        .parts("relay")
        .map_err(|errors| format!("{errors:?}"))?;
    let config = HostConfig::default();
    let bound = Binding::posted("item", "new");
    Ok(weave::start_at(
        ("127.0.0.1", 0),
        parts,
        MemoryStore::new(),
        &[bound],
        config,
    )
    .await?)
}

fn item(id: &str, good: bool) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: "item".to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: json!({ "good": good }),
    }
}

async fn read(client: &reqwest::Client, url: String) -> Result<Vec<Envelope>, Failure> {
    let response = client.get(url).send().await?;
    assert_eq!(response.status().as_u16(), 200);
    Ok(response.json().await?)
}

/// What the loom at `base` produced of `item` after `since`.
async fn produced(
    client: &reqwest::Client,
    base: &str,
    since: u64,
) -> Result<Vec<Envelope>, Failure> {
    read(client, format!("{base}{RECORDS_PATH}/item?since={since}")).await
}

/// What the loom at `base` holds of `item`.
async fn held(client: &reqwest::Client, base: &str) -> Result<Vec<Envelope>, Failure> {
    read(client, format!("{base}{HELD_PATH}/item")).await
}

fn state(envelope: &Envelope) -> &str {
    envelope.record["state"].as_str().unwrap_or_default()
}

/// **`LOOM-http-poll`.** A loom that consumes and produces the same type
/// serves at `/records/{type}` only what it produced, and at `/held/{type}`
/// what it holds, each record with its state and the time it entered it. A
/// poll after the time of what was produced finds nothing.
#[tokio::test]
async fn looms_http_poll_serves_what_was_produced_and_not_what_is_held() -> TestResult {
    let loom = serve().await?;
    let client = reqwest::Client::new();
    let base = loom.base_url();
    for envelope in [item("good", true), item("bad", false)] {
        let posted = client
            .post(format!("{base}{RECORDS_PATH}"))
            .json(&envelope)
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201);
    }

    let produced_now = produced(&client, base, 0).await?;
    assert_eq!(produced_now.len(), 1, "{produced_now:?}");
    let passed_on = &produced_now[0];
    assert!(passed_on.id.starts_with("good::item::"), "{}", passed_on.id);
    assert_eq!(passed_on.produced_by, loom.manifest().id);

    let holds = held(&client, base).await?;
    let states: Vec<(&str, &str)> = holds.iter().map(|e| (e.id.as_str(), state(e))).collect();
    assert_eq!(states, [("good", "passed"), ("bad", "refused")]);
    assert!(
        holds.iter().all(|e| e.record[ENTERED_AT].is_u64()),
        "{holds:?}"
    );

    let at = passed_on.produced_at;
    assert_eq!(produced(&client, base, at - 1).await?.len(), 1);
    assert!(produced(&client, base, at).await?.is_empty());
    Ok(())
}
