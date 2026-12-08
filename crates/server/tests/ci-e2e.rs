//! End-to-end tests for the CI loom over real HTTP.
//!
//! Each test binds the CI loom's router to port 0, waits for its manifest,
//! posts a candidate envelope with `POST /records`, and then runs the loom's
//! pass. A pass is `engine::run_once`: it polls the candidate back over HTTP,
//! builds the view, calls `decide_ci`, walks each move against `CI_TABLE`,
//! and applies the winning row's effects. When a pass reaches `admitted` or
//! `rejected`, the harness publishes the outcome into the loom's store — the
//! effect a real adapter would perform — and the test reads it back with
//! `GET /records/{admission,rejection}`.
//!
//! The server has no tick loop of its own, so the harness supplies the passes,
//! as the engine contract says a caller does.

use std::cell::RefCell;
use std::error::Error;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use loom_core::{Envelope, Event, LoomManifest, WalkResult};
use loom_server::domains::ci::{Candidate, ci_table, decide_ci};
use loom_server::engine::{
    EffectAdapter, EffectError, RecordSet, Upstream, UpstreamError, run_once,
};
use loom_server::failure::DefaultPolicy;
use loom_server::http::{self, MANIFEST_PATH, RECORDS_PATH, Store};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

type TestResult = Result<(), Box<dyn Error>>;

const CANDIDATE: &str = "candidate";
const ADMISSION: &str = "admission";
const REJECTION: &str = "rejection";
const PRODUCER: &str = "ci-loom::e2e";

/// A running CI loom plus the pieces the test needs to drive its passes.
struct CiLoom {
    base: String,
    client: reqwest::Client,
    records: Store,
    view: RecordSet<Candidate>,
    server: JoinHandle<()>,
}

impl Drop for CiLoom {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl CiLoom {
    /// Bind the CI loom to a random port, serve its routes, and wait until it
    /// answers.
    async fn start() -> Result<Self, Box<dyn Error>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let address = listener.local_addr()?;
        let base = format!("http://{address}");
        let records = http::store();

        let manifest = LoomManifest {
            name: "ci-loom".to_string(),
            id: PRODUCER.to_string(),
            consumes: vec![CANDIDATE.to_string()],
            produces: vec![ADMISSION.to_string(), REJECTION.to_string()],
            gate: "merge, type, and lint checks must all be green".to_string(),
            endpoint: base.clone(),
        };

        let app = http::router(manifest, records.clone());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let loom = Self {
            base,
            client: reqwest::Client::new(),
            records,
            view: RecordSet::new(),
            server,
        };
        loom.wait_until_ready().await?;
        Ok(loom)
    }

    /// Wait until `GET /.well-known/loom.json` answers 200.
    async fn wait_until_ready(&self) -> Result<(), Box<dyn Error>> {
        for _ in 0..100 {
            let response = self
                .client
                .get(format!("{}{MANIFEST_PATH}", self.base))
                .send()
                .await;

            if let Ok(response) = response
                && response.status().as_u16() == 200
            {
                return Ok(());
            }

            tokio::task::yield_now().await;
        }

        Err(io::Error::other("CI loom did not answer its manifest").into())
    }

    /// `POST /records` a candidate envelope whose record is `candidate`.
    async fn post_candidate(&self, candidate: Candidate) -> Result<(), Box<dyn Error>> {
        let envelope = Envelope {
            id: candidate.id.clone(),
            envelope_type: CANDIDATE.to_string(),
            schema_version: 1,
            produced_by: "dev-loom::e2e".to_string(),
            produced_at: now(),
            depends_on: Vec::new(),
            record: candidate,
        };

        self.post(&envelope).await
    }

    /// `POST /records` one envelope.
    async fn post<R: serde::Serialize>(
        &self,
        envelope: &Envelope<R>,
    ) -> Result<(), Box<dyn Error>> {
        let response = self
            .client
            .post(format!("{}{RECORDS_PATH}", self.base))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(envelope)?)
            .send()
            .await?;

        if response.status().as_u16() != 201 {
            return Err(io::Error::other(format!(
                "POST /records answered {} for {}",
                response.status(),
                envelope.id
            ))
            .into());
        }

        Ok(())
    }

    /// `GET /records/{record_type}?since=0`.
    async fn poll(&self, record_type: &str) -> Result<Vec<Envelope>, Box<dyn Error>> {
        let response = self
            .client
            .get(format!("{}{RECORDS_PATH}/{record_type}?since=0", self.base))
            .send()
            .await?;

        if response.status().as_u16() != 200 {
            return Err(io::Error::other(format!(
                "GET /records/{record_type} answered {}",
                response.status()
            ))
            .into());
        }

        Ok(serde_json::from_str(&response.text().await?)?)
    }

    /// Run passes and poll until `record_type` has at least one envelope.
    async fn await_outcome(&mut self, record_type: &str) -> Result<Vec<Envelope>, Box<dyn Error>> {
        for _ in 0..100 {
            self.run_pass().await?;

            let envelopes = self.poll(record_type).await?;
            if !envelopes.is_empty() {
                return Ok(envelopes);
            }

            tokio::task::yield_now().await;
        }

        Err(io::Error::other(format!("CI loom produced no {record_type} envelope")).into())
    }

    /// Run one CI pass over the loom's view, then publish any terminal state
    /// into the loom's store.
    async fn run_pass(&mut self) -> Result<(), Box<dyn Error>> {
        let upstreams = [HttpUpstream {
            base: self.base.clone(),
            client: self.client.clone(),
        }];
        let seen = RefCell::new(Vec::new());
        let decide = |view: &RecordSet<Candidate>, now: u64| {
            let candidates: Vec<Candidate> = view
                .iter()
                .map(|(_, candidate)| candidate.clone())
                .collect();
            let events: Vec<Event<()>> = decide_ci(&candidates, now)
                .into_iter()
                .filter_map(|event| {
                    let (record_id, kind) = event.rsplit_once(':')?;
                    Some(Event {
                        record_id: record_id.to_string(),
                        kind: kind.to_string(),
                        params: (),
                    })
                })
                .collect();
            *seen.borrow_mut() = events.clone();
            events
        };

        let produced_at = now();
        let mut adapter = Recorder;
        let results = run_once(
            ci_table(),
            &mut self.view,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            produced_at,
        )
        .await;
        let events = seen.into_inner();

        for (event, result) in events.into_iter().zip(results) {
            if let WalkResult::Allowed { new_state, .. } = result
                && let Some(record_type) = terminal_record_type(&new_state)
            {
                let envelope =
                    outcome_envelope(&event.record_id, record_type, &new_state, produced_at);
                store_outcome(&self.records, envelope)?;
            }
        }

        Ok(())
    }
}

/// The CI loom's upstream edge: poll candidates back from its own HTTP store.
struct HttpUpstream {
    base: String,
    client: reqwest::Client,
}

impl Upstream<Candidate> for HttpUpstream {
    async fn poll(&self, since: u64) -> Result<Vec<Envelope<Candidate>>, UpstreamError> {
        let response = self
            .client
            .get(format!(
                "{}{RECORDS_PATH}/{CANDIDATE}?since={since}",
                self.base
            ))
            .send()
            .await;

        let Ok(response) = response else {
            return Ok(Vec::new());
        };
        if response.status().as_u16() != 200 {
            return Ok(Vec::new());
        }

        let Ok(body) = response.text().await else {
            return Ok(Vec::new());
        };

        Ok(serde_json::from_str(&body).unwrap_or_default())
    }
}

/// The engine applies the winning row's effects through this adapter. The CI
/// table's only effect is `write_candidate`; the store write happens when the
/// pass publishes a terminal outcome.
struct Recorder;

impl EffectAdapter<()> for Recorder {
    async fn apply(
        &mut self,
        _effect: &str,
        _record_id: &str,
        _params: &(),
    ) -> Result<(), EffectError> {
        Ok(())
    }
}

/// Write an outcome envelope into the loom's store, once per ID.
fn store_outcome(records: &Store, envelope: Envelope) -> Result<(), Box<dyn Error>> {
    let mut stored = records
        .lock()
        .map_err(|_| io::Error::other("record store poisoned"))?;

    if !stored.iter().any(|existing| existing.id == envelope.id) {
        stored.push(envelope);
    }

    Ok(())
}

/// The record type for a terminal CI state.
fn terminal_record_type(state: &str) -> Option<&'static str> {
    match state {
        "admitted" => Some(ADMISSION),
        "rejected" => Some(REJECTION),
        _ => None,
    }
}

fn outcome_envelope(
    candidate_id: &str,
    record_type: &str,
    state: &str,
    produced_at: u64,
) -> Envelope<Value> {
    Envelope {
        id: format!("{record_type}:{candidate_id}"),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: PRODUCER.to_string(),
        produced_at,
        depends_on: vec![candidate_id.to_string()],
        record: json!({
            "candidateId": candidate_id,
            "state": state,
        }),
    }
}

fn candidate(id: &str, merge_ok: bool, type_ok: bool, lint_ok: bool) -> Candidate {
    let mut candidate = Candidate::new(id);
    candidate.merge_ok = merge_ok;
    candidate.type_ok = type_ok;
    candidate.lint_ok = lint_ok;
    candidate
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn record_state(envelope: &Envelope) -> Option<&str> {
    envelope.record.get("state").and_then(Value::as_str)
}

// ---------------------------------------------------------------------------
// **`LOOM-loop`** / **`LOOM-http-submit`** / **`LOOM-http-poll`.** A candidate
// whose merge, type, and lint checks all pass is admitted over real HTTP.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ci_loom_admits_candidate_when_all_checks_are_green() -> TestResult {
    let mut loom = CiLoom::start().await?;
    loom.post_candidate(candidate("cand-admit", true, true, true))
        .await?;

    let admissions = loom.await_outcome(ADMISSION).await?;

    assert_eq!(admissions.len(), 1);
    let admission = &admissions[0];
    assert_eq!(admission.envelope_type, ADMISSION);
    assert_eq!(admission.produced_by, PRODUCER);
    assert_eq!(admission.depends_on, vec!["cand-admit".to_string()]);
    assert_eq!(record_state(admission), Some("admitted"));
    assert!(loom.poll(REJECTION).await?.is_empty());

    Ok(())
}

// ---------------------------------------------------------------------------
// **`LOOM-guard`** / **`LOOM-http-poll`.** A candidate whose lint check fails
// is rejected, not admitted, and the rejection is visible over HTTP.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ci_loom_rejects_candidate_when_lint_fails() -> TestResult {
    let mut loom = CiLoom::start().await?;
    loom.post_candidate(candidate("cand-reject", true, true, false))
        .await?;

    let rejections = loom.await_outcome(REJECTION).await?;

    assert_eq!(rejections.len(), 1);
    let rejection = &rejections[0];
    assert_eq!(rejection.envelope_type, REJECTION);
    assert_eq!(rejection.produced_by, PRODUCER);
    assert_eq!(rejection.depends_on, vec!["cand-reject".to_string()]);
    assert_eq!(record_state(rejection), Some("rejected"));
    assert!(loom.poll(ADMISSION).await?.is_empty());

    Ok(())
}
