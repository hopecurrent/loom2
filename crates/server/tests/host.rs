//! Running looms step their records, over real HTTP.
//!
//! **`LOOM-host`** / **`LOOM-http-submit`** / **`LOOM-entry`.** `POST
//! /records` calls `step` with the envelope and replies with the step's
//! result: the record is placed in its entry state and takes its first open
//! way out in that same step. Later steps move it on. A loom serves each
//! record it holds under the record's type as it stands now, so a test
//! watches a record move by polling: a bounded wait, a few milliseconds a
//! try. No interval paces a loom: the host calls `step` when a record
//! arrives, when an upstream poll returns records, and when the wake time
//! the last step returned passes.

mod example;
mod support;

use std::error::Error;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use loom_core::{Envelope, LoomManifest};
use loom_engine::construct::Binding;
use loom_server::command::Leaves;
use loom_server::host::start_at;
use loom_server::http::{self, HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use loom_server::weave::{ENTERED_AT, HostConfig, Poll, RunningLoom};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A poll of each upstream every few milliseconds. No test outlives the dev
/// loom's lease.
const FAST: HostConfig = HostConfig {
    poll: Poll::Every(Duration::from_millis(5)),
    notify: Vec::new(),
    leaves: Leaves::none(),
    folder: None,
    document: true,
};

/// No poll within the life of a test: the first is an hour after the start.
/// Nothing else waits for it.
const STILL: HostConfig = HostConfig {
    poll: Poll::Every(Duration::from_secs(3_600)),
    notify: Vec::new(),
    leaves: Leaves::none(),
    folder: None,
    document: true,
};

/// How long the dev loom's lease lasts, in milliseconds: the dev example's
/// thirty minutes.
fn lease_ms() -> Result<u64, Failure> {
    Ok(u64::try_from(example::THIRTY_MINUTES.as_millis())?)
}

/// What these tests read of a work item the dev loom holds.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct WorkItem {
    id: String,
    state: String,
}

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 1_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A dev loom with no upstream: each record type it consumes is posted, and
/// placed in the entry state that is for it.
async fn dev(config: HostConfig) -> Result<RunningLoom, std::io::Error> {
    let posted = [
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "returned"),
        Binding::posted("admission", "admitted"),
        Binding::posted("rejection", "rejected"),
    ];
    start_at(
        &example::path("dev"),
        ("127.0.0.1", 0),
        None,
        &posted,
        config,
    )
    .await
}

/// A dev loom that takes a posted `work-item`, and one from the upstream at
/// `inbox`, in `queued`.
async fn dev_polling(inbox: &str, config: HostConfig) -> Result<RunningLoom, std::io::Error> {
    let bindings = [
        Binding::posted("work-item", "queued"),
        Binding::upstream(inbox, "work-item", "queued"),
    ];
    start_at(
        &example::path("dev"),
        ("127.0.0.1", 0),
        None,
        &bindings,
        config,
    )
    .await
}

fn envelope(id: &str, record_type: &str, record: Value) -> Envelope {
    Envelope {
        input: None,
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
    let mut item = example::work_item(id, "fix", &[], &["src/"]);
    item["state"] = json!(state);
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

/// The one work item the loom at `base` holds, as it stands now.
async fn the_work_item(client: &reqwest::Client, base: &str) -> Result<WorkItem, Failure> {
    let held = holds(client, base, "work-item").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    Ok(serde_json::from_value(held[0].record.clone())?)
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
/// placed in `queued` and has taken the one way out open there. A poll
/// returns the item claimed, its lease, and no candidate.
#[tokio::test]
async fn looms_http_submit_steps_the_work_item_before_it_replies() -> TestResult {
    let loom = dev(STILL).await?;
    let client = reqwest::Client::new();

    let result = post(&client, loom.base_url(), &work_item("wi-still", "queued")?).await?;

    assert_eq!(result.status().as_u16(), 201);
    let item = the_work_item(&client, loom.base_url()).await?;
    assert!(CLAIMED.contains(&item.state.as_str()), "{}", item.state);
    let leases = poll(&client, loom.base_url(), "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    assert!(
        leases[0].id.starts_with("wi-still::lease::"),
        "{}",
        leases[0].id
    );
    assert!(
        poll(&client, loom.base_url(), "candidate")
            .await?
            .is_empty()
    );

    Ok(())
}

/// **`LOOM-ladder`** / **`LOOM-effects`.** After the dev loom's steps have
/// run, a posted work item has moved by the one row open from each state it
/// was in, and by nothing else: `queued`, `leased`, never out of that order,
/// with a lease produced that ends a lease length after the claim.
///
/// The item stops at `leased`, and that is expected: until a runner sends a
/// `work-result` that names it, no step takes it further while its lease
/// stands, and the loom produces no candidate.
#[tokio::test]
async fn looms_ladder_dev_steps_take_a_posted_work_item_to_leased_and_no_further() -> TestResult {
    const ORDER: [&str; 2] = ["queued", "leased"];
    let loom = dev(FAST).await?;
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
    let leases = poll(&client, loom.base_url(), "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    let expiry = leases[0].record.get("lease_expiry").and_then(Value::as_u64);
    let expiry = expiry.ok_or("the lease has no expiry")?;
    assert!(
        (before + lease_ms()?..=after + lease_ms()?).contains(&expiry),
        "expiry {expiry} not a lease after a claim between {before} and {after}"
    );

    // Several more steps leave it where it is.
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

/// **`LOOM-http-submit`** / **`LOOM-entry`.** The same envelope submitted
/// twice is idempotent: the second is replied to with 201, one work item is held, and
/// it was claimed once.
#[tokio::test]
async fn looms_http_submit_same_envelope_twice_holds_one_work_item() -> TestResult {
    let loom = dev(STILL).await?;
    let client = reqwest::Client::new();

    for time in ["first", "second"] {
        let result = post(&client, loom.base_url(), &work_item("wi-twice", "queued")?).await?;
        assert_eq!(result.status().as_u16(), 201, "{time}");
    }

    let item = the_work_item(&client, loom.base_url()).await?;
    assert!(CLAIMED.contains(&item.state.as_str()), "{}", item.state);
    assert_eq!(poll(&client, loom.base_url(), "lease").await?.len(), 1);

    Ok(())
}

/// **`LOOM-entry`.** The state a sender wrote is not read. A fresh work item
/// posted with `"state": "done"` is placed in `queued`, and one posted with
/// no state at all is too: each is claimed from there, as only a queued work
/// item is, and neither is served as `done`.
#[tokio::test]
async fn looms_entry_posted_work_item_saying_done_is_placed_in_queued() -> TestResult {
    let loom = dev(STILL).await?;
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

    let held = holds(&client, loom.base_url(), "work-item").await?;
    let ids: Vec<&str> = held.iter().map(|held| held.id.as_str()).collect();
    assert_eq!(ids, ["wi-says-done", "wi-says-nothing"]);
    for held in &held {
        let state = held.record.get("state").and_then(Value::as_str);
        assert!(
            state.is_some_and(|state| CLAIMED.contains(&state)),
            "{}: {state:?}",
            held.id
        );
    }
    // Claimed out of `queued`: a lease was produced for each.
    let leases = poll(&client, loom.base_url(), "lease").await?;
    let leased: Vec<&str> = leases
        .iter()
        .filter_map(|lease| lease.depends_on.first())
        .map(String::as_str)
        .collect();
    assert_eq!(leased, ["wi-says-done", "wi-says-nothing"]);

    Ok(())
}

/// **`LOOM-weave-cycle`.** A dev loom whose upstream cannot be reached
/// starts, and keeps moving the records it is handed: the failed poll costs
/// the loom nothing but the poll.
#[tokio::test]
async fn looms_weave_cycle_dev_loom_moves_records_while_its_upstream_is_down() -> TestResult {
    // Nothing listens on port 1.
    let loom = dev_polling("http://127.0.0.1:1", FAST).await?;
    let client = reqwest::Client::new();

    let result = post(&client, loom.base_url(), &work_item("wi-alone", "queued")?).await?;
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

    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-http-poll`.** A work item the dev loom has
/// claimed is leased out over HTTP: a poll for `lease` returns one envelope,
/// whose `dependsOn` names the work item and whose expiry is a lease length
/// after the claim.
#[tokio::test]
async fn looms_effects_claimed_work_item_is_polled_as_one_lease() -> TestResult {
    let loom = dev(FAST).await?;
    let client = reqwest::Client::new();
    let before = unix_ms()?;
    let result = post(&client, loom.base_url(), &work_item("wi-leased", "queued")?).await?;
    assert_eq!(result.status().as_u16(), 201);

    let mut leases = Vec::new();
    for _ in 0..TRIES {
        leases = poll(&client, loom.base_url(), "lease").await?;
        if !leases.is_empty() {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }

    assert_eq!(leases.len(), 1, "{leases:?}");
    assert!(
        leases[0].id.starts_with("wi-leased::lease::"),
        "{}",
        leases[0].id
    );
    assert_eq!(leases[0].depends_on, ["wi-leased"]);
    assert_eq!(leases[0].produced_by, loom.manifest().id);
    let after = unix_ms()?;
    let expiry = leases[0].record.get("lease_expiry").and_then(Value::as_u64);
    let expiry = expiry.ok_or("the lease has no expiry")?;
    assert!(
        (before + lease_ms()?..=after + lease_ms()?).contains(&expiry),
        "expiry {expiry} not a lease after a claim between {before} and {after}"
    );
    assert_eq!(
        leases[0].record,
        json!({
            "id": "wi-leased",
            "repository": null,
            "base": null,
            "brief_path": null,
            "allowed_paths": ["src/"],
            "red_tests": [],
            "lease_expiry": expiry,
        })
    );

    Ok(())
}

/// **`LOOM-http-submit`.** A work-item envelope whose record the dev loom
/// cannot read, because it is not a JSON object, is a shape error: 400,
/// naming `record`, and nothing is held for it.
#[tokio::test]
async fn looms_http_submit_unreadable_record_replies_400_and_names_record() -> TestResult {
    let loom = dev(STILL).await?;
    let client = reqwest::Client::new();
    let unreadable = envelope("wi-odd", "work-item", json!(7));

    let result = post(&client, loom.base_url(), &unreadable).await?;

    assert_eq!(result.status().as_u16(), 400);
    let body: Value = result.json().await?;
    assert_eq!(
        body.get("error").and_then(Value::as_str),
        Some("invalid record")
    );
    assert!(
        holds(&client, loom.base_url(), "work-item")
            .await?
            .is_empty()
    );

    Ok(())
}

/// **`LOOM-envelope-poll`** / **`LOOM-weave-no-orchestrator`** /
/// **`LOOM-weave-reverify`** / **`LOOM-entry`** / **`LOOM-http-held`.** A
/// dev loom pointed at an
/// upstream polls it: a work item the upstream serves is placed in
/// `queued`, whatever state the upstream gave it, is moved by the steps from
/// there, and is served by the dev loom as it then stands. A
/// record the dev loom cannot read is left out and does not cost it the one
/// it can.
#[tokio::test]
async fn looms_envelope_poll_dev_loom_takes_work_items_from_its_upstream() -> TestResult {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let inbox = format!("http://{}", listener.local_addr()?);
    let manifest = LoomManifest {
        name: "inbox".to_string(),
        id: "inbox::host-test".to_string(),
        consumes: Vec::new(),
        produces: vec!["work-item".to_string()],
        gate: "none".to_string(),
        endpoint: inbox.clone(),
    };
    let stand_in = support::StandIn::new();
    stand_in.hold(envelope("wi-odd", "work-item", json!(7)));
    stand_in.hold(work_item("wi-polled", "returned")?);
    let app = http::router(manifest, stand_in.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let loom = dev_polling(&inbox, FAST).await?;
    let client = reqwest::Client::new();
    let mut held = Vec::new();
    for _ in 0..TRIES {
        held = holds(&client, loom.base_url(), "work-item").await?;
        if held
            .iter()
            .any(|held| held.record.get("state") == Some(&json!("leased")))
        {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    server.abort();

    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].produced_by, "inbox");
    let item = the_work_item(&client, loom.base_url()).await?;
    assert_eq!(
        (item.id.as_str(), item.state.as_str()),
        ("wi-polled", "leased")
    );
    // It was sent as `returned`, and was never placed there: no candidate.
    assert!(
        poll(&client, loom.base_url(), "candidate")
            .await?
            .is_empty()
    );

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

/// **`LOOM-host`.** An idle loom is not stepped. A loom with no upstream and
/// nothing posted makes no call to `step` over a quiet second. A posted work
/// item brings one: the post, which claims it. Then the next wake time is
/// the end of the lease, and over another quiet second the host calls
/// nothing.
#[tokio::test]
async fn looms_host_idle_loom_makes_no_step_calls() -> TestResult {
    const QUIET: Duration = Duration::from_secs(1);
    let loom = dev(FAST).await?;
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

/// **`LOOM-host`.** An upstream poll that returns nothing calls no `step`:
/// a loom polling an upstream with nothing to give, every few milliseconds,
/// is as idle as one with no upstream.
#[tokio::test]
async fn looms_host_poll_that_returns_nothing_makes_no_step_call() -> TestResult {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let inbox = format!("http://{}", listener.local_addr()?);
    let manifest = LoomManifest {
        name: "inbox".to_string(),
        id: "inbox::host-test".to_string(),
        consumes: Vec::new(),
        produces: vec!["work-item".to_string()],
        gate: "none".to_string(),
        endpoint: inbox.clone(),
    };
    let stand_in = support::StandIn::new();
    let app = http::router(manifest, stand_in.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let loom = dev_polling(&inbox, FAST).await?;
    let client = reqwest::Client::new();

    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(loom.steps(), 0);

    // Once the upstream has a work item, the poll that returns it steps.
    stand_in.hold(work_item("wi-late", "queued")?);
    let mut held = Vec::new();
    for _ in 0..TRIES {
        held = holds(&client, loom.base_url(), "work-item").await?;
        if !held.is_empty() {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    server.abort();
    assert_eq!(held.len(), 1, "{held:?}");
    assert!(loom.steps() >= 1);

    Ok(())
}

/// **`LOOM-host`.** The host's tasks belong to the running loom and are
/// stopped by the loom's shutdown: `shutdown` returns once they and the
/// server have ended, and the address replies no more. A loom that is
/// dropped stops the same way.
#[tokio::test]
async fn looms_host_shutdown_stops_the_stepping_and_the_server() -> TestResult {
    let client = reqwest::Client::new();

    let loom = dev(FAST).await?;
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

    let loom = dev(FAST).await?;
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
    let held = holds(client, base, "work-item").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    let state = held[0].record.get("state").and_then(Value::as_str);
    let entered_at = held[0].record.get(ENTERED_AT).and_then(Value::as_u64);
    Ok((
        state.ok_or("the served record has no state")?.to_string(),
        entered_at.ok_or("the served record does not say when it entered its state")?,
    ))
}

/// **`LOOM-host`** / **`LOOM-http-poll`.** A held record is served with the
/// time it entered the state it is in, so a person can see how long it has
/// waited. It is never earlier than the post that brought the record; once
/// steps have moved the record, the time is that of the step that last did,
/// and then it stands, however often the record is polled.
#[tokio::test]
async fn looms_host_served_record_says_when_it_entered_its_state() -> TestResult {
    let client = reqwest::Client::new();

    let still = dev(STILL).await?;
    let before = unix_ms()?;
    post(&client, still.base_url(), &work_item("wi-seen", "queued")?).await?;
    let (state, claimed_at) = served_entry(&client, still.base_url()).await?;
    assert!(CLAIMED.contains(&state.as_str()), "{state}");
    assert!((before..=unix_ms()?).contains(&claimed_at), "{claimed_at}");

    let moving = dev(FAST).await?;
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
