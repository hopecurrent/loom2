//! End-to-end weave tests: a dev loom and a CI loom over real HTTP.
//!
//! Each test binds both looms to a random localhost port, posts a work item to
//! dev, takes the candidate dev produced, and posts it to CI. The assertions
//! follow the chain by envelope `dependsOn`, not by shared process state.
//!
//! **`LOOM-loop`.** A loom moves a record in passes on a tick, not inside the
//! request that delivers it, so a test posts and then polls until the record
//! has moved: a bounded wait, a few milliseconds a try. The looms tick every
//! few milliseconds here.

use std::{error::Error, time::Duration};

use loom_core::{Envelope, LoomManifest};
use loom_server::{
    domains::{ci::Candidate, dev::WorkItem},
    http::{MANIFEST_PATH, RECORDS_PATH},
    weave::{LoomConfig, RunningLoom, start_ci_at, start_dev_at},
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A pass every few milliseconds, and a lease no test outlives.
const FAST: LoomConfig = LoomConfig {
    tick: Duration::from_millis(5),
    lease: Duration::from_secs(60),
};

async fn start_pair(
    with_upstream: bool,
) -> Result<(RunningLoom, RunningLoom), Box<dyn Error + Send + Sync>> {
    let dev = start_dev_at(("127.0.0.1", 0), &[], FAST).await?;
    let upstreams: Vec<String> = with_upstream
        .then(|| dev.base_url().to_string())
        .into_iter()
        .collect();
    let ci = start_ci_at(("127.0.0.1", 0), &upstreams, FAST).await?;
    Ok((dev, ci))
}

/// A work item the runner has sent back with its red test green.
///
/// It is posted as `returned`, standing in for the work: nothing places a
/// record in `returned` yet (plan item 15.3), and a queued item stops at
/// `running`. From `returned` the dev loom's passes take it through the
/// finish gate to `candidate`.
fn work_item_envelope(id: &str, produced_at: u64) -> Result<Envelope, serde_json::Error> {
    let mut item = WorkItem::new(
        id,
        "fix",
        vec!["weave-login".to_string()],
        vec!["src/".to_string()],
    );
    item.state = "returned".to_string();
    item.green_tests = vec!["weave-login".to_string()];
    item.changed_files = vec!["src/weave.rs".to_string()];

    Ok(Envelope {
        id: id.to_string(),
        envelope_type: "work-item".to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at,
        depends_on: Vec::new(),
        record: serde_json::to_value(item)?,
    })
}

async fn get_manifest(
    client: &reqwest::Client,
    base_url: &str,
) -> Result<LoomManifest, Box<dyn Error + Send + Sync>> {
    Ok(client
        .get(format!("{base_url}{MANIFEST_PATH}"))
        .send()
        .await?
        .json()
        .await?)
}

async fn post_envelope(
    client: &reqwest::Client,
    base_url: &str,
    envelope: &Envelope,
) -> TestResult {
    let response = client
        .post(format!("{base_url}{RECORDS_PATH}"))
        .json(envelope)
        .send()
        .await?;
    assert_eq!(response.status().as_u16(), 201);
    Ok(())
}

async fn poll_records(
    client: &reqwest::Client,
    base_url: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, Box<dyn Error + Send + Sync>> {
    Ok(client
        .get(format!("{base_url}{RECORDS_PATH}/{record_type}?since=0"))
        .send()
        .await?
        .json()
        .await?)
}

async fn wait_for_records(
    client: &reqwest::Client,
    base_url: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, Box<dyn Error + Send + Sync>> {
    for _ in 0..1_000 {
        let envelopes = poll_records(client, base_url, record_type).await?;
        if !envelopes.is_empty() {
            return Ok(envelopes);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    Err(std::io::Error::other(format!(
        "timed out waiting for {record_type} records at {base_url}"
    ))
    .into())
}

/// **`LOOM-loop`** / **`LOOM-envelope-poll`.** The full weave, moved only by
/// the looms' passes: a work item posted to dev becomes a candidate, that
/// candidate is admitted by CI, and the chain links by envelope dependency.
#[tokio::test]
async fn weave_happy_path_work_item_becomes_admission() -> TestResult {
    let (dev, ci) = start_pair(true).await?;
    let client = reqwest::Client::new();

    // The manifests advertise the dev -> ci edge.
    let dev_manifest = get_manifest(&client, dev.base_url()).await?;
    assert_eq!(dev_manifest.consumes, vec!["work-item".to_string()]);
    assert_eq!(dev_manifest.produces, vec!["candidate".to_string()]);
    assert_eq!(dev_manifest.endpoint, dev.base_url());

    let ci_manifest = get_manifest(&client, ci.base_url()).await?;
    assert_eq!(ci_manifest.consumes, vec!["candidate".to_string()]);
    assert_eq!(
        ci_manifest.produces,
        vec!["admission".to_string(), "rejection".to_string()]
    );

    // POST a work-item to dev.
    let work_item = work_item_envelope("wi-happy", 1_000)?;
    post_envelope(&client, dev.base_url(), &work_item).await?;

    // Poll dev for the candidate it produced.
    let candidates = wait_for_records(&client, dev.base_url(), "candidate").await?;
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].envelope_type, "candidate");
    assert_eq!(candidates[0].depends_on, vec![work_item.id.clone()]);

    let candidate: Candidate = serde_json::from_value(candidates[0].record.clone())?;
    assert_eq!(candidate.id, "wi-happy");
    assert!(candidate.checks_green());

    // POST the candidate to CI. CI also polls dev; the duplicate is
    // idempotent, so the same candidate ID still yields one admission.
    post_envelope(&client, ci.base_url(), &candidates[0]).await?;

    // Poll CI for the admission.
    let admissions = wait_for_records(&client, ci.base_url(), "admission").await?;
    assert_eq!(admissions.len(), 1);
    assert_eq!(admissions[0].envelope_type, "admission");
    assert_eq!(admissions[0].depends_on, vec![candidates[0].id.clone()]);

    let admitted: Candidate = serde_json::from_value(admissions[0].record.clone())?;
    assert_eq!(admitted.id, candidate.id);
    assert_eq!(admitted.state, "admitted");

    // A green candidate produces no rejection.
    let rejections = poll_records(&client, ci.base_url(), "rejection").await?;
    assert!(rejections.is_empty());

    Ok(())
}

/// **`LOOM-loop`** / **`LOOM-weave-reverify`.** The rejection path: CI
/// re-verifies in its passes a candidate whose lint check fails and
/// produces a rejection envelope instead of an admission.
#[tokio::test]
async fn weave_rejection_path_lint_failure_produces_rejection() -> TestResult {
    // No upstream poller here: the candidate CI acts on is the one this test
    // posts, so a lint failure cannot be overtaken by dev's green copy.
    let (dev, ci) = start_pair(false).await?;
    let client = reqwest::Client::new();

    let work_item = work_item_envelope("wi-reject", 2_000)?;
    post_envelope(&client, dev.base_url(), &work_item).await?;

    let candidates = wait_for_records(&client, dev.base_url(), "candidate").await?;
    assert_eq!(candidates.len(), 1);

    let mut candidate: Candidate = serde_json::from_value(candidates[0].record.clone())?;
    assert!(candidate.checks_green());
    candidate.lint_ok = false;

    let mut rejected_candidate = candidates[0].clone();
    rejected_candidate.record = serde_json::to_value(&candidate)?;
    post_envelope(&client, ci.base_url(), &rejected_candidate).await?;

    let rejections = wait_for_records(&client, ci.base_url(), "rejection").await?;
    assert_eq!(rejections.len(), 1);
    assert_eq!(rejections[0].envelope_type, "rejection");
    assert_eq!(
        rejections[0].depends_on,
        vec![rejected_candidate.id.clone()]
    );

    let rejected: Candidate = serde_json::from_value(rejections[0].record.clone())?;
    assert_eq!(rejected.id, "wi-reject");
    assert_eq!(rejected.state, "rejected");
    assert!(!rejected.lint_ok);

    let admissions = poll_records(&client, ci.base_url(), "admission").await?;
    assert!(admissions.is_empty());

    Ok(())
}
