//! What a loom produced and what it holds are two lists, served at two
//! addresses.
//!
//! **`LOOM-http-poll`.** `GET /records/{type}?since=` replies with what the
//! loom produced of the type, and that is what a downstream polls.
//! `GET /held/{type}` replies with what the loom holds of the type, each
//! record as it stands. The loom here consumes and produces the same type,
//! so a downstream that took the held records too would take records the
//! loom decided against.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Expr};
use loom_engine::MemoryStore;
use loom_engine::construct::{Binding, LoomParts};
use loom_engine::define::Definition;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::{self, ENTERED_AT, HostConfig, Poll, RunningLoom};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 2_000;
const PAUSE: Duration = Duration::from_millis(5);

/// An item is passed on when it is `good`, and refused when it is not. A
/// passed item is produced as an item again: the loom consumes and produces
/// the same type.
#[rustfmt::skip]
fn relay() -> Definition {
    Definition::new()
        .entry("new")
        .state("new")
            .when(Expr::field("good")).go("passed")
            .otherwise().go("refused")
        .state("passed")
        .state("refused")
        .consumes("item")
        .produces("item").on_entering("passed")
}

/// A relay loom on a random localhost port. Its items are posted when
/// `upstream` is none, and polled from `upstream` otherwise.
async fn serve(upstream: Option<&str>) -> Result<RunningLoom, Failure> {
    let parts: LoomParts<Value> = relay()
        .parts("relay")
        .map_err(|errors| format!("{errors:?}"))?;
    let config = HostConfig {
        poll: Poll::Every(Duration::from_millis(20)),
        ..HostConfig::default()
    };
    let bound = match upstream {
        Some(address) => Binding::upstream(address, "item", "new"),
        None => Binding::posted("item", "new"),
    };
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
        input: None,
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
    let loom = serve(None).await?;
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

/// **`LOOM-weave-no-orchestrator`.** Three relay looms, each the upstream of
/// the next: each takes only what the one before it produced. A record the
/// first refused goes no further, and no loom takes a record twice.
#[tokio::test]
async fn looms_weave_chain_passes_on_only_what_each_produced() -> TestResult {
    let first = serve(None).await?;
    let second = serve(Some(first.base_url())).await?;
    let third = serve(Some(second.base_url())).await?;
    let client = reqwest::Client::new();
    for envelope in [item("good", true), item("bad", false)] {
        client
            .post(format!("{}{RECORDS_PATH}", first.base_url()))
            .json(&envelope)
            .send()
            .await?;
    }

    let mut last = Vec::new();
    for _ in 0..TRIES {
        last = held(&client, third.base_url()).await?;
        if !last.is_empty() {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    // Some more polls, so a record taken by mistake would have arrived.
    tokio::time::sleep(Duration::from_millis(200)).await;

    for loom in [&second, &third] {
        let holds = held(&client, loom.base_url()).await?;
        assert_eq!(holds.len(), 1, "{holds:?}");
        assert_eq!(state(&holds[0]), "passed");
        assert_eq!(produced(&client, loom.base_url(), 0).await?.len(), 1);
    }
    let holds = held(&client, third.base_url()).await?;
    assert_eq!(holds[0].produced_by, second.manifest().id);
    assert!(holds[0].id.starts_with("good::item::"), "{}", holds[0].id);
    assert_eq!(last, holds);
    Ok(())
}
