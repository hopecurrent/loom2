//! Running looms — a domain DFA, the loop on a tick, and the HTTP adapter.
//!
//! [`start_dev`] and [`start_ci`] compose the pure domain definitions with the
//! adapter's three routes.
//!
//! A loom moves its records in passes of the loop (`LOOM-loop`), not inside
//! the request that delivers them. `POST /records` walks the gate, stores the
//! record and answers. A task ticks at the loom's [`LoomConfig::tick`]; each
//! tick is one pass of [`run_once`] over the loom's table, with the loom's
//! upstreams polled over HTTP through [`HttpUpstream`], its effects applied
//! through its adapter, and [`DefaultPolicy`] asked about every failure. So a
//! poll straight after a submit may see the record before it has moved.
//!
//! A record a loom holds is served under its own type as it stands now, with
//! the state the last pass left it in; what the loom produced is served under
//! the type produced.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex};

use loom_core::{Envelope, LoomManifest, Stateful, Transition, WalkResult, walk};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::{
    net::{TcpListener, ToSocketAddrs},
    sync::watch,
    task::JoinHandle,
    time::{Duration, Instant, MissedTickBehavior, interval_at},
};

use crate::{
    construct::LoomParts,
    define::Definition,
    domains::{
        ci::{self, Candidate},
        dev::{self, WorkItem},
    },
    effects::{DevEffects, EnvelopeWriter},
    engine::{EffectAdapter, RecordSet, Upstream, UpstreamError, run_once},
    failure::{DefaultPolicy, StoreError},
    http::{self, EnvelopeView, Records, SubmitError, unix_ms},
    upstream::HttpUpstream,
};

const WORK_ITEM: &str = "work-item";
const CANDIDATE: &str = "candidate";
const ADMISSION: &str = "admission";
const REJECTION: &str = "rejection";

/// How often a loom runs a pass unless it is told otherwise.
pub const DEFAULT_TICK: Duration = Duration::from_secs(1);

/// How long a dev loom's lease lasts unless it is told otherwise.
pub const DEFAULT_LEASE: Duration = Duration::from_secs(60);

/// What a running loom is told when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoomConfig {
    /// How long the loom waits between two passes of the loop. The first
    /// pass runs one tick after the loom starts.
    pub tick: Duration,
    /// How long the lease stamped on a claimed work item lasts. Only the dev
    /// loom leases.
    pub lease: Duration,
}

impl Default for LoomConfig {
    /// A pass every [`DEFAULT_TICK`], and leases of [`DEFAULT_LEASE`].
    fn default() -> Self {
        Self {
            tick: DEFAULT_TICK,
            lease: DEFAULT_LEASE,
        }
    }
}

/// The gate a loom walks on every submitted envelope, for a loom that
/// consumes the one type `consumed`.
///
/// An envelope's type is both its state and its event, so the first row names
/// the one type this loom consumes and the catch-all row refuses every other
/// type.
fn envelopes_of(consumed: &str) -> Vec<Transition<EnvelopeView>> {
    vec![
        Transition {
            from: consumed.to_string(),
            event: consumed.to_string(),
            guard: None,
            to: Some("accepted".to_string()),
            effects: Vec::new(),
        },
        Transition {
            from: "*".to_string(),
            event: "*".to_string(),
            guard: None,
            to: None,
            effects: Vec::new(),
        },
    ]
}

/// The gate a dev loom walks on every submitted envelope.
static DEV_ENVELOPES: LazyLock<Vec<Transition<EnvelopeView>>> =
    LazyLock::new(|| envelopes_of(WORK_ITEM));

/// The gate a ci loom walks on every submitted envelope.
static CI_ENVELOPES: LazyLock<Vec<Transition<EnvelopeView>>> =
    LazyLock::new(|| envelopes_of(CANDIDATE));

/// A loom serving its manifest and records, and moving its records on a tick.
///
/// The loom runs until it is shut down or dropped: either stops its tasks.
pub struct RunningLoom {
    base_url: String,
    manifest: LoomManifest,
    /// Tells every task of this loom to stop, when sent on or dropped.
    stop: watch::Sender<()>,
    tasks: Vec<JoinHandle<()>>,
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

    /// Stop the loom and wait until it has stopped: no further pass runs, and
    /// the address it served on answers no more.
    pub async fn shutdown(self) {
        // Nothing listens only when every task has already ended.
        let _ = self.stop.send(());
        for task in self.tasks {
            let _ = task.await;
        }
    }
}

/// Start a dev loom on a random localhost port, with the default
/// [`LoomConfig`] and no upstream.
///
/// It consumes `work-item` envelopes and produces `candidate` envelopes. A
/// submitted work item is held in the state it arrives in and moved through
/// the table of [`dev::definition`] by the loom's passes.
pub async fn start_dev() -> Result<RunningLoom, std::io::Error> {
    start_dev_at(("127.0.0.1", 0), &[], LoomConfig::default()).await
}

/// Start a dev loom listening on `address`, polling every loom in
/// `upstreams` for work items, and paced by `config`; port 0 picks a free
/// port.
///
/// The binary uses this with the port from `--port` and the endpoints from
/// `--upstream`, so the loom serves where the operator asked and polls what
/// it was pointed at. The manifest carries the address actually bound.
pub async fn start_dev_at(
    address: impl ToSocketAddrs,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    let parts = built(dev::definition())?;
    let listener = TcpListener::bind(address).await?;
    let base_url = base_url(&listener)?;

    let manifest = LoomManifest {
        name: "dev-loom".to_string(),
        id: format!("dev-loom::{base_url}"),
        consumes: vec![WORK_ITEM.to_string()],
        produces: vec![CANDIDATE.to_string()],
        gate: "tests green, allowed paths only".to_string(),
        endpoint: base_url,
    };
    let lease_ms = u64::try_from(config.lease.as_millis()).unwrap_or(u64::MAX);
    let effects = DevEffects::new(manifest.id.clone(), lease_ms);
    let upstreams = upstreams
        .iter()
        .map(|endpoint| HttpUpstream::new(endpoint.as_str(), [WORK_ITEM]))
        .collect();

    Ok(start(
        listener,
        manifest,
        &DEV_ENVELOPES,
        parts,
        upstreams,
        effects,
        config.tick,
    ))
}

/// Start a CI loom on a random localhost port, with the default
/// [`LoomConfig`].
///
/// It consumes `candidate` envelopes and produces an `admission` envelope for
/// a green candidate or a `rejection` envelope for a failed one. A candidate
/// is held as it arrives and moved through the table of [`ci::definition`]
/// by the loom's passes.
/// When `upstream` names a dev loom, each pass polls that loom for
/// candidates.
pub async fn start_ci(upstream: Option<&str>) -> Result<RunningLoom, std::io::Error> {
    let upstreams: Vec<String> = upstream.iter().map(|url| (*url).to_string()).collect();
    start_ci_at(("127.0.0.1", 0), &upstreams, LoomConfig::default()).await
}

/// Start a CI loom listening on `address`, polling every loom in `upstreams`
/// for candidates, and paced by `config`; port 0 picks a free port.
///
/// The binary uses this with the port from `--port` and the endpoints from
/// `--upstream`, so the loom serves where the operator asked and polls what
/// it was pointed at. The manifest carries the address actually bound.
///
/// An upstream is found by its manifest and polled in the pass, through
/// [`HttpUpstream`]; one that cannot be reached yet is asked again on the
/// next pass (`LOOM-weave-cycle`). The merge, type and lint checks of a
/// candidate are whatever the candidate carries; real results are plan item
/// 15.12.
pub async fn start_ci_at(
    address: impl ToSocketAddrs,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    let parts = built(ci::definition())?;
    let listener = TcpListener::bind(address).await?;
    let base_url = base_url(&listener)?;

    let manifest = LoomManifest {
        name: "ci-loom".to_string(),
        id: format!("ci-loom::{base_url}"),
        consumes: vec![CANDIDATE.to_string()],
        produces: vec![ADMISSION.to_string(), REJECTION.to_string()],
        gate: "merge, type, and lint checks green".to_string(),
        endpoint: base_url,
    };
    let effects = EnvelopeWriter::ci(manifest.id.clone());
    let upstreams = upstreams
        .iter()
        .map(|endpoint| HttpUpstream::new(endpoint.as_str(), [CANDIDATE]))
        .collect();

    Ok(start(
        listener,
        manifest,
        &CI_ENVELOPES,
        parts,
        upstreams,
        effects,
        config.tick,
    ))
}

/// The parts of a built-in definition.
fn built<R: Serialize + 'static>(definition: Definition) -> Result<LoomParts<R>, std::io::Error> {
    // The error cannot be reached from a test of a running loom: both
    // definitions are built by their own tests, and neither has a fault.
    definition.parts().map_err(|errors| {
        let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
        std::io::Error::other(reasons.join("; "))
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
// A loom that moves its records in passes
// ---------------------------------------------------------------------------

/// An effect adapter that also hands over the envelopes its effects wrote.
trait Writes<R>: EffectAdapter<R, ()> {
    /// The envelopes written since the last take.
    fn take_written(&mut self) -> Vec<Envelope>;
}

impl Writes<WorkItem> for DevEffects {
    fn take_written(&mut self) -> Vec<Envelope> {
        self.take()
    }
}

impl Writes<Candidate> for EnvelopeWriter<Candidate> {
    fn take_written(&mut self) -> Vec<Envelope> {
        self.take()
    }
}

/// What one loom holds: its records, and the envelopes it serves.
struct Held<R> {
    /// The records the loop moves, by envelope ID.
    records: RecordSet<R>,
    /// The envelope each held record arrived in, in arrival order.
    arrived: Vec<Envelope>,
    /// The envelopes this loom's effects wrote, in the order written.
    produced: Vec<Envelope>,
}

impl<R: Serialize> Held<R> {
    /// The envelope a record arrived in, carrying the record as it stands
    /// now (`LOOM-envelope-poll`: computed from the domain record).
    fn as_it_stands(&self, arrived: &Envelope) -> Envelope {
        let mut envelope = arrived.clone();
        if let Some(Ok(record)) = self.records.get(&arrived.id).map(serde_json::to_value) {
            envelope.record = record;
        }
        envelope
    }
}

/// A loom's records behind the HTTP adapter.
struct LoomRecords<R>(Arc<Mutex<Held<R>>>);

impl<R> Records for LoomRecords<R>
where
    R: Serialize + DeserializeOwned + Send,
{
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let held = self.0.lock().map_err(|_| StoreError::Poisoned)?;
        let asked = |envelope: &&Envelope| {
            envelope.envelope_type == record_type && envelope.produced_at > since
        };

        let consumed = held.arrived.iter().filter(asked);
        let produced = held.produced.iter().filter(asked);
        Ok(consumed
            .map(|envelope| held.as_it_stands(envelope))
            .chain(produced.cloned())
            .collect())
    }

    /// Walk the gate, hold the record, and answer. The record is not moved
    /// here: that is the next pass's part.
    ///
    /// A record of a shape this loom cannot read is a shape error, and
    /// nothing is held for it.
    fn submit(
        &self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let view = EnvelopeView(envelope);
        if let WalkResult::Error { reason } =
            walk(table, &view, &view.0.envelope_type, &(), unix_ms())
        {
            return Err(SubmitError::Gate { message: reason });
        }
        let envelope = view.0;

        let Some(typed) = typed::<R>(&envelope) else {
            return Err(SubmitError::Shape {
                field: "record".to_string(),
            });
        };
        // A poisoned lock cannot be reached from a test: nothing panics while
        // holding it. It is answered as every store here answers it.
        let Ok(mut held) = self.0.lock() else {
            return Ok(());
        };
        if held.records.insert(typed.id, typed.record) {
            held.arrived.push(envelope);
        }
        Ok(())
    }
}

/// `envelope` with its record read as an `R`, or `None` when the record is
/// not of that shape.
fn typed<R: DeserializeOwned>(envelope: &Envelope) -> Option<Envelope<R>> {
    let record = serde_json::from_value(envelope.record.clone()).ok()?;
    Some(Envelope {
        id: envelope.id.clone(),
        envelope_type: envelope.envelope_type.clone(),
        schema_version: envelope.schema_version,
        produced_by: envelope.produced_by.clone(),
        produced_at: envelope.produced_at,
        depends_on: envelope.depends_on.clone(),
        record,
    })
}

/// An upstream polled over HTTP that remembers the envelopes it handed to
/// the pass, so the loom can serve the records they carried.
///
/// A polled record of a shape this loom cannot read is left out: a loom
/// re-verifies what it receives (`LOOM-weave-reverify`), and one unreadable
/// record does not cost it the rest of the poll.
struct Remembering<'a> {
    upstream: &'a HttpUpstream,
    seen: &'a Mutex<Vec<Envelope>>,
}

impl<R: DeserializeOwned + Send> Upstream<R> for Remembering<'_> {
    async fn poll(&self, since: u64) -> Result<Vec<Envelope<R>>, UpstreamError> {
        let polled: Vec<Envelope> = self.upstream.poll(since).await?;

        let mut records = Vec::new();
        let mut arrived = Vec::new();
        for envelope in polled {
            if let Some(typed) = typed::<R>(&envelope) {
                records.push(typed);
                arrived.push(envelope);
            }
        }
        if let Ok(mut seen) = self.seen.lock() {
            seen.extend(arrived);
        }
        Ok(records)
    }
}

/// Add each of `new` to `kept` unless an envelope with its ID is there: the
/// first of an ID is the one served.
fn keep_first(kept: &mut Vec<Envelope>, new: Vec<Envelope>) {
    for envelope in new {
        if !kept.iter().any(|existing| existing.id == envelope.id) {
            kept.push(envelope);
        }
    }
}

/// One pass of the loop over what a loom holds (`LOOM-loop`).
///
/// The pass works on a copy of the records, so the lock is not held while an
/// upstream is asked or an effect applied, and a submit is answered at once.
/// What the pass moved, ingested and wrote is taken in under the lock when it
/// ends; a record submitted meanwhile is not in the copy and stays as it is.
async fn pass<R, A>(
    loom: &LoomParts<R>,
    held: &Mutex<Held<R>>,
    upstreams: &[HttpUpstream],
    effects: &mut A,
) where
    R: Stateful + Clone + DeserializeOwned + Send,
    A: Writes<R>,
{
    // A poisoned lock cannot be reached from a test; see `submit`.
    let Ok(mut working) = held.lock().map(|held| held.records.clone()) else {
        return;
    };

    let seen = Mutex::new(Vec::new());
    let polled: Vec<Remembering<'_>> = upstreams
        .iter()
        .map(|upstream| Remembering {
            upstream,
            seen: &seen,
        })
        .collect();
    // A failure has gone to the policy, and what did not move is taken again
    // by the next pass; the results say nothing a loom acts on here.
    let _results = run_once(
        &loom.defined(),
        &mut working,
        &polled,
        effects,
        &mut DefaultPolicy,
        &(),
        unix_ms(),
    )
    .await;
    drop(polled);

    if let Ok(mut held) = held.lock() {
        held.records.absorb(working);
        keep_first(&mut held.arrived, seen.into_inner().unwrap_or_default());
        keep_first(&mut held.produced, effects.take_written());
    }
}

/// Serve `app` on `listener` until `stopped` is told to stop.
fn serve(
    listener: TcpListener,
    app: axum::Router,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stopped.changed().await;
            })
            .await;
    })
}

/// Run a pass every `period` until `stopped` is told to stop.
///
/// The first pass runs one period after the loom starts. A pass that takes
/// longer than a period delays the next one; passes do not pile up.
fn tick<R, A>(
    loom: LoomParts<R>,
    held: Arc<Mutex<Held<R>>>,
    upstreams: Vec<HttpUpstream>,
    mut effects: A,
    period: Duration,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()>
where
    R: Stateful + Clone + DeserializeOwned + Send + Sync + 'static,
    A: Writes<R> + Send + 'static,
{
    // An interval of no length is refused by tokio; a millisecond is as often
    // as a loom is asked to run.
    let period = period.max(Duration::from_millis(1));

    tokio::spawn(async move {
        let mut ticker = interval_at(Instant::now() + period, period);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

        loop {
            let next = async {
                ticker.tick().await;
                pass(&loom, &held, &upstreams, &mut effects).await;
            };
            tokio::select! {
                () = next => {}
                _ = stopped.changed() => break,
            }
        }
    })
}

/// Start a loom on `listener`: serve its routes over what it holds, and move
/// what it holds on a tick.
fn start<R, A>(
    listener: TcpListener,
    manifest: LoomManifest,
    gate: &'static [Transition<EnvelopeView>],
    loom: LoomParts<R>,
    upstreams: Vec<HttpUpstream>,
    effects: A,
    period: Duration,
) -> RunningLoom
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
    A: Writes<R> + Send + 'static,
{
    let held = Arc::new(Mutex::new(Held {
        records: RecordSet::new(),
        arrived: Vec::new(),
        produced: Vec::new(),
    }));
    let (stop, _) = watch::channel(());

    let app = http::router_with(manifest.clone(), LoomRecords(Arc::clone(&held)), gate);
    let tasks = vec![
        serve(listener, app, stop.subscribe()),
        tick(loom, held, upstreams, effects, period, stop.subscribe()),
    ];

    RunningLoom {
        base_url: manifest.endpoint.clone(),
        manifest,
        stop,
        tasks,
    }
}
