//! The host serves any definition (decision 0003).
//!
//! **`LOOM-host`** / **`LOOM-construct`.** The loom here is none of the
//! examples: its record type and its definition are written in this
//! file, and nothing outside this file knows them. It is started by the same
//! `weave::start_at` every loom is started by, with a store and no upstream,
//! and it is posted to and polled over real HTTP. No engine file and no host
//! file was changed to serve it.

use std::error::Error;
use std::fmt;
use std::time::Duration;

use loom_core::{Envelope, LoomManifest, Stateful};
use loom_engine::construct::{Binding, LoomParts};
use loom_engine::define::Definition;
use loom_engine::{Held, MemoryStore, Store};
use loom_server::http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use loom_server::weave::{self, ENTERED_AT, HostConfig, RunningLoom, Served};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 1_000;
const PAUSE: Duration = Duration::from_millis(5);

/// How long a parcel waits on the shelf.
const SHELVED_FOR: Duration = Duration::from_millis(60);

/// A parcel: a state, and a weight the sender may give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Parcel {
    state: String,
    #[serde(default)]
    grams: u64,
}

impl Stateful for Parcel {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

/// A parcel is shelved at once, which produces a receipt, waits on the
/// shelf, and is then held for collection, which produces a notice.
#[rustfmt::skip]
fn post() -> Definition {
    Definition::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .after(SHELVED_FOR).go("held")
        .consumes("parcel")
        .produces("receipt").on_entering("shelved")
        .produces("notice").on_entering("held")
}

/// The parts of [`post`], with its gate in words.
fn post_parts() -> Result<LoomParts<Parcel>, Failure> {
    let mut parts: LoomParts<Parcel> = post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.gate = "none: every parcel is taken".to_string();
    Ok(parts)
}

/// The post loom, served on a random localhost port over `store`.
async fn serve<S>(store: S) -> Result<RunningLoom, Failure>
where
    S: Served<Parcel> + Send + 'static,
{
    let config = HostConfig::default();
    let posted = [Binding::posted("parcel", "sorting")];
    Ok(weave::start_at(("127.0.0.1", 0), post_parts()?, store, &posted, config).await?)
}

fn parcel(id: &str, grams: u64) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: "parcel".to_string(),
        schema_version: 1,
        produced_by: "counter".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        // The state a sender writes is not read.
        record: json!({ "state": "held", "grams": grams }),
    }
}

async fn post_to(
    client: &reqwest::Client,
    base: &str,
    envelope: &Envelope,
) -> Result<reqwest::Response, reqwest::Error> {
    client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(envelope)
        .send()
        .await
}

async fn poll(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!("{base}{RECORDS_PATH}/{record_type}?since=0"))
        .send()
        .await?
        .json()
        .await
}

/// The records of `record_type` the loom at the address holds, as they stand.
async fn holds(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!("{base}{HELD_PATH}/{record_type}"))
        .send()
        .await?
        .json()
        .await
}

fn state_of(envelope: &Envelope) -> Option<&str> {
    envelope.record.get("state").and_then(Value::as_str)
}

/// **`LOOM-host`.** A third loom, defined in this file, is served by the
/// generic start: its manifest is its definition's, a posted parcel is
/// placed in the definition's entry state and moved by its first way out
/// before the post is replied to, and the receipt that produced is polled.
/// The host then sleeps until the shelf's timeout and steps the parcel to
/// `held` on its own: no interval, and no upstream, brought that step.
#[tokio::test]
async fn looms_host_serves_a_loom_defined_in_the_test() -> TestResult {
    let loom = serve(MemoryStore::new()).await?;
    let client = reqwest::Client::new();

    let manifest: LoomManifest = client
        .get(format!("{}{MANIFEST_PATH}", loom.base_url()))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(manifest.name, "post");
    assert_eq!(manifest.id, format!("post::{}", loom.base_url()));
    assert_eq!(manifest.consumes, ["parcel"]);
    assert_eq!(manifest.produces, ["receipt", "notice"]);
    assert_eq!(manifest.endpoint, loom.base_url());

    let result = post_to(&client, loom.base_url(), &parcel("p-1", 250)).await?;
    assert_eq!(result.status().as_u16(), 201);

    // Placed in `sorting`, whatever the sender wrote, and shelved by the
    // step the post was.
    let held = holds(&client, loom.base_url(), "parcel").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].id, "p-1");
    assert_eq!(held[0].produced_by, "counter");
    assert_eq!(held[0].record.get("grams"), Some(&json!(250)));
    let shelved_at = held[0].record.get(ENTERED_AT).and_then(Value::as_u64);
    let shelved_at = shelved_at.ok_or("the parcel does not say when it was shelved")?;
    let receipts = poll(&client, loom.base_url(), "receipt").await?;
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    assert!(
        receipts[0].id.starts_with("p-1::receipt::"),
        "{}",
        receipts[0].id
    );
    assert_eq!(receipts[0].depends_on, ["p-1"]);
    assert_eq!(receipts[0].produced_by, manifest.id);

    // The shelf's timeout is a way out: the host wakes for it.
    let mut held = Vec::new();
    for _ in 0..TRIES {
        held = holds(&client, loom.base_url(), "parcel").await?;
        if held.first().and_then(state_of) == Some("held") {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    assert_eq!(held.first().and_then(state_of), Some("held"), "{held:?}");
    let held_at = held[0].record.get(ENTERED_AT).and_then(Value::as_u64);
    let held_at = held_at.ok_or("the parcel does not say when it was held")?;
    let waited = u64::try_from(SHELVED_FOR.as_millis())?;
    assert!(
        held_at >= shelved_at + waited,
        "held at {held_at}, shelved at {shelved_at}"
    );
    let notices = poll(&client, loom.base_url(), "notice").await?;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].id.starts_with("p-1::notice::"),
        "{}",
        notices[0].id
    );

    // The post, and the wake at the timeout: the host called `step` twice
    // or, when its sleep ended a moment early, three times. Then nothing is
    // due, and it calls no more.
    let steps = loom.steps();
    assert!((2..=3).contains(&steps), "{steps} steps");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(loom.steps(), steps);

    // What the loom does not consume is refused, and the refusal says so.
    let mut letter = parcel("l-1", 20);
    letter.envelope_type = "letter".to_string();
    let result = post_to(&client, loom.base_url(), &letter).await?;
    assert_eq!(result.status().as_u16(), 422);
    let body: Value = result.json().await?;
    assert_eq!(
        body.get("error").and_then(Value::as_str),
        Some("this loom does not consume \"letter\" records: it consumes [\"parcel\"]")
    );
    Ok(())
}

/// A store that cannot save.
#[derive(Debug)]
struct Full;

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the shelf is full")
    }
}

impl Error for Full {}

/// A store that keeps what was produced and refuses every record.
#[derive(Default)]
struct NoRoom(MemoryStore<Parcel>);

impl Store<Parcel> for NoRoom {
    type Error = Full;

    fn holds(&self, id: &str) -> Result<bool, Full> {
        let Ok(holds) = self.0.holds(id);
        Ok(holds)
    }

    fn named(&self, arrival: &Envelope) -> Result<Option<Held<Parcel>>, Full> {
        let Ok(named) = self.0.named(arrival);
        Ok(named)
    }

    fn number(&mut self) -> Result<u64, Full> {
        let Ok(number) = self.0.number();
        Ok(number)
    }

    fn commanded(&self, number: u64) -> Result<Option<Held<Parcel>>, Full> {
        let Ok(held) = self.0.commanded(number);
        Ok(held)
    }

    fn due(&self, now: u64) -> Result<Vec<Held<Parcel>>, Full> {
        let Ok(due) = self.0.due(now);
        Ok(due)
    }

    fn save(&mut self, _held: Held<Parcel>, _wake: Option<u64>) -> Result<(), Full> {
        Err(Full)
    }

    fn forget(&mut self, id: &str) -> Result<(), Full> {
        let Ok(()) = self.0.forget(id);
        Ok(())
    }

    fn append(&mut self, produced: Vec<Envelope>) -> Result<Vec<Envelope>, Full> {
        let Ok(appended) = self.0.append(produced);
        Ok(appended)
    }

    fn next_wake(&self) -> Result<Option<u64>, Full> {
        Ok(None)
    }
}

impl Served<Parcel> for NoRoom {
    fn held_of(&self, record_type: &str, since: u64) -> Result<Vec<Held<Parcel>>, Full> {
        let Ok(held) = self.0.held_of(record_type, since);
        Ok(held)
    }

    fn produced_of(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, Full> {
        let Ok(produced) = self.0.produced_of(record_type, since);
        Ok(produced)
    }
}

/// **`LOOM-host`** / **`LOOM-http-submit`.** The store is the host's, and
/// any store will do. A post the store could not keep is a 500, the loom's own
/// failure, so a sender is never told a record is held when it is not: the
/// result carries the store's own words, and the loom holds no parcel.
#[tokio::test]
async fn looms_host_post_the_store_cannot_keep_is_not_replied_201() -> TestResult {
    let loom = serve(NoRoom::default()).await?;
    let client = reqwest::Client::new();

    let result = post_to(&client, loom.base_url(), &parcel("p-1", 250)).await?;

    assert_eq!(result.status().as_u16(), 500);
    let body: Value = result.json().await?;
    assert_eq!(
        body.get("error").and_then(Value::as_str),
        Some("record store: the shelf is full")
    );
    assert!(holds(&client, loom.base_url(), "parcel").await?.is_empty());
    assert_eq!(loom.steps(), 1);
    Ok(())
}

/// **`LOOM-construct`.** Parts that do not make a loom do not start one: the
/// start replies with each reason, and nothing is served.
#[tokio::test]
async fn looms_host_does_not_start_what_is_not_a_loom() -> TestResult {
    let mut parts = post_parts()?;
    if let Some(row) = parts.table.first_mut() {
        row.effects.push("shout".to_string());
    }

    let started = weave::start_at(
        ("127.0.0.1", 0),
        parts,
        MemoryStore::new(),
        &[],
        HostConfig::default(),
    )
    .await;

    let Err(error) = started else {
        return Err("a loom naming an effect nothing carries out was started".into());
    };
    assert!(error.to_string().contains("shout"), "{error}");
    Ok(())
}
