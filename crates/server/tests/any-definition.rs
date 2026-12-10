//! The host serves any definition (decision 0003).
//!
//! **`LOOM-host`** / **`LOOM-construct`.** The loom here is none of the
//! examples: its record type and its definition are written in this
//! file, and nothing outside this file knows them. It is started by the same
//! `weave::start_at` every loom is started by, with a store and no upstream,
//! and it is posted to and read over real HTTP. No engine file and no host
//! file was changed to serve it.

use std::error::Error;
use std::fmt;
use std::time::Duration;

use loom_core::{Envelope, LoomManifest, Stateful};
use loom_engine::AsItStands;
use loom_engine::construct::LoomParts;
use loom_engine::define::Definition;
use loom_engine::{Held, MemoryStore, Store};
use loom_server::http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use loom_server::weave::{self, ENTERED_AT, HostConfig, RunningLoom, Sent, Served};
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

/// A parcel is shelved at once, waits on the shelf, and is then held for
/// collection.
#[rustfmt::skip]
fn post() -> Definition {
    Definition::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .after(SHELVED_FOR).go("held")
        .into()
}

/// The parts of [`post`].
fn post_parts() -> Result<LoomParts<Parcel>, Failure> {
    Ok(post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?)
}

/// The post loom, served on a random localhost port over `store`.
async fn serve<S>(store: S) -> Result<RunningLoom, Failure>
where
    S: Sent<Parcel> + Send + 'static,
{
    let config = HostConfig::default();
    Ok(weave::start_at(("127.0.0.1", 0), post_parts()?, store, config).await?)
}

fn parcel(id: &str, grams: u64) -> Envelope {
    Envelope {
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

/// The records the loom at the address holds, as they stand: what
/// `GET /held` serves.
async fn holds(client: &reqwest::Client, base: &str) -> Result<Vec<AsItStands>, reqwest::Error> {
    let held: Vec<AsItStands> = client
        .get(format!("{base}{HELD_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    Ok(held)
}

fn state_of(envelope: &AsItStands) -> Option<&str> {
    envelope.record.get("state").and_then(Value::as_str)
}

/// **`LOOM-host`.** A third loom, defined in this file, is served by the
/// generic start: its manifest is its definition's, a posted parcel is
/// placed in the definition's entry state and moved by its first way out
/// before the post is replied to.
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
    assert_eq!(manifest.endpoint, loom.base_url());

    let result = post_to(&client, loom.base_url(), &parcel("p-1", 250)).await?;
    assert_eq!(result.status().as_u16(), 201);
    // The reply is the ID the store handed out, not the envelope's.
    let reply: Value = result.json().await?;
    assert_eq!(reply, json!({ "id": "1" }));

    // Placed in `sorting`, whatever the sender wrote, and shelved by the
    // step the post was.
    let held = holds(&client, loom.base_url()).await?;
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].id, "1");
    assert_eq!(held[0].record.get("grams"), Some(&json!(250)));
    let shelved_at = held[0].record.get(ENTERED_AT).and_then(Value::as_u64);
    let shelved_at = shelved_at.ok_or("the parcel does not say when it was shelved")?;

    // The shelf's timeout is a way out: the host wakes for it.
    let mut held = Vec::new();
    for _ in 0..TRIES {
        held = holds(&client, loom.base_url()).await?;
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

    // The post, and the wake at the timeout: the host called `step` twice
    // or, when its sleep ended a moment early, three times. Then nothing is
    // due, and it calls no more.
    let steps = loom.steps();
    assert!((2..=3).contains(&steps), "{steps} steps");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(loom.steps(), steps);

    // An envelope's type is not read: a letter is taken as a parcel is.
    let mut letter = parcel("l-1", 20);
    letter.envelope_type = "letter".to_string();
    let result = post_to(&client, loom.base_url(), &letter).await?;
    assert_eq!(result.status().as_u16(), 201);
    let reply: Value = result.json().await?;
    assert_eq!(reply, json!({ "id": "2" }));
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

/// A store that refuses every record, or, when it is `true`, keeps them
/// and refuses only the write that says an envelope was sent.
#[derive(Default)]
struct NoRoom(MemoryStore<Parcel>, bool);

impl Store<Parcel> for NoRoom {
    type Error = Full;

    fn id(&mut self) -> Result<String, Full> {
        let Ok(id) = self.0.id();
        Ok(id)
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

    fn save(&mut self, held: Held<Parcel>, wake: Option<u64>) -> Result<(), Full> {
        if !self.1 {
            return Err(Full);
        }
        let Ok(()) = self.0.save(held, wake);
        Ok(())
    }

    fn forget(&mut self, id: &str) -> Result<(), Full> {
        let Ok(()) = self.0.forget(id);
        Ok(())
    }

    fn next_wake(&self) -> Result<Option<u64>, Full> {
        Ok(None)
    }
}

impl Sent<Parcel> for NoRoom {
    fn write_held(&mut self, sent: Option<(&str, &str)>) -> Result<(), Full> {
        match sent {
            Some(_) => Err(Full),
            None => Ok(()),
        }
    }
}

impl Served<Parcel> for NoRoom {
    fn every_held(&self) -> Result<Vec<Held<Parcel>>, Full> {
        let Ok(held) = self.0.every_held();
        Ok(held)
    }
}

/// **`LOOM-host`** / **`LOOM-http-submit`.** The store is the host's, and
/// any store will do. A post the store could not keep is a 500, the loom's own
/// failure, so a sender is never told a record is held when it is not: the
/// result carries the store's own words, and the loom holds no parcel. A
/// store that held the parcel and could not keep that its envelope was
/// sent (`LOOM-arrival`) is a 500 too.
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
    assert!(holds(&client, loom.base_url()).await?.is_empty());
    assert_eq!(loom.steps(), 1);

    let unnoted = serve(NoRoom(MemoryStore::new(), true)).await?;
    let result = post_to(&client, unnoted.base_url(), &parcel("p-1", 250)).await?;
    assert_eq!(result.status().as_u16(), 500);
    let body: Value = result.json().await?;
    assert_eq!(body["error"], "record store: the shelf is full");
    Ok(())
}

/// **`LOOM-construct`.** Parts that do not make a loom do not start one: the
/// start replies with each reason, and nothing is served. A name that is
/// not one is a reason.
#[tokio::test]
async fn looms_host_does_not_start_what_is_not_a_loom() -> TestResult {
    let mut parts = post_parts()?;
    parts.manifest.name = "Not A Name".to_string();
    let started = weave::start_at(
        ("127.0.0.1", 0),
        parts,
        MemoryStore::new(),
        HostConfig::default(),
    )
    .await;

    let Err(error) = started else {
        return Err("a loom with a name that is not one was started".into());
    };
    assert!(error.to_string().contains("Not A Name"), "{error}");
    Ok(())
}
