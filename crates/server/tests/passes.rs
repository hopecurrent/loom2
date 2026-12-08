//! Running looms move their records in passes on a tick, over real HTTP.
//!
//! **`LOOM-loop`** / **`LOOM-http-submit`.** `POST /records` gates, stores
//! and answers; the record is moved afterwards, by the loom's own passes. A
//! loom serves each record it holds under the record's type as it stands
//! now, so a test watches a record move by polling: a bounded wait, a few
//! milliseconds a try. Where a test needs a record that has certainly not
//! moved, the loom's tick is an hour.

use std::error::Error;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use loom_core::{Envelope, LoomManifest};
use loom_server::domains::dev::WorkItem;
use loom_server::http::{self, MANIFEST_PATH, RECORDS_PATH};
use loom_server::weave::{LoomConfig, RunningLoom, start_dev_at};
use serde_json::{Value, json};
use tokio::net::TcpListener;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How long the leases in this file last, in milliseconds.
const LEASE_MS: u64 = 60_000;

/// A pass every few milliseconds, and a lease no test outlives.
const FAST: LoomConfig = LoomConfig {
    tick: Duration::from_millis(5),
    lease: Duration::from_millis(LEASE_MS),
};

/// No pass within the life of a test: the first is an hour after the start.
const STILL: LoomConfig = LoomConfig {
    tick: Duration::from_secs(3_600),
    lease: Duration::from_millis(LEASE_MS),
};

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 1_000;
const PAUSE: Duration = Duration::from_millis(5);

async fn dev(upstreams: &[String], config: LoomConfig) -> Result<RunningLoom, std::io::Error> {
    start_dev_at(("127.0.0.1", 0), upstreams, config).await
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
    let mut item = WorkItem::new(id, "fix", Vec::new(), vec!["src/".to_string()]);
    item.state = state.to_string();
    Ok(envelope(id, "work-item", serde_json::to_value(item)?))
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

/// The one work item the loom at `base` holds, as it stands now.
async fn the_work_item(client: &reqwest::Client, base: &str) -> Result<WorkItem, Failure> {
    let held = poll(client, base, "work-item").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    Ok(serde_json::from_value(held[0].record.clone())?)
}

fn unix_ms() -> Result<u64, Failure> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(u64::try_from(since.as_millis())?)
}

/// **`LOOM-http-submit`** / **`LOOM-loop`.** `POST /records` on the dev loom
/// gates, stores and answers while the work item is still `queued`: the
/// request does not walk it through the table. With no pass yet run, a poll
/// returns the item as it was posted, unleased, and no candidate.
#[tokio::test]
async fn looms_http_submit_answers_while_the_work_item_is_still_queued() -> TestResult {
    let loom = dev(&[], STILL).await?;
    let client = reqwest::Client::new();

    let answer = post(&client, loom.base_url(), &work_item("wi-still", "queued")?).await?;

    assert_eq!(answer.status().as_u16(), 201);
    let item = the_work_item(&client, loom.base_url()).await?;
    assert_eq!((item.state.as_str(), item.fence), ("queued", 0));
    assert!(
        poll(&client, loom.base_url(), "candidate")
            .await?
            .is_empty()
    );

    Ok(())
}

/// **`LOOM-loop`** / **`LOOM-effects`.** After the dev loom's passes have
/// run, a posted work item has moved by the one row open from each state it
/// was in, and by nothing else: `queued`, `leased`, `running`, never out of
/// that order, with the lease the claim stamped.
///
/// The item stops at `running`, and that is expected: nothing places a
/// record in `returned` yet (plan item 15.3), so no pass takes it further
/// while its lease stands, and the loom produces no candidate.
#[tokio::test]
async fn looms_loop_dev_passes_take_a_posted_work_item_to_running_and_no_further() -> TestResult {
    const ORDER: [&str; 3] = ["queued", "leased", "running"];
    let loom = dev(&[], FAST).await?;
    let client = reqwest::Client::new();

    let before = unix_ms()?;
    let answer = post(&client, loom.base_url(), &work_item("wi-moves", "queued")?).await?;
    assert_eq!(answer.status().as_u16(), 201);

    // Every state seen on the way, each no earlier in the order than the last.
    let mut reached = 0;
    for _ in 0..TRIES {
        let item = the_work_item(&client, loom.base_url()).await?;
        let at = ORDER.iter().position(|state| *state == item.state);
        let at = at.ok_or_else(|| format!("the item is in {:?}", item.state))?;
        assert!(at >= reached, "{:?} after {:?}", item.state, ORDER[reached]);
        reached = at;
        if item.state == "running" {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    let after = unix_ms()?;
    assert_eq!(ORDER[reached], "running");

    let item = the_work_item(&client, loom.base_url()).await?;
    assert!(
        (before + LEASE_MS..=after + LEASE_MS).contains(&item.fence),
        "fence {} not a lease after a claim between {before} and {after}",
        item.fence
    );

    // Several more passes leave it where it is.
    for _ in 0..10 {
        tokio::time::sleep(PAUSE).await;
        assert_eq!(the_work_item(&client, loom.base_url()).await?, item);
    }
    assert!(
        poll(&client, loom.base_url(), "candidate")
            .await?
            .is_empty()
    );

    Ok(())
}

/// **`LOOM-http-submit`.** A duplicate ID is idempotent on a loom that moves
/// records in passes: the second envelope answers 201 and the first is the
/// one held.
#[tokio::test]
async fn looms_http_submit_duplicate_id_keeps_the_first_work_item() -> TestResult {
    let loom = dev(&[], STILL).await?;
    let client = reqwest::Client::new();

    for state in ["queued", "returned"] {
        let answer = post(&client, loom.base_url(), &work_item("wi-twice", state)?).await?;
        assert_eq!(answer.status().as_u16(), 201, "{state}");
    }

    assert_eq!(
        the_work_item(&client, loom.base_url()).await?.state,
        "queued"
    );

    Ok(())
}

/// **`LOOM-http-submit`.** A work-item envelope whose record the dev loom
/// cannot read as a work item is a shape error: 400, naming `record`, and
/// nothing is held for it.
#[tokio::test]
async fn looms_http_submit_unreadable_record_answers_400_and_names_record() -> TestResult {
    let loom = dev(&[], STILL).await?;
    let client = reqwest::Client::new();
    let unreadable = envelope("wi-odd", "work-item", json!({ "kind": 7 }));

    let answer = post(&client, loom.base_url(), &unreadable).await?;

    assert_eq!(answer.status().as_u16(), 400);
    let body: Value = answer.json().await?;
    assert_eq!(
        body.get("error").and_then(Value::as_str),
        Some("invalid record")
    );
    assert!(
        poll(&client, loom.base_url(), "work-item")
            .await?
            .is_empty()
    );

    Ok(())
}

/// **`LOOM-envelope-poll`** / **`LOOM-weave-no-orchestrator`** /
/// **`LOOM-weave-reverify`.** A dev loom pointed at an upstream polls it in
/// its passes: a work item the upstream serves, already sent back with
/// nothing red, is ingested, becomes a candidate, and is served by the dev
/// loom as it then stands. A record the dev loom cannot read is left out
/// and does not cost it the one it can.
#[tokio::test]
async fn looms_envelope_poll_dev_loom_takes_work_items_from_its_upstream() -> TestResult {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let inbox = format!("http://{}", listener.local_addr()?);
    let manifest = LoomManifest {
        name: "inbox".to_string(),
        id: "inbox::passes-test".to_string(),
        consumes: Vec::new(),
        produces: vec!["work-item".to_string()],
        gate: "none".to_string(),
        endpoint: inbox.clone(),
    };
    let store = http::store();
    store
        .lock()
        .map_err(|_| std::io::Error::other("record store poisoned"))?
        .extend([
            envelope("wi-odd", "work-item", json!({ "kind": 7 })),
            work_item("wi-polled", "returned")?,
        ]);
    let app = http::router(manifest, store);
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let loom = dev(&[inbox], FAST).await?;
    let client = reqwest::Client::new();
    let mut candidates = Vec::new();
    for _ in 0..TRIES {
        candidates = poll(&client, loom.base_url(), "candidate").await?;
        if !candidates.is_empty() {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    server.abort();

    assert_eq!(candidates.len(), 1, "{candidates:?}");
    assert_eq!(candidates[0].id, "wi-polled::candidate");
    assert_eq!(candidates[0].depends_on, ["wi-polled"]);
    assert_eq!(candidates[0].produced_by, loom.manifest().id);
    let item = the_work_item(&client, loom.base_url()).await?;
    assert_eq!(
        (item.id.as_str(), item.state.as_str()),
        ("wi-polled", "candidate")
    );

    Ok(())
}

/// Whether anything still answers at `base`, asked until it does not.
async fn stops_answering(client: &reqwest::Client, base: &str) -> bool {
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

/// **`LOOM-loop`.** The tick belongs to the running loom and is stopped by
/// the loom's shutdown: `shutdown` returns once the tick task and the server
/// have ended, and the address answers no more. A loom that is dropped
/// stops the same way.
#[tokio::test]
async fn looms_loop_shutdown_stops_the_tick_and_the_server() -> TestResult {
    let client = reqwest::Client::new();

    let loom = dev(&[], FAST).await?;
    let base = loom.base_url().to_string();
    assert_eq!(
        post(&client, &base, &work_item("wi-stop", "queued")?)
            .await?
            .status()
            .as_u16(),
        201
    );
    tokio::time::timeout(Duration::from_secs(10), loom.shutdown()).await?;
    assert!(stops_answering(&client, &base).await);

    let loom = dev(&[], FAST).await?;
    let base = loom.base_url().to_string();
    assert!(
        client
            .get(format!("{base}{MANIFEST_PATH}"))
            .send()
            .await
            .is_ok()
    );
    drop(loom);
    assert!(stops_answering(&client, &base).await);

    Ok(())
}
