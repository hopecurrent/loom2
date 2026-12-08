//! Running looms — a domain DFA plus the HTTP adapter.
//!
//! [`start_dev`] and [`start_ci`] compose the pure domain definitions with the
//! adapter's three routes. A submitted envelope is walked through the loom's
//! own table before the response returns, so a poll after a submit sees the
//! state the loom allowed. A CI loom may also be given an upstream URL; it
//! discovers that loom by manifest and polls it for candidates over HTTP.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use loom_core::{Envelope, LoomManifest, Stateful, Step, Transition, WalkResult, step, walk};
use tokio::{
    net::{TcpListener, ToSocketAddrs},
    task::JoinHandle,
    time::{Duration, sleep},
};

use crate::{
    domains::{
        ci::{CI_TABLE, Candidate},
        dev::{DEV_TABLE, WorkItem},
    },
    failure::StoreError,
    http::{self, EnvelopeView, Records, SubmitError, unix_ms},
};

const WORK_ITEM: &str = "work-item";
const CANDIDATE: &str = "candidate";
const ADMISSION: &str = "admission";
const REJECTION: &str = "rejection";

/// A bounded walk, so a malformed table cannot loop forever in one submit.
const MAX_STEPS: usize = 8;

/// How long the lease a submit stamps on a claimed work item lasts, in
/// milliseconds. Nothing else stamps one here: no adapter applies the
/// table's effects in this file.
const LEASE_MS: u64 = 60_000;
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// The gate a dev loom walks on every submitted envelope.
///
/// An envelope's type is both its state and its event, so the first row names
/// the one type this loom consumes and the catch-all row refuses every other
/// type.
const DEV_ENVELOPES: &[Transition<EnvelopeView>] = &[
    Transition {
        from: WORK_ITEM,
        event: WORK_ITEM,
        guard: None,
        to: Some("accepted"),
        effects: &[],
    },
    Transition {
        from: "*",
        event: "*",
        guard: None,
        to: None,
        effects: &[],
    },
];

/// The gate a ci loom walks on every submitted envelope; see [`DEV_ENVELOPES`].
const CI_ENVELOPES: &[Transition<EnvelopeView>] = &[
    Transition {
        from: CANDIDATE,
        event: CANDIDATE,
        guard: None,
        to: Some("accepted"),
        effects: &[],
    },
    Transition {
        from: "*",
        event: "*",
        guard: None,
        to: None,
        effects: &[],
    },
];

/// A loom serving its manifest and records on a random localhost port.
pub struct RunningLoom {
    base_url: String,
    manifest: LoomManifest,
    _task: JoinHandle<()>,
}

impl RunningLoom {
    /// The base URL the loom listens on, with no trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The manifest the loom serves at `/.well-known/loom.json`.
    pub fn manifest(&self) -> &LoomManifest {
        &self.manifest
    }
}

/// Start a dev loom on a random localhost port.
///
/// It consumes `work-item` envelopes and produces `candidate` envelopes. A
/// submitted work item is walked from `queued` to `candidate` through
/// [`DEV_TABLE`] before the submit response returns.
pub async fn start_dev() -> Result<RunningLoom, std::io::Error> {
    start_dev_at(("127.0.0.1", 0)).await
}

/// Start a dev loom listening on `address`; port 0 picks a free port.
///
/// The binary uses this with the port from `--port`, so the loom serves where
/// the operator asked rather than on a port it chose. It is the same loom as
/// [`start_dev`]: the manifest carries the address actually bound.
pub async fn start_dev_at(address: impl ToSocketAddrs) -> Result<RunningLoom, std::io::Error> {
    let listener = TcpListener::bind(address).await?;
    let base_url = base_url(&listener)?;

    let manifest = LoomManifest {
        name: "dev-loom".to_string(),
        id: format!("dev-loom::{base_url}"),
        consumes: vec![WORK_ITEM.to_string()],
        produces: vec![CANDIDATE.to_string()],
        gate: "tests green, allowed paths only".to_string(),
        endpoint: base_url.clone(),
    };

    let records = DevRecords(Arc::new(Mutex::new(DevState::new(manifest.id.clone()))));
    let app = http::router_with(manifest.clone(), records, DEV_ENVELOPES);
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(RunningLoom {
        base_url,
        manifest,
        _task: task,
    })
}

/// Start a CI loom on a random localhost port.
///
/// It consumes `candidate` envelopes and produces an `admission` envelope for
/// a green candidate or a `rejection` envelope for a failed one. When
/// `upstream` names a dev loom, a background task discovers that loom by
/// manifest and polls it for candidates, submitting each one to this loom.
pub async fn start_ci(upstream: Option<&str>) -> Result<RunningLoom, std::io::Error> {
    let upstreams: Vec<String> = upstream.iter().map(|url| (*url).to_string()).collect();
    start_ci_at(("127.0.0.1", 0), &upstreams).await
}

/// Start a CI loom listening on `address`, polling every loom in `upstreams`;
/// port 0 picks a free port.
///
/// The binary uses this with the port from `--port` and the endpoints from
/// `--upstream`, so the loom serves where the operator asked and polls what
/// it was pointed at. It is the same loom as [`start_ci`]: the manifest
/// carries the address actually bound.
pub async fn start_ci_at(
    address: impl ToSocketAddrs,
    upstreams: &[String],
) -> Result<RunningLoom, std::io::Error> {
    let listener = TcpListener::bind(address).await?;
    let base_url = base_url(&listener)?;

    let manifest = LoomManifest {
        name: "ci-loom".to_string(),
        id: format!("ci-loom::{base_url}"),
        consumes: vec![CANDIDATE.to_string()],
        produces: vec![ADMISSION.to_string(), REJECTION.to_string()],
        gate: "merge, type, and lint checks green".to_string(),
        endpoint: base_url.clone(),
    };

    let records = CiRecords(Arc::new(Mutex::new(CiState::new(manifest.id.clone()))));
    let app = http::router_with(manifest.clone(), records, CI_ENVELOPES);
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    for upstream in upstreams {
        let upstream = upstream.clone();
        let self_base = base_url.clone();
        tokio::spawn(async move {
            poll_upstream(upstream, self_base).await;
        });
    }

    Ok(RunningLoom {
        base_url,
        manifest,
        _task: task,
    })
}

fn base_url(listener: &TcpListener) -> Result<String, std::io::Error> {
    let address = listener.local_addr()?;
    // A listener bound to every interface has no single address to advertise.
    // A peer on this host reaches it on loopback, so that is what the manifest
    // names rather than `0.0.0.0`.
    let address = if address.ip().is_unspecified() {
        SocketAddr::from((Ipv4Addr::LOCALHOST, address.port()))
    } else {
        address
    };
    Ok(format!("http://{address}"))
}

// ---------------------------------------------------------------------------
// Dev: work-item -> candidate
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct DevState {
    items: HashMap<String, WorkItem>,
    envelopes: Vec<Envelope>,
    submitted: HashMap<String, ()>,
    produced_at: u64,
    loom_id: String,
}

impl DevState {
    fn new(loom_id: String) -> Self {
        Self {
            items: HashMap::new(),
            envelopes: Vec::new(),
            submitted: HashMap::new(),
            produced_at: 0,
            loom_id,
        }
    }

    fn submit(
        &mut self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let view = EnvelopeView(envelope);
        match walk(table, &view, &view.0.envelope_type, &(), unix_ms()) {
            WalkResult::Allowed { .. } => {}
            WalkResult::Error { reason } => {
                return Err(SubmitError::Gate { message: reason });
            }
        }
        let envelope = view.0;

        if envelope.envelope_type != WORK_ITEM {
            return Ok(());
        }
        if self.submitted.contains_key(&envelope.id) {
            return Ok(());
        }
        self.submitted.insert(envelope.id.clone(), ());

        let Ok(mut item) = serde_json::from_value::<WorkItem>(envelope.record.clone()) else {
            return Ok(());
        };
        if self.items.contains_key(&item.id) {
            return Ok(());
        }

        self.envelopes.push(envelope.clone());
        drive_dev(&mut item, unix_ms());

        if item.state() == "candidate" {
            let candidate = Candidate {
                id: item.id.clone(),
                state: "queued".to_string(),
                merge_ok: true,
                type_ok: true,
                lint_ok: true,
            };
            if let Ok(record) = serde_json::to_value(&candidate) {
                let produced_at = self.next_at(envelope.produced_at);
                self.envelopes.push(Envelope {
                    id: format!("{}::{CANDIDATE}", envelope.id),
                    envelope_type: CANDIDATE.to_string(),
                    schema_version: 1,
                    produced_by: self.loom_id.clone(),
                    produced_at,
                    depends_on: vec![envelope.id],
                    record,
                });
            }
        }

        self.items.insert(item.id.clone(), item);
        Ok(())
    }

    fn next_at(&mut self, floor: u64) -> u64 {
        self.produced_at = self.produced_at.max(floor).saturating_add(1);
        self.produced_at
    }
}

/// Take a work item as far as [`DEV_TABLE`] lets it go at `now`, one
/// transition at a time, standing in for the two parts no loom plays here
/// yet: a claimed item is given its lease, and a running item is sent back
/// at once, which places it in `returned`.
fn drive_dev(item: &mut WorkItem, now: u64) {
    for _ in 0..MAX_STEPS {
        if item.state() == "running" {
            item.set_state("returned".to_string());
        }

        let Step::Moved { new_state, .. } = step(&DEV_TABLE, item, &(), now) else {
            break;
        };
        if new_state == "leased" {
            item.fence = now.saturating_add(LEASE_MS);
        }
        item.set_state(new_state);
    }
}

#[derive(Clone)]
struct DevRecords(Arc<Mutex<DevState>>);

impl Records for DevRecords {
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let state = self.0.lock().map_err(|_| StoreError::Poisoned)?;
        Ok(filter(&state.envelopes, record_type, since))
    }

    fn submit(
        &self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let Ok(mut state) = self.0.lock() else {
            return Ok(());
        };
        state.submit(table, envelope)
    }
}

// ---------------------------------------------------------------------------
// CI: candidate -> admission or rejection
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct CiState {
    candidates: HashMap<String, Candidate>,
    envelopes: Vec<Envelope>,
    submitted: HashMap<String, ()>,
    produced_at: u64,
    loom_id: String,
}

impl CiState {
    fn new(loom_id: String) -> Self {
        Self {
            candidates: HashMap::new(),
            envelopes: Vec::new(),
            submitted: HashMap::new(),
            produced_at: 0,
            loom_id,
        }
    }

    fn submit(
        &mut self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let view = EnvelopeView(envelope);
        match walk(table, &view, &view.0.envelope_type, &(), unix_ms()) {
            WalkResult::Allowed { .. } => {}
            WalkResult::Error { reason } => {
                return Err(SubmitError::Gate { message: reason });
            }
        }
        let envelope = view.0;

        if envelope.envelope_type != CANDIDATE {
            return Ok(());
        }
        if self.submitted.contains_key(&envelope.id) {
            return Ok(());
        }
        self.submitted.insert(envelope.id.clone(), ());

        let Ok(mut candidate) = serde_json::from_value::<Candidate>(envelope.record.clone()) else {
            return Ok(());
        };
        if self.candidates.contains_key(&candidate.id) {
            return Ok(());
        }

        self.envelopes.push(envelope.clone());
        drive_ci(&mut candidate, unix_ms());

        let (record_type, record_id) = match candidate.state() {
            "admitted" => (ADMISSION, format!("{}::{ADMISSION}", envelope.id)),
            "rejected" => (REJECTION, format!("{}::{REJECTION}", envelope.id)),
            _ => {
                self.candidates.insert(candidate.id.clone(), candidate);
                return Ok(());
            }
        };

        if let Ok(record) = serde_json::to_value(&candidate) {
            let produced_at = self.next_at(envelope.produced_at);
            self.envelopes.push(Envelope {
                id: record_id,
                envelope_type: record_type.to_string(),
                schema_version: 1,
                produced_by: self.loom_id.clone(),
                produced_at,
                depends_on: vec![envelope.id],
                record,
            });
        }

        self.candidates.insert(candidate.id.clone(), candidate);
        Ok(())
    }

    fn next_at(&mut self, floor: u64) -> u64 {
        self.produced_at = self.produced_at.max(floor).saturating_add(1);
        self.produced_at
    }
}

/// Take a candidate as far as [`CI_TABLE`] lets it go at `now`, one
/// transition at a time.
fn drive_ci(candidate: &mut Candidate, now: u64) {
    for _ in 0..MAX_STEPS {
        let Step::Moved { new_state, .. } = step(&CI_TABLE, candidate, &(), now) else {
            break;
        };
        candidate.set_state(new_state);
    }
}

#[derive(Clone)]
struct CiRecords(Arc<Mutex<CiState>>);

impl Records for CiRecords {
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let state = self.0.lock().map_err(|_| StoreError::Poisoned)?;
        Ok(filter(&state.envelopes, record_type, since))
    }

    fn submit(
        &self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let Ok(mut state) = self.0.lock() else {
            return Ok(());
        };
        state.submit(table, envelope)
    }
}

fn filter(envelopes: &[Envelope], record_type: &str, since: u64) -> Vec<Envelope> {
    envelopes
        .iter()
        .filter(|envelope| envelope.envelope_type == record_type && envelope.produced_at > since)
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// CI upstream poller
// ---------------------------------------------------------------------------

async fn poll_upstream(upstream: String, self_base: String) {
    let client = reqwest::Client::new();
    let mut cursor = 0_u64;
    let mut discovered = false;

    loop {
        if !discovered {
            discovered = upstream_produces_candidate(&client, &upstream)
                .await
                .unwrap_or(false);
            if !discovered {
                sleep(POLL_INTERVAL).await;
                continue;
            }
        }

        if let Ok(envelopes) = fetch_candidates(&client, &upstream, cursor).await {
            for envelope in envelopes {
                cursor = cursor.max(envelope.produced_at);
                let _ = client
                    .post(format!("{self_base}{}", http::RECORDS_PATH))
                    .json(&envelope)
                    .send()
                    .await;
            }
        }

        sleep(POLL_INTERVAL).await;
    }
}

async fn upstream_produces_candidate(
    client: &reqwest::Client,
    upstream: &str,
) -> Result<bool, reqwest::Error> {
    let manifest: LoomManifest = client
        .get(format!("{upstream}{}", http::MANIFEST_PATH))
        .send()
        .await?
        .json()
        .await?;

    Ok(manifest.produces.iter().any(|value| value == CANDIDATE))
}

async fn fetch_candidates(
    client: &reqwest::Client,
    upstream: &str,
    cursor: u64,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!(
            "{upstream}{}/{CANDIDATE}?since={cursor}",
            http::RECORDS_PATH
        ))
        .send()
        .await?
        .json()
        .await
}
