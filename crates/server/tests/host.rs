//! Running looms step their records, over real HTTP.
//!
//! **`LOOM-host`** / **`LOOM-http-submit`** / **`LOOM-entry`.** `POST
//! /records` calls `step` with the envelope and replies with the step's
//! result: the record is placed in its entry state and takes its first open
//! way out in that same step. Later steps move it on. A loom serves each
//! record it holds under the record's type as it stands now, so a test
//! watches a record move by polling: a bounded wait, a few milliseconds a
//! try. No interval paces a loom: the host calls `step` when a record
//! arrives, and when the wake time the last step returned passes.

mod support;

use std::error::Error;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use loom_core::Envelope;
use loom_engine::AsItStands;
use loom_engine::MemoryStore;
use loom_engine::construct::LoomParts;
use loom_engine::define::Definition;
use loom_server::command::Leaves;
use loom_server::http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use loom_server::weave::{self, HostConfig, RunningLoom};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// No leaf, and `leaves/` looked for in the working directory.
const CONFIG: HostConfig = HostConfig {
    leaves: Leaves::none(),
    folder: None,
    token: None,
    adapters: Vec::new(),
    draft_sha256: None,
};

/// What these tests read of a work item the dev loom holds: the state it
/// is in, served beside it.
#[derive(Debug, PartialEq, Eq)]
struct WorkItem {
    state: String,
}

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 1_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A dev loom, written here: a work item posted to it is placed at the
/// start, `queued`, and leased from there; a lease that runs out, after
/// thirty minutes, puts it back in the queue.
async fn dev(config: HostConfig) -> Result<RunningLoom, Failure> {
    let parts: LoomParts<Value> = Definition::new()
        .start("queued")
        .state("queued")
        .go("leased")
        .state("leased")
        .after(Duration::from_secs(30 * 60))
        .go("queued")
        .parts("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    let store = MemoryStore::new();
    Ok(weave::start_at(("127.0.0.1", 0), parts, store, config).await?)
}

fn envelope(id: &str, record_type: &str, record: Value) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record,
    }
}

/// A work-item envelope whose record is in `state`, with nothing red.
fn work_item(id: &str, state: &str) -> Result<Envelope, serde_json::Error> {
    let item = json!({ "id": id, "state": state, "kind": "fix", "allowed_paths": ["src/"] });
    Ok(envelope(id, "work-item", item))
}

async fn post(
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

/// The one work item the loom at `base` holds, as it stands now.
async fn the_work_item(client: &reqwest::Client, base: &str) -> Result<WorkItem, Failure> {
    let held = holds(client, base).await?;
    assert_eq!(held.len(), 1, "{held:?}");
    Ok(WorkItem {
        state: held[0].state.clone(),
    })
}

fn unix_ms() -> Result<u64, Failure> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(u64::try_from(since.as_millis())?)
}

/// The state a posted work item is seen in once its `POST` is replied to: it
/// has left `queued` by the way out open there.
const CLAIMED: [&str; 1] = ["leased"];

/// **`LOOM-http-submit`** / **`LOOM-host`.** `POST /records` on the dev loom
/// is one call to `step`: by the time it replies, the work item has been
/// placed in `queued` and has taken the one way out open there.
#[tokio::test]
async fn looms_http_submit_steps_the_work_item_before_it_replies() -> TestResult {
    let loom = dev(CONFIG).await?;
    let client = reqwest::Client::new();

    let result = post(&client, loom.base_url(), &work_item("wi-still", "queued")?).await?;

    assert_eq!(result.status().as_u16(), 201);
    let item = the_work_item(&client, loom.base_url()).await?;
    assert!(CLAIMED.contains(&item.state.as_str()), "{}", item.state);

    Ok(())
}

/// **`LOOM-ladder`.** After the dev loom's steps have run, a posted work
/// item has moved by the one row open from each state it was in, and by
/// nothing else: `queued`, `leased`, never out of that order, and it
/// entered `leased` when it was claimed.
///
/// The item stops at `leased`, and that is expected: no step takes it
/// further while its lease stands.
#[tokio::test]
async fn looms_ladder_dev_steps_take_a_posted_work_item_to_leased_and_no_further() -> TestResult {
    const ORDER: [&str; 2] = ["queued", "leased"];
    let loom = dev(CONFIG).await?;
    let client = reqwest::Client::new();

    let before = unix_ms()?;
    let result = post(&client, loom.base_url(), &work_item("wi-moves", "queued")?).await?;
    assert_eq!(result.status().as_u16(), 201);

    // Every state seen on the way, each no earlier in the order than the last.
    let mut reached = 0;
    for _ in 0..TRIES {
        let item = the_work_item(&client, loom.base_url()).await?;
        let at = ORDER.iter().position(|state| *state == item.state);
        let at = at.ok_or_else(|| format!("the item is in {:?}", item.state))?;
        assert!(at >= reached, "{:?} after {:?}", item.state, ORDER[reached]);
        reached = at;
        if item.state == "leased" {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    let after = unix_ms()?;
    assert_eq!(ORDER[reached], "leased");

    let item = the_work_item(&client, loom.base_url()).await?;
    let (_, entered) = served_entry(&client, loom.base_url()).await?;
    assert!(
        (before..=after).contains(&entered),
        "entered {entered}, not between {before} and {after}"
    );

    // Several more steps leave it where it is.
    for _ in 0..10 {
        tokio::time::sleep(PAUSE).await;
        assert_eq!(the_work_item(&client, loom.base_url()).await?, item);
    }

    Ok(())
}

/// **`LOOM-arrival`** / **`LOOM-http-submit`.** The same envelope posted
/// twice is held once: the host hands it to `step` once, and replies to
/// both with the ID the store handed out (R16). Two envelopes with no
/// shared ID are two records, under two IDs.
#[tokio::test]
async fn looms_arrival_same_envelope_twice_is_held_once_and_two_are_two() -> TestResult {
    let loom = dev(CONFIG).await?;
    let client = reqwest::Client::new();

    for time in ["first", "second"] {
        let result = post(&client, loom.base_url(), &work_item("wi-twice", "queued")?).await?;
        assert_eq!(result.status().as_u16(), 201, "{time}");
        assert_eq!(
            result.json::<Value>().await?,
            json!({ "id": "1" }),
            "{time}"
        );
    }
    let item = the_work_item(&client, loom.base_url()).await?;
    assert!(CLAIMED.contains(&item.state.as_str()), "{}", item.state);

    let other = post(&client, loom.base_url(), &work_item("wi-other", "queued")?).await?;
    assert_eq!(other.json::<Value>().await?, json!({ "id": "2" }));
    let held = holds(&client, loom.base_url()).await?;
    let ids: Vec<&str> = held.iter().map(|held| held.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"]);
    Ok(())
}

/// **`LOOM-entry`.** The state a sender wrote is not read. A fresh work item
/// posted with `"state": "done"` is placed in `queued`, and one posted with
/// no state at all is too: each is claimed from there, as only a queued work
/// item is, and neither is served as `done`.
#[tokio::test]
async fn looms_entry_posted_work_item_saying_done_is_placed_in_queued() -> TestResult {
    let loom = dev(CONFIG).await?;
    let client = reqwest::Client::new();
    let says_done = envelope(
        "wi-says-done",
        "work-item",
        json!({
            "id": "wi-says-done",
            "kind": "fix",
            "state": "done",
            "red_tests": [],
            "allowed_paths": [],
        }),
    );
    let says_nothing = envelope(
        "wi-says-nothing",
        "work-item",
        json!({ "id": "wi-says-nothing", "kind": "fix", "red_tests": [], "allowed_paths": [] }),
    );

    for posted in [&says_done, &says_nothing] {
        let result = post(&client, loom.base_url(), posted).await?;
        assert_eq!(result.status().as_u16(), 201, "{}", posted.id);
    }

    let held = holds(&client, loom.base_url()).await?;
    let ids: Vec<&str> = held.iter().map(|held| held.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"]);
    for held in &held {
        assert!(
            CLAIMED.contains(&held.state.as_str()),
            "{}: {}",
            held.id,
            held.state
        );
    }
    // The `state` the sender wrote is a field like any other, kept as sent
    // (decision 0025, point 8); the one that wrote none is served with none.
    assert_eq!(held[0].record.get("state"), Some(&json!("done")));
    assert_eq!(held[1].record.get("state"), None);
    Ok(())
}

/// **`LOOM-http-submit`.** A work-item envelope whose record the dev loom
/// cannot read, because it is not a JSON object, is a shape error: 400,
/// naming `record`, and nothing is held for it.
#[tokio::test]
async fn looms_http_submit_unreadable_record_replies_400_and_names_record() -> TestResult {
    let loom = dev(CONFIG).await?;
    let client = reqwest::Client::new();
    let unreadable = envelope("wi-odd", "work-item", json!(7));

    let result = post(&client, loom.base_url(), &unreadable).await?;

    assert_eq!(result.status().as_u16(), 400);
    let body: Value = result.json().await?;
    assert_eq!(
        body.get("error").and_then(Value::as_str),
        Some("invalid record")
    );
    assert!(holds(&client, loom.base_url()).await?.is_empty());

    Ok(())
}

/// Whether anything still replies at `base`, asked until it does not.
async fn stops_replying(client: &reqwest::Client, base: &str) -> bool {
    for _ in 0..TRIES {
        if client
            .get(format!("{base}{MANIFEST_PATH}"))
            .send()
            .await
            .is_err()
        {
            return true;
        }
        tokio::time::sleep(PAUSE).await;
    }
    false
}

/// **`LOOM-host`.** An idle loom is not stepped. A loom with
/// nothing posted makes no call to `step` over a quiet second. A posted work
/// item brings one: the post, which claims it. Then the next wake time is
/// the end of the lease, and over another quiet second the host calls
/// nothing.
#[tokio::test]
async fn looms_host_idle_loom_makes_no_step_calls() -> TestResult {
    const QUIET: Duration = Duration::from_secs(1);
    let loom = dev(CONFIG).await?;
    let client = reqwest::Client::new();

    tokio::time::sleep(QUIET).await;
    assert_eq!(loom.steps(), 0);

    let result = post(&client, loom.base_url(), &work_item("wi-quiet", "queued")?).await?;
    assert_eq!(result.status().as_u16(), 201);
    let mut state = String::new();
    for _ in 0..TRIES {
        state = the_work_item(&client, loom.base_url()).await?.state;
        if state == "leased" {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    assert_eq!(state, "leased");
    assert_eq!(loom.steps(), 1);

    tokio::time::sleep(QUIET).await;
    assert_eq!(loom.steps(), 1);
    // Polling the loom is reading it, not stepping it.
    assert_eq!(
        the_work_item(&client, loom.base_url()).await?.state,
        "leased"
    );
    assert_eq!(loom.steps(), 1);

    Ok(())
}

/// **`LOOM-host`.** The host's tasks belong to the running loom and are
/// stopped by the loom's shutdown: `shutdown` returns once they and the
/// server have ended, and the address replies no more. A loom that is
/// dropped stops the same way.
#[tokio::test]
async fn looms_host_shutdown_stops_the_stepping_and_the_server() -> TestResult {
    let client = reqwest::Client::new();

    let loom = dev(CONFIG).await?;
    let base = loom.base_url().to_string();
    assert_eq!(
        post(&client, &base, &work_item("wi-stop", "queued")?)
            .await?
            .status()
            .as_u16(),
        201
    );
    tokio::time::timeout(Duration::from_secs(10), loom.shutdown()).await?;
    assert!(stops_replying(&client, &base).await);

    let loom = dev(CONFIG).await?;
    let base = loom.base_url().to_string();
    assert!(
        client
            .get(format!("{base}{MANIFEST_PATH}"))
            .send()
            .await
            .is_ok()
    );
    drop(loom);
    assert!(stops_replying(&client, &base).await);

    Ok(())
}

/// When the one work item the loom at `base` holds entered its state, as
/// the loom serves it.
async fn served_entry(client: &reqwest::Client, base: &str) -> Result<(String, u64), Failure> {
    let held = holds(client, base).await?;
    assert_eq!(held.len(), 1, "{held:?}");
    // The record is served as it is held: the time is beside it.
    assert_eq!(held[0].record.get("entered_at"), None, "{held:?}");
    assert_eq!(held[0].record.get("since"), None, "{held:?}");
    let since = support::millis_of(&held[0].since);
    Ok((
        held[0].state.clone(),
        since.ok_or("the served `since` is not RFC 3339 to the millisecond")?,
    ))
}

/// **`LOOM-host`** / **`LOOM-http-held`.** A held record is served with
/// `since` beside it, in RFC 3339: the time it entered the state it is in,
/// so a person can see how long it has waited (decision 0025, point 8). It is never earlier than the post that brought the record; once
/// steps have moved the record, the time is that of the step that last did,
/// and then it stands, however often the record is polled.
#[tokio::test]
async fn looms_host_served_record_says_when_it_entered_its_state() -> TestResult {
    let client = reqwest::Client::new();

    let still = dev(CONFIG).await?;
    let before = unix_ms()?;
    post(&client, still.base_url(), &work_item("wi-seen", "queued")?).await?;
    let (state, claimed_at) = served_entry(&client, still.base_url()).await?;
    assert!(CLAIMED.contains(&state.as_str()), "{state}");
    assert!((before..=unix_ms()?).contains(&claimed_at), "{claimed_at}");

    let moving = dev(CONFIG).await?;
    post(&client, moving.base_url(), &work_item("wi-seen", "queued")?).await?;
    let mut entry = served_entry(&client, moving.base_url()).await?;
    let first_seen_at = entry.1;
    for _ in 0..TRIES {
        if entry.0 == "leased" {
            break;
        }
        tokio::time::sleep(PAUSE).await;
        entry = served_entry(&client, moving.base_url()).await?;
    }
    let (state, leased_since) = entry;
    assert_eq!(state, "leased");
    assert!(
        leased_since >= first_seen_at,
        "{leased_since} < {first_seen_at}"
    );

    // More steps, in which it stays: the time of entry does too.
    for _ in 0..5 {
        tokio::time::sleep(PAUSE).await;
        assert_eq!(
            served_entry(&client, moving.base_url()).await?,
            ("leased".to_string(), leased_since)
        );
    }
    Ok(())
}
