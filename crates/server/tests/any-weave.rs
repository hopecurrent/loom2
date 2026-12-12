//! The host serves any weave (decision 0003).
//!
//! **`STOE-host`** / **`STOE-construct`.** The stoe here is none of the
//! examples: its record type and its weave are written in this
//! file, and nothing outside this file knows them. It is started by the same
//! `stoe::start_at` every stoe is started by, with a store and no upstream,
//! and it is posted to and read over real HTTP. No engine file and no host
//! file was changed to serve it.

mod support;

use std::error::Error;
use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use stoe_core::StoeManifest;
use stoe_engine::construct::StoeParts;
use stoe_engine::define::Weave;
use stoe_engine::{Engine, Held, MemoryStore, Stepped, Store};
use stoe_host::AsItStands;
use stoe_host::keep::{self, Keep, Work};
use stoe_server::http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use stoe_server::stoe::{self, HostConfig, RunningStoe, Served};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 1_000;
const PAUSE: Duration = Duration::from_millis(5);

/// How long a parcel waits on the shelf.
const SHELVED_FOR: Duration = Duration::from_millis(60);

/// A parcel: a weight the sender may give. The state it is in is kept
/// beside it (decision 0025, point 8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Parcel {
    #[serde(default)]
    grams: u64,
}

/// A parcel is shelved at once, waits on the shelf, and is then held for
/// collection.
#[rustfmt::skip]
fn post() -> Weave {
    Weave::new()
        .start("sorting")
        .state("sorting")
            .go("shelved")
        .state("shelved")
            .after(SHELVED_FOR).go("held")
        .into()
}

/// The parts of [`post`].
fn post_parts() -> Result<StoeParts<Parcel>, Failure> {
    Ok(post()
        .parts("post")
        .map_err(|errors| format!("{errors:?}"))?)
}

/// The post stoe, served on a random localhost port over `store`.
async fn serve<S>(store: S) -> Result<RunningStoe, Failure>
where
    S: Keep<Parcel> + Send + 'static,
{
    let config = HostConfig::default();
    Ok(stoe::start_at(("127.0.0.1", 0), post_parts()?, store, config).await?)
}

/// A parcel of `grams`, posted with the `Idempotency-Key` `id`.
fn parcel(id: &str, grams: u64) -> (String, Value) {
    // The state a sender writes is not read.
    (
        format!("\"{id}\""),
        json!({ "state": "held", "grams": grams }),
    )
}

async fn post_to(
    client: &reqwest::Client,
    base: &str,
    (key, record): &(String, Value),
) -> Result<reqwest::Response, reqwest::Error> {
    client
        .post(format!("{base}{RECORDS_PATH}"))
        .header("Idempotency-Key", key)
        .json(record)
        .send()
        .await
}

/// The records the stoe at the address holds, as they stand: what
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

fn state_of(one: &AsItStands) -> Option<&str> {
    Some(one.state.as_str())
}

/// **`STOE-host`.** A third stoe, defined in this file, is served by the
/// generic start: its manifest is its weave's, a posted parcel is
/// placed in the weave's entry state and moved by its first way out
/// before the post is replied to.
/// The host then sleeps until the shelf's timeout and steps the parcel to
/// `held` on its own: no interval, and no upstream, brought that step.
#[tokio::test]
async fn stoe_host_serves_a_stoe_defined_in_the_test() -> TestResult {
    let stoe = serve(MemoryStore::new()).await?;
    let client = reqwest::Client::new();

    let manifest: StoeManifest = client
        .get(format!("{}{MANIFEST_PATH}", stoe.base_url()))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(manifest.name, "post");
    assert_eq!(manifest.id, format!("post::{}", stoe.base_url()));
    assert_eq!(manifest.endpoint, stoe.base_url());

    let result = post_to(&client, stoe.base_url(), &parcel("p-1", 250)).await?;
    assert_eq!(result.status().as_u16(), 201);
    // The reply is the ID the store handed out, not the post's key.
    let reply: Value = result.json().await?;
    assert_eq!(reply, json!({ "id": "1" }));

    // Placed in `sorting`, whatever the sender wrote, and shelved by the
    // step the post was.
    let held = holds(&client, stoe.base_url()).await?;
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].id, "1");
    assert_eq!(held[0].record.get("grams"), Some(&json!(250)));
    let shelved_at = support::millis_of(&held[0].since);
    let shelved_at = shelved_at.ok_or("the parcel does not say when it was shelved")?;

    // The shelf's timeout is a way out: the host wakes for it.
    let mut held = Vec::new();
    for _ in 0..TRIES {
        held = holds(&client, stoe.base_url()).await?;
        if held.first().and_then(state_of) == Some("held") {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    assert_eq!(held.first().and_then(state_of), Some("held"), "{held:?}");
    let held_at = support::millis_of(&held[0].since);
    let held_at = held_at.ok_or("the parcel does not say when it was held")?;
    let waited = u64::try_from(SHELVED_FOR.as_millis())?;
    assert!(
        held_at >= shelved_at + waited,
        "held at {held_at}, shelved at {shelved_at}"
    );

    // The post, and the wake at the timeout: the host called `step` twice
    // or, when its sleep ended a moment early, three times. Then nothing is
    // due, and it calls no more.
    let steps = stoe.steps();
    assert!((2..=3).contains(&steps), "{steps} steps");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(stoe.steps(), steps);

    // A record's type is not read: a letter is taken as a parcel is.
    let mut letter = parcel("l-1", 20);
    letter.1["type"] = json!("letter");
    let result = post_to(&client, stoe.base_url(), &letter).await?;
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
/// and refuses only the write that says a post's key was sent.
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

/// No post's key is ever kept: a step that would keep one keeps nothing.
impl Keep<Parcel> for NoRoom {
    fn sent(&self, _: &str) -> Result<Option<String>, Full> {
        Ok(None)
    }

    fn one_write<E>(
        engine: &mut Engine<Parcel, Self>,
        key: Option<&str>,
        work: impl Work<Parcel, Self, E>,
    ) -> Result<Result<Stepped, E>, Full> {
        let before = engine.store().0.clone();
        let stepped = work(engine);
        let undone = match &stepped {
            Ok(done) => keep::kept(key, done).is_some(),
            Err(_) => true,
        };
        if undone {
            engine.store_mut().0 = before;
        }
        match (&stepped, undone) {
            (Ok(_), true) => Err(Full),
            _ => Ok(stepped),
        }
    }
}

impl Served<Parcel> for NoRoom {
    fn every_held(&self) -> Result<Vec<Held<Parcel>>, Full> {
        let Ok(held) = self.0.every_held();
        Ok(held)
    }
}

/// **`STOE-host`** / **`STOE-http-submit`.** The store is the host's, and
/// any store will do. A post the store could not keep is a 500, the stoe's own
/// failure, so a sender is never told a record is held when it is not: the
/// result carries the store's own words, and the stoe holds no parcel. A
/// store that held the parcel and could not keep that its post's key was
/// sent (`STOE-arrival`) is a 500 too.
#[tokio::test]
async fn stoe_host_post_the_store_cannot_keep_is_not_replied_201() -> TestResult {
    let stoe = serve(NoRoom::default()).await?;
    let client = reqwest::Client::new();

    let result = post_to(&client, stoe.base_url(), &parcel("p-1", 250)).await?;

    assert_eq!(result.status().as_u16(), 500);
    let body: Value = result.json().await?;
    assert_eq!(
        body.get("error").and_then(Value::as_str),
        Some("record store: the shelf is full")
    );
    assert!(holds(&client, stoe.base_url()).await?.is_empty());
    assert_eq!(stoe.steps(), 1);

    let unnoted = serve(NoRoom(MemoryStore::new(), true)).await?;
    let result = post_to(&client, unnoted.base_url(), &parcel("p-1", 250)).await?;
    assert_eq!(result.status().as_u16(), 500);
    let body: Value = result.json().await?;
    assert_eq!(body["error"], "record store: the shelf is full");
    Ok(())
}

/// **`STOE-construct`.** Parts that do not make a stoe do not start one: the
/// start replies with each reason, and nothing is served. A name that is
/// not one is a reason.
#[tokio::test]
async fn stoe_host_does_not_start_what_is_not_a_stoe() -> TestResult {
    let mut parts = post_parts()?;
    parts.manifest.name = "Not A Name".to_string();
    let started = stoe::start_at(
        ("127.0.0.1", 0),
        parts,
        MemoryStore::new(),
        HostConfig::default(),
    )
    .await;

    let Err(error) = started else {
        return Err("a stoe with a name that is not one was started".into());
    };
    assert!(error.to_string().contains("Not A Name"), "{error}");
    Ok(())
}
