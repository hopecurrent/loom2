//! End-to-end weave tests: a dev loom and a ci loom over real HTTP, each the
//! other's upstream (`LOOM-weave-cycle`), started from the examples in
//! `examples/definitions/`.
//!
//! Each test binds both looms to a random localhost port and points them at
//! each other. It posts a work item to the dev loom, and then what a runner
//! would send back for its lease. Everything after that is the looms' own
//! steps: no test here writes a state, and the state a sender writes is not
//! read (`LOOM-entry`). Each reply is held as a record of its own, and the
//! work item it names hears of it (`LOOM-input`).
//!
//! **`LOOM-host`.** A loom's host calls `step` when something arrives and
//! when a record is due, so a test posts and then polls until the record has
//! moved: a bounded wait, a few milliseconds a try. The looms poll each
//! other every few milliseconds here.

mod example;

use std::{error::Error, time::Duration};

use loom_core::{Envelope, LoomManifest};
use loom_engine::construct::Binding;
use loom_server::{
    command::Leaves,
    host,
    http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH},
    weave::{HostConfig, Poll, RunningLoom},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A poll every few milliseconds. No test outlives the dev loom's lease.
const FAST: HostConfig = HostConfig {
    poll: Poll::Every(Duration::from_millis(5)),
    notify: Vec::new(),
    leaves: Leaves::none(),
    folder: None,
    document: true,
};

/// What these tests read of a work item the dev loom holds.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct WorkItem {
    id: String,
    state: String,
    red_tests: Vec<String>,
    allowed_paths: Vec<String>,
}

/// Whether a candidate's merge, type and lint checks are all green.
fn checks_green(candidate: &Value) -> bool {
    ["merge_ok", "type_ok", "lint_ok"]
        .iter()
        .all(|check| candidate[check] == json!(true))
}

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 2_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A dev loom and a ci loom. The dev loom polls the ci loom; the ci loom
/// polls the dev loom when `ci_polls_dev`.
///
/// Both addresses are bound before either loom starts, so each can be told
/// the other's. The dev loom starts first, pointed at a ci loom that does
/// not reply yet.
async fn start_pair(ci_polls_dev: bool) -> Result<(RunningLoom, RunningLoom), Failure> {
    let dev_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let ci_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let dev_url = format!("http://{}", dev_listener.local_addr()?);
    let ci_url = format!("http://{}", ci_listener.local_addr()?);

    // **`LOOM-entry`.** Neither definition names the other: each host is
    // told where what arrives is placed.
    let to_dev = [
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "returned"),
        Binding::upstream(&ci_url, "admission", "admitted"),
        Binding::upstream(&ci_url, "rejection", "rejected"),
    ];
    let dev = host::start_on(&example::path("dev"), dev_listener, None, &to_dev, FAST)?;
    let mut to_ci = vec![Binding::posted("candidate", "queued")];
    if ci_polls_dev {
        to_ci.push(Binding::upstream(&dev_url, "candidate", "queued"));
    }
    let ci = host::start_on(&example::path("ci"), ci_listener, None, &to_ci, FAST)?;
    Ok((dev, ci))
}

fn envelope(
    id: &str,
    record_type: &str,
    produced_by: &str,
    depends_on: &[&str],
    record: Value,
) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: produced_by.to_string(),
        produced_at: 1_000,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record,
    }
}

/// A work item as its author sends it: one red test, one allowed path, and
/// no state.
fn work_item(id: &str) -> Envelope {
    envelope(
        id,
        "work-item",
        "inbox",
        &[],
        json!({
            "id": id,
            "kind": "fix",
            "red_tests": ["weave-login"],
            "allowed_paths": ["src/"],
        }),
    )
}

/// What the runner sends back for `lease`, a lease of the work item `id`:
/// the whole of its result, with the red test green and one file changed
/// inside the allowed path, and no state. It names the lease.
fn work_result(id: &str, lease: &Envelope) -> Envelope {
    envelope(
        &format!("{id}::result"),
        "work-result",
        "runner::weave-e2e",
        &[&lease.id],
        json!({
            "id": id,
            "red_tests": ["weave-login"],
            "allowed_paths": ["src/"],
            "green_tests": ["weave-login"],
            "changed_files": ["src/weave.rs"],
        }),
    )
}

async fn get_manifest(client: &reqwest::Client, base_url: &str) -> Result<LoomManifest, Failure> {
    Ok(client
        .get(format!("{base_url}{MANIFEST_PATH}"))
        .send()
        .await?
        .json()
        .await?)
}

async fn post(client: &reqwest::Client, base_url: &str, envelope: &Envelope) -> TestResult {
    let response = client
        .post(format!("{base_url}{RECORDS_PATH}"))
        .json(envelope)
        .send()
        .await?;
    assert_eq!(response.status().as_u16(), 201, "{}", envelope.id);
    Ok(())
}

async fn poll(
    client: &reqwest::Client,
    base_url: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, Failure> {
    Ok(client
        .get(format!("{base_url}{RECORDS_PATH}/{record_type}?since=0"))
        .send()
        .await?
        .json()
        .await?)
}

/// The records of `record_type` the loom at the address holds, as they stand.
async fn holds(
    client: &reqwest::Client,
    base_url: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, Failure> {
    Ok(client
        .get(format!("{base_url}{HELD_PATH}/{record_type}"))
        .send()
        .await?
        .json()
        .await?)
}

/// The one lease the dev loom at `base_url` has produced.
async fn the_lease(client: &reqwest::Client, base_url: &str) -> Result<Envelope, Failure> {
    let mut leases = poll(client, base_url, "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    leases.pop().ok_or_else(|| "no lease".into())
}

/// Poll until the loom at `base_url` serves an envelope of `record_type`.
async fn wait_for(
    client: &reqwest::Client,
    base_url: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, Failure> {
    for _ in 0..TRIES {
        let envelopes = poll(client, base_url, record_type).await?;
        if !envelopes.is_empty() {
            return Ok(envelopes);
        }
        tokio::time::sleep(PAUSE).await;
    }
    // Reached only when the loom never serves one, which fails the test.
    Err(format!("no {record_type} at {base_url}").into())
}

/// The one work item the dev loom at `base_url` holds, as it stands now.
async fn the_work_item(client: &reqwest::Client, base_url: &str) -> Result<WorkItem, Failure> {
    let held = holds(client, base_url, "work-item").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    Ok(serde_json::from_value(held[0].record.clone())?)
}

/// Poll until the dev loom's one work item is in `state`, and return every
/// state it was seen in on the way, each once, in the order seen.
async fn wait_for_state(
    client: &reqwest::Client,
    base_url: &str,
    state: &str,
) -> Result<Vec<String>, Failure> {
    let mut seen: Vec<String> = Vec::new();
    for _ in 0..TRIES {
        let item = the_work_item(client, base_url).await?;
        if seen.last() != Some(&item.state) {
            seen.push(item.state.clone());
        }
        if item.state == state {
            return Ok(seen);
        }
        tokio::time::sleep(PAUSE).await;
    }
    // Reached only when the item never gets there, which fails the test.
    Err(format!("the work item never reached {state:?}: it went {seen:?}").into())
}

/// **`LOOM-weave-cycle`** / **`LOOM-input`** / **`LOOM-step`.** The whole
/// cycle, with both looms each other's upstream and no state written by the
/// test. A work item posted to the dev loom is claimed. A `work-result` from
/// the runner, naming its lease, is held in `returned` as a record of its
/// own and replies to the work item; with its red test green it is the
/// candidate. The ci loom polls the candidate and admits it; the dev loom
/// polls the admission, holds it in `admitted`, and the work item it names
/// is `done`.
#[tokio::test]
async fn looms_weave_cycle_work_item_reaches_done_through_both_looms() -> TestResult {
    let (dev, ci) = start_pair(true).await?;
    let client = reqwest::Client::new();

    // The manifests advertise both edges of the cycle.
    let dev_manifest = get_manifest(&client, dev.base_url()).await?;
    assert_eq!(
        dev_manifest.consumes,
        ["work-item", "work-result", "admission", "rejection"]
    );
    assert_eq!(dev_manifest.produces, ["lease", "candidate"]);
    assert_eq!(dev_manifest.endpoint, dev.base_url());
    let ci_manifest = get_manifest(&client, ci.base_url()).await?;
    assert_eq!(ci_manifest.consumes, ["candidate"]);
    assert_eq!(ci_manifest.produces, ["admission", "rejection"]);

    post(&client, dev.base_url(), &work_item("wi-happy")).await?;
    wait_for_state(&client, dev.base_url(), "leased").await?;
    let sent = the_work_item(&client, dev.base_url()).await?;

    let lease = the_lease(&client, dev.base_url()).await?;
    assert!(lease.id.starts_with("wi-happy::lease::"), "{}", lease.id);
    post(&client, dev.base_url(), &work_result("wi-happy", &lease)).await?;
    let seen = wait_for_state(&client, dev.base_url(), "done").await?;
    assert_eq!(seen.first().map(String::as_str), Some("checking"));

    // One work item, and its data is what it was when it was leased:
    // nothing the runner sent was copied onto it.
    let mut item = the_work_item(&client, dev.base_url()).await?;
    assert_eq!(item.id, "wi-happy");
    assert_eq!(item.red_tests, ["weave-login"]);
    assert_eq!(item.allowed_paths, ["src/"]);
    item.state = "leased".to_string();
    assert_eq!(item, sent);

    // The chain links by envelope dependency, loom to loom.
    let candidates = poll(&client, dev.base_url(), "candidate").await?;
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    let candidate = candidates[0].id.as_str();
    assert!(
        candidate.starts_with("wi-happy::result::candidate::"),
        "{candidate}"
    );
    assert_eq!(candidates[0].depends_on, ["wi-happy::result", "wi-happy"]);
    assert_eq!(candidates[0].produced_by, dev.manifest().id);
    let admissions = poll(&client, ci.base_url(), "admission").await?;
    assert_eq!(admissions.len(), 1, "{admissions:?}");
    let admission = admissions[0].id.as_str();
    assert!(
        admission.starts_with(&format!("{candidate}::admission::")),
        "{admission}"
    );
    assert_eq!(admissions[0].depends_on, [candidate]);
    assert_eq!(admissions[0].produced_by, ci.manifest().id);
    let admitted = &admissions[0].record;
    assert_eq!(admitted["state"], "admitted");
    assert_eq!(admitted["id"], "wi-happy");
    assert!(poll(&client, ci.base_url(), "rejection").await?.is_empty());

    // The work-result and the admission are records of the dev loom, each
    // held under its own ID in the state its own way through left it in.
    for (record_type, id, state) in [
        ("work-result", "wi-happy::result", "candidate"),
        ("admission", admission, "admitted"),
    ] {
        let held = holds(&client, dev.base_url(), record_type).await?;
        assert_eq!(held.len(), 1, "{record_type}: {held:?}");
        assert_eq!(held[0].id, id);
        assert_eq!(held[0].record["state"], state);
    }
    assert!(
        holds(&client, dev.base_url(), "rejection")
            .await?
            .is_empty()
    );

    // `done` is where it stays, and a reply that arrives late does not move
    // it: the same result under a new ID is held, and names a work item
    // that listens for nothing.
    let mut late = work_result("wi-happy", &lease);
    late.id = "wi-happy::result-again".to_string();
    post(&client, dev.base_url(), &late).await?;
    for _ in 0..10 {
        tokio::time::sleep(PAUSE).await;
        assert_eq!(the_work_item(&client, dev.base_url()).await?.state, "done");
    }
    assert_eq!(
        holds(&client, dev.base_url(), "work-result").await?.len(),
        2
    );

    Ok(())
}

/// **`LOOM-weave-cycle`** / **`LOOM-weave-reverify`** / **`LOOM-input`.**
/// The rejection path. The ci loom re-verifies the candidate it is handed,
/// whose lint check fails, and produces a rejection. The dev loom polls the
/// rejection, holds it in `rejected`, and the work item it names goes back
/// to the queue, where it is claimed again. It is never `done`.
#[tokio::test]
async fn looms_weave_cycle_rejected_work_item_goes_back_to_the_queue() -> TestResult {
    // The ci loom does not poll the dev loom here: the candidate it acts on
    // is the one this test hands it, with the lint check failed.
    let (dev, ci) = start_pair(false).await?;
    let client = reqwest::Client::new();

    post(&client, dev.base_url(), &work_item("wi-reject")).await?;
    wait_for_state(&client, dev.base_url(), "leased").await?;
    let lease = the_lease(&client, dev.base_url()).await?;
    post(&client, dev.base_url(), &work_result("wi-reject", &lease)).await?;

    let candidates = wait_for(&client, dev.base_url(), "candidate").await?;
    assert_eq!(candidates.len(), 1);
    assert_eq!(
        the_work_item(&client, dev.base_url()).await?.state,
        "checking"
    );
    let first_lease = poll(&client, dev.base_url(), "lease").await?;
    assert_eq!(first_lease.len(), 1, "{first_lease:?}");
    let expiry = |lease: &Envelope| lease.record.get("lease_expiry").and_then(Value::as_u64);
    let first_expiry = expiry(&first_lease[0]).ok_or("the first lease has no expiry")?;

    assert!(checks_green(&candidates[0].record));
    let mut failing = candidates[0].clone();
    failing.record["lint_ok"] = json!(false);
    post(&client, ci.base_url(), &failing).await?;

    let rejections = wait_for(&client, ci.base_url(), "rejection").await?;
    assert_eq!(rejections.len(), 1);
    assert!(
        rejections[0]
            .id
            .starts_with(&format!("{}::rejection::", candidates[0].id)),
        "{}",
        rejections[0].id
    );
    assert_eq!(rejections[0].depends_on, [candidates[0].id.as_str()]);
    let rejected = &rejections[0].record;
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(rejected["lint_ok"], false);
    assert!(poll(&client, ci.base_url(), "admission").await?.is_empty());

    // Back through the queue to a second claim.
    let seen = wait_for_state(&client, dev.base_url(), "leased").await?;
    assert!(!seen.iter().any(|state| state == "done"), "{seen:?}");
    let item = the_work_item(&client, dev.base_url()).await?;
    assert_eq!(item.id, "wi-reject");
    assert_eq!(item.red_tests, ["weave-login"]);
    // The rejection is a record of the dev loom, held where it was placed.
    let held = holds(&client, dev.base_url(), "rejection").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].record["state"], "rejected");
    // The second claim produced a second lease, beside the first: a record
    // of its own, produced later, which ends no sooner than the first.
    let leases = poll(&client, dev.base_url(), "lease").await?;
    assert_eq!(leases.len(), 2, "{leases:?}");
    assert_eq!(leases[0].id, first_lease[0].id);
    assert_ne!(leases[1].id, leases[0].id);
    assert_eq!(leases[1].depends_on, ["wi-reject"]);
    assert!(leases[1].produced_at > first_lease[0].produced_at);
    let second_expiry = expiry(&leases[1]).ok_or("the second lease has no expiry")?;
    assert!(
        second_expiry >= first_expiry,
        "the second lease, {second_expiry}, ends before the first, {first_expiry}"
    );

    Ok(())
}
