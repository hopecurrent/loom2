//! End-to-end tests for the ci example over real HTTP.
//!
//! Each test starts the ci loom from `examples/definitions/ci.json` on port 0, posts a candidate envelope with
//! `POST /records` or points the loom at a dev loom to poll, and reads the
//! outcome back with `GET /records/{admission,rejection}`.
//!
//! **`LOOM-host`.** The loom moves a candidate in its own steps: the submit
//! is one call to `step`, the host calls again for as long as the candidate
//! can move, and the test polls until an outcome is served — a bounded wait,
//! a few milliseconds a try. The loom's upstreams are polled through `HttpUpstream` and what
//! comes back is handed to `step`; no test here steps a loom or writes an
//! outcome by hand.

mod example;

use std::error::Error;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::construct::Binding;
use loom_server::command::Leaves;
use loom_server::host::start_at;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::{HostConfig, Poll, RunningLoom};
use serde::{Deserialize, Serialize};
use serde_json::json;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

const CANDIDATE: &str = "candidate";
const ADMISSION: &str = "admission";
const REJECTION: &str = "rejection";

/// A poll of each upstream every few milliseconds.
const FAST: HostConfig = HostConfig {
    poll: Poll::Every(Duration::from_millis(5)),
    notify: Vec::new(),
    leaves: Leaves::none(),
    folder: None,
    document: true,
};

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 1_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A ci loom that takes a posted candidate, and one from each of
/// `upstreams`, in `queued`.
async fn ci(upstreams: &[String], config: HostConfig) -> Result<RunningLoom, std::io::Error> {
    let mut bindings = vec![Binding::posted(CANDIDATE, "queued")];
    for upstream in upstreams {
        bindings.push(Binding::upstream(upstream, CANDIDATE, "queued"));
    }
    start_at(
        &example::path("ci"),
        ("127.0.0.1", 0),
        None,
        &bindings,
        config,
    )
    .await
}

/// A candidate, as these tests write one and read one back: the ci loom's
/// records are JSON, and these are the fields its table reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Candidate {
    id: String,
    state: String,
    merge_ok: bool,
    type_ok: bool,
    lint_ok: bool,
}

fn candidate(id: &str, merge_ok: bool, type_ok: bool, lint_ok: bool) -> Candidate {
    Candidate {
        id: id.to_string(),
        state: "queued".to_string(),
        merge_ok,
        type_ok,
        lint_ok,
    }
}

/// An envelope of `record_type` whose ID is `id` and whose record is `record`.
fn envelope<R>(id: &str, record_type: &str, record: R) -> Envelope<R> {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "upstream::e2e".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record,
    }
}

/// `POST /records` one envelope and expect it stored.
async fn post<R: Serialize>(
    client: &reqwest::Client,
    base: &str,
    envelope: &Envelope<R>,
) -> TestResult {
    let response = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(envelope)
        .send()
        .await?;
    assert_eq!(response.status().as_u16(), 201, "{}", envelope.id);
    Ok(())
}

/// `GET /records/{record_type}?since=0`, with each record read as a candidate.
async fn poll(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope<Candidate>>, reqwest::Error> {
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
) -> Result<Vec<Envelope<Candidate>>, reqwest::Error> {
    client
        .get(format!("{base}{HELD_PATH}/{record_type}"))
        .send()
        .await?
        .json()
        .await
}

/// Poll until the loom's steps have produced an envelope of `record_type`.
async fn await_outcome(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope<Candidate>>, Failure> {
    for _ in 0..TRIES {
        let envelopes = poll(client, base, record_type).await?;
        if !envelopes.is_empty() {
            return Ok(envelopes);
        }
        tokio::time::sleep(PAUSE).await;
    }
    // Reached only when the loom never produces one, which fails the test.
    Err(format!("the ci loom produced no {record_type} envelope").into())
}

/// **`LOOM-ladder`** / **`LOOM-http-submit`** / **`LOOM-http-poll`.** A
/// candidate whose merge, type, and lint checks all pass is admitted by the
/// loom's steps, and the admission is served over real HTTP.
#[tokio::test]
async fn ci_loom_admits_candidate_when_all_checks_are_green() -> TestResult {
    let loom = ci(&[], FAST).await?;
    let client = reqwest::Client::new();
    let posted = envelope(
        "cand-admit",
        CANDIDATE,
        candidate("cand-admit", true, true, true),
    );
    post(&client, loom.base_url(), &posted).await?;

    let admissions = await_outcome(&client, loom.base_url(), ADMISSION).await?;

    assert_eq!(admissions.len(), 1);
    let admission = &admissions[0];
    assert!(
        admission.id.starts_with("cand-admit::admission::"),
        "{}",
        admission.id
    );
    assert_eq!(admission.envelope_type, ADMISSION);
    assert_eq!(admission.produced_by, loom.manifest().id);
    assert_eq!(admission.depends_on, ["cand-admit"]);
    assert_eq!(admission.record.state, "admitted");
    assert!(poll(&client, loom.base_url(), REJECTION).await?.is_empty());
    // The candidate itself is served as it now stands.
    let held = holds(&client, loom.base_url(), CANDIDATE).await?;
    assert_eq!(held.len(), 1);
    assert_eq!(
        (held[0].id.as_str(), held[0].record.state.as_str()),
        ("cand-admit", "admitted")
    );

    Ok(())
}

/// **`LOOM-guard`** / **`LOOM-http-poll`.** A candidate whose lint check
/// fails is rejected, not admitted, and the rejection is visible over HTTP.
/// The three checks are whatever the candidate carries.
#[tokio::test]
async fn ci_loom_rejects_candidate_when_lint_fails() -> TestResult {
    let loom = ci(&[], FAST).await?;
    let client = reqwest::Client::new();
    let posted = envelope(
        "cand-reject",
        CANDIDATE,
        candidate("cand-reject", true, true, false),
    );
    post(&client, loom.base_url(), &posted).await?;

    let rejections = await_outcome(&client, loom.base_url(), REJECTION).await?;

    assert_eq!(rejections.len(), 1);
    let rejection = &rejections[0];
    assert_eq!(rejection.envelope_type, REJECTION);
    assert_eq!(rejection.produced_by, loom.manifest().id);
    assert_eq!(rejection.depends_on, ["cand-reject"]);
    assert_eq!(rejection.record.state, "rejected");
    assert!(!rejection.record.lint_ok);
    assert!(poll(&client, loom.base_url(), ADMISSION).await?.is_empty());

    Ok(())
}

/// **`LOOM-http-submit`** / **`LOOM-host`.** `POST /records` on the ci loom
/// is one call to `step`: by the time it replies, the candidate has been
/// placed in `queued` and has taken the one way out open there. A poll
/// returns the candidate, with every check as it was posted, never `queued`.
#[tokio::test]
async fn looms_http_submit_steps_the_candidate_before_it_replies() -> TestResult {
    let loom = ci(&[], FAST).await?;
    let client = reqwest::Client::new();
    let posted = envelope(
        "cand-still",
        CANDIDATE,
        candidate("cand-still", true, true, true),
    );

    post(&client, loom.base_url(), &posted).await?;

    let held = holds(&client, loom.base_url(), CANDIDATE).await?;
    assert_eq!(held.len(), 1);
    let mut as_posted = held[0].record.clone();
    as_posted.state = posted.record.state.clone();
    assert_eq!(as_posted, posted.record);
    assert_ne!(held[0].record.state, "queued");
    assert!(poll(&client, loom.base_url(), REJECTION).await?.is_empty());

    Ok(())
}

/// **`LOOM-envelope-poll`** / **`LOOM-weave-no-orchestrator`** /
/// **`LOOM-host`.** The ci loom polls the dev loom it is pointed at over
/// HTTP, and moves what it finds: a work item posted to the dev
/// loom alone comes out of the ci loom as an admission that depends on the
/// dev loom's candidate. Nothing hands the ci loom a candidate.
///
/// **`LOOM-entry`.** The work is stood in for by what a runner would send
/// back: a `work-result` that names the work item, which the dev
/// loom holds in `returned` as a record of its own.
#[tokio::test]
async fn looms_envelope_poll_ci_loom_polls_the_dev_loom_and_admits_what_it_finds() -> TestResult {
    let posted = [
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "returned"),
    ];
    let dev = start_at(&example::path("dev"), ("127.0.0.1", 0), None, &posted, FAST).await?;
    let loom = ci(&[dev.base_url().to_string()], FAST).await?;
    let client = reqwest::Client::new();
    let item = example::work_item("wi-polled", "fix", &[], &[]);
    let mut result = envelope(
        "wi-polled::result",
        "work-result",
        json!({
            "id": "wi-polled",
            "red_tests": [],
            "allowed_paths": [],
            "green_tests": [],
            "changed_files": [],
        }),
    );
    result.produced_by = "runner::e2e".to_string();
    result.depends_on = vec!["wi-polled".to_string()];

    post(
        &client,
        dev.base_url(),
        &envelope("wi-polled", "work-item", item),
    )
    .await?;
    post(&client, dev.base_url(), &result).await?;
    let admissions = await_outcome(&client, loom.base_url(), ADMISSION).await?;

    assert_eq!(admissions.len(), 1);
    let candidates = poll(&client, dev.base_url(), CANDIDATE).await?;
    assert_eq!(candidates.len(), 1);
    assert!(
        candidates[0]
            .id
            .starts_with("wi-polled::result::candidate::"),
        "{}",
        candidates[0].id
    );
    assert!(
        admissions[0]
            .id
            .starts_with(&format!("{}::admission::", candidates[0].id)),
        "{}",
        admissions[0].id
    );
    assert_eq!(admissions[0].depends_on, [candidates[0].id.as_str()]);
    assert_eq!(admissions[0].produced_by, loom.manifest().id);
    assert_eq!(admissions[0].record.state, "admitted");
    // The polled candidate is held by the ci loom, and served as it stands.
    let held = holds(&client, loom.base_url(), CANDIDATE).await?;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].produced_by, dev.manifest().id);
    assert_eq!(held[0].record.state, "admitted");

    Ok(())
}

/// **`LOOM-weave-cycle`.** A ci loom whose upstream cannot be reached starts,
/// and keeps moving the records it is handed: the failed poll costs the loom
/// nothing but the poll.
#[tokio::test]
async fn looms_weave_cycle_ci_loom_moves_records_while_its_upstream_is_down() -> TestResult {
    // Nothing listens on port 1.
    let loom = ci(&["http://127.0.0.1:1".to_string()], FAST).await?;
    let client = reqwest::Client::new();
    let posted = envelope(
        "cand-alone",
        CANDIDATE,
        candidate("cand-alone", true, true, true),
    );

    post(&client, loom.base_url(), &posted).await?;
    let admissions = await_outcome(&client, loom.base_url(), ADMISSION).await?;

    assert_eq!(admissions.len(), 1);
    assert_eq!(admissions[0].depends_on, ["cand-alone"]);

    Ok(())
}
