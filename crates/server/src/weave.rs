//! Running looms — a domain DFA, the loop on a tick, and the HTTP adapter.
//!
//! [`start_dev`] and [`start_ci`] compose the pure domain definitions with the
//! adapter's three routes.
//!
//! A loom moves its records in passes of the loop (`LOOM-loop`), not inside
//! the request that delivers them. `POST /records` walks the gate, places the
//! record in its entry state (`LOOM-entry`) and answers. A task ticks at the
//! loom's [`LoomConfig::tick`]; each tick is one pass of [`run_once`] over
//! the loom's definition, with the loom's upstreams polled over HTTP through
//! [`HttpUpstream`], its effects applied through its adapter, and
//! [`DefaultPolicy`] asked about every failure. So a poll straight after a
//! submit may see the record before it has moved.
//!
//! A posted envelope that is a new record is held at once, in its entry
//! state. One that is about a record the loom already holds waits for the
//! next pass, which places it before it tries any record: a held record is
//! changed by passes alone, so nothing a pass did is lost to a submit that
//! arrived while it ran.
//!
//! A posted envelope names no upstream, so its entry state is chosen by the
//! name in its `producedBy`. Nothing checks that a sender is who it says it
//! is: authenticating senders is not done here.
//!
//! A record a loom holds is served under its own type as it stands now, with
//! the state the last pass left it in and, as `entered_at`, when it entered
//! that state; what the loom produced is served under the type produced.
//!
//! Two looms may be each other's upstream (`LOOM-weave-cycle`): the dev loom
//! pointed at a ci loom polls it for the `admission` or `rejection` of each
//! candidate it produced, and places the work item the candidate came from
//! in `admitted` or `rejected`.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex};

use loom_core::{Envelope, LoomManifest, Stateful, Transition, WalkResult, walk};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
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
    engine::{EffectAdapter, Placement, RecordSet, Upstream, UpstreamError, run_once},
    failure::{DefaultPolicy, StoreError},
    http::{self, EnvelopeView, Records, SubmitError, unix_ms},
    upstream::HttpUpstream,
};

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
/// consumes the types in `consumed`.
///
/// An envelope's type is both its state and its event, so there is one row
/// for each type the loom consumes, and the catch-all row refuses every
/// other type.
fn envelopes_of(consumed: &[String]) -> Vec<Transition<EnvelopeView>> {
    let mut gate: Vec<Transition<EnvelopeView>> = consumed
        .iter()
        .map(|record_type| Transition {
            from: record_type.clone(),
            event: record_type.clone(),
            guard: None,
            to: Some("accepted".to_string()),
            effects: Vec::new(),
        })
        .collect();
    gate.push(Transition {
        from: "*".to_string(),
        event: "*".to_string(),
        guard: None,
        to: None,
        effects: Vec::new(),
    });
    gate
}

/// The gate a loom with `definition` walks: one row for each type the
/// definition consumes. A definition that could not be built would consume
/// nothing; a test builds both.
fn gate_of<R: Serialize + 'static>(definition: Definition) -> Vec<Transition<EnvelopeView>> {
    let consumed = definition
        .parts::<R, ()>()
        .map(|parts| parts.manifest.consumes)
        .unwrap_or_default();
    envelopes_of(&consumed)
}

/// The gate a dev loom walks on every submitted envelope.
static DEV_ENVELOPES: LazyLock<Vec<Transition<EnvelopeView>>> =
    LazyLock::new(|| gate_of::<WorkItem>(dev::definition()));

/// The gate a ci loom walks on every submitted envelope.
static CI_ENVELOPES: LazyLock<Vec<Transition<EnvelopeView>>> =
    LazyLock::new(|| gate_of::<Candidate>(ci::definition()));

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
/// It consumes `work-item` envelopes, and produces a `lease` envelope for
/// each claim and a `candidate` envelope for work that passes its gate. A
/// submitted work item is placed in `queued` and moved through the table of
/// [`dev::definition`] by the loom's passes.
pub async fn start_dev() -> Result<RunningLoom, std::io::Error> {
    start_dev_at(("127.0.0.1", 0), &[], LoomConfig::default()).await
}

/// Start a dev loom listening on `address`, polling every loom in
/// `upstreams`, and paced by `config`; port 0 picks a free port.
///
/// The binary uses this with the port from `--port` and the endpoints from
/// `--upstream`, so the loom serves where the operator asked and polls what
/// it was pointed at. The manifest carries the address actually bound.
pub async fn start_dev_at(
    address: impl ToSocketAddrs,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    start_dev_on(TcpListener::bind(address).await?, upstreams, config)
}

/// Start a dev loom on `listener`, which is already bound, polling every
/// loom in `upstreams`, and paced by `config`.
///
/// Two looms that are each other's upstream need each other's address
/// before either runs; binding both listeners first gives both.
///
/// An upstream is polled for every record type the dev loom consumes that
/// the upstream's manifest says it produces: work items from a loom that
/// produces them, and `admission` and `rejection` from a ci loom, which
/// place the work item they are about in `admitted` or `rejected`. An
/// upstream that cannot be reached yet is asked again on the next pass
/// (`LOOM-weave-cycle`).
pub fn start_dev_on(
    listener: TcpListener,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    let loom = built(
        dev::definition(),
        &listener,
        "tests green, allowed paths only",
    )?;
    let lease_ms = u64::try_from(config.lease.as_millis()).unwrap_or(u64::MAX);
    let effects = DevEffects::new(loom.manifest.id.clone(), lease_ms);

    Ok(start(
        listener,
        &DEV_ENVELOPES,
        loom,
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
/// is placed in `queued` and moved through the table of [`ci::definition`]
/// by the loom's passes. When `upstream` names a dev loom, each pass polls
/// that loom for candidates.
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
pub async fn start_ci_at(
    address: impl ToSocketAddrs,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    start_ci_on(TcpListener::bind(address).await?, upstreams, config)
}

/// Start a CI loom on `listener`, which is already bound, polling every loom
/// in `upstreams` for candidates, and paced by `config`.
///
/// An upstream is found by its manifest and polled in the pass, through
/// [`HttpUpstream`]; one that cannot be reached yet is asked again on the
/// next pass (`LOOM-weave-cycle`). The merge, type and lint checks of a
/// candidate are whatever the candidate carries; real results are plan item
/// 15.12.
pub fn start_ci_on(
    listener: TcpListener,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    let loom = built(
        ci::definition(),
        &listener,
        "merge, type, and lint checks green",
    )?;
    let effects = EnvelopeWriter::ci(loom.manifest.id.clone());

    Ok(start(
        listener,
        &CI_ENVELOPES,
        loom,
        upstreams,
        effects,
        config.tick,
    ))
}

/// The parts of a built-in definition, for a loom serving on `listener`.
///
/// The manifest is the definition's: its name, what it consumes and what it
/// produces. Where the loom runs is filled in here: the `id` is the name and
/// the address, the `endpoint` the address, and `gate` says the gate in
/// words.
fn built<R: Serialize + 'static>(
    definition: Definition,
    listener: &TcpListener,
    gate: &str,
) -> Result<LoomParts<R>, std::io::Error> {
    // The error cannot be reached from a test of a running loom: both
    // definitions are built by their own tests, and neither has a fault.
    let mut parts: LoomParts<R> = definition.parts().map_err(|errors| {
        let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
        std::io::Error::other(reasons.join("; "))
    })?;

    let base_url = base_url(listener)?;
    parts.manifest.id = format!("{}::{base_url}", parts.manifest.name);
    parts.manifest.gate = gate.to_string();
    parts.manifest.endpoint = base_url;
    Ok(parts)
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

/// The name a served record's time of entry goes by.
pub const ENTERED_AT: &str = "entered_at";

/// What one loom holds: its records, and the envelopes it serves.
struct Held<R> {
    /// The records the loop moves, by envelope ID.
    records: RecordSet<R>,
    /// The envelope each held record arrived in, in arrival order.
    arrived: Vec<Envelope>,
    /// The envelopes this loom's effects wrote, the latest of each ID, in
    /// the order first written.
    produced: Vec<Envelope>,
    /// Submitted envelopes about records already held, waiting for the next
    /// pass to place them, in the order they were submitted.
    waiting: Vec<Envelope>,
}

impl<R: Serialize> Held<R> {
    /// The envelope a record arrived in, carrying the record as it stands
    /// now (`LOOM-envelope-poll`: computed from the domain record).
    ///
    /// The served record also says when it entered the state it is in, as
    /// [`ENTERED_AT`] in Unix milliseconds, so a person reading it can see
    /// how long it has waited. That is the record set's to know, not a field
    /// of the record: it is added here, where the record is shown, and a
    /// record sent back with it is read without it.
    fn as_it_stands(&self, arrived: &Envelope) -> Envelope {
        let mut envelope = arrived.clone();
        if let Some(Ok(mut record)) = self.records.get(&arrived.id).map(serde_json::to_value) {
            if let (Some(fields), Some(entered_at)) =
                (record.as_object_mut(), self.records.entered_at(&arrived.id))
            {
                fields.insert(ENTERED_AT.to_string(), Value::from(entered_at));
            }
            envelope.record = record;
        }
        envelope
    }
}

/// A loom's records behind the HTTP adapter.
struct LoomRecords<R> {
    loom: Arc<LoomParts<R>>,
    held: Arc<Mutex<Held<R>>>,
}

impl<R> Records for LoomRecords<R>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync,
{
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let held = self.held.lock().map_err(|_| StoreError::Poisoned)?;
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

    /// Walk the gate, place the record, and answer (`LOOM-entry`). The
    /// record is not moved here: that is the next pass's part.
    ///
    /// A new record is held at once, in its entry state, which it entered
    /// now. An envelope about a
    /// record already held waits for the next pass to place it. The same
    /// envelope again changes nothing.
    ///
    /// A record this loom cannot read is a shape error, and nothing is held
    /// for it.
    fn submit(
        &self,
        table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let now = unix_ms();
        let view = EnvelopeView(envelope);
        if let WalkResult::Error { reason } = walk(table, &view, &view.0.envelope_type, &(), now) {
            return Err(SubmitError::Gate { message: reason });
        }
        let envelope = view.0;

        // A poisoned lock cannot be reached from a test: nothing panics while
        // holding it. It is answered as every store here answers it.
        let Ok(mut held) = self.held.lock() else {
            return Ok(());
        };
        // No upstream is known for a posted envelope: `producedBy` names it.
        let placement = held
            .records
            .placement(&self.loom.defined(), None, &envelope)
            .map_err(|_| SubmitError::Shape {
                field: "record".to_string(),
            })?;
        match placement {
            Placement::Seen => {}
            Placement::Held { .. } => held.waiting.push(envelope),
            new @ Placement::New(_) => {
                held.records.place(&envelope, new, now);
                held.arrived.push(envelope);
            }
        }
        Ok(())
    }
}

/// An upstream polled over HTTP that remembers the envelopes it handed to
/// the pass, so the loom can serve the records they became.
struct Remembering<'a> {
    upstream: &'a HttpUpstream,
    seen: &'a Mutex<Vec<Envelope>>,
}

impl Upstream<Value> for Remembering<'_> {
    async fn poll(&self, since: u64) -> Result<Vec<Envelope>, UpstreamError> {
        let polled: Vec<Envelope> = self.upstream.poll(since).await?;
        if let Ok(mut seen) = self.seen.lock() {
            seen.extend(polled.iter().cloned());
        }
        Ok(polled)
    }

    fn name(&self) -> Option<String> {
        Upstream::<Value>::name(self.upstream)
    }
}

/// Add each of `new` to `kept` unless an envelope with its ID is there: the
/// first of an ID is the one served.
fn keep_first(kept: &mut Vec<Envelope>, new: impl IntoIterator<Item = Envelope>) {
    for envelope in new {
        if !kept.iter().any(|existing| existing.id == envelope.id) {
            kept.push(envelope);
        }
    }
}

/// Add each of `new` to `kept`, in the place of the envelope with its ID
/// when one is there: the latest of an ID is the one served. A record that
/// enters a state a second time produces its envelope again, with a later
/// `producedAt`, and a loom polling from its cursor sees it.
fn keep_latest(kept: &mut Vec<Envelope>, new: Vec<Envelope>) {
    for envelope in new {
        match kept.iter_mut().find(|existing| existing.id == envelope.id) {
            Some(existing) => *existing = envelope,
            None => kept.push(envelope),
        }
    }
}

/// One pass of the loop over what a loom holds (`LOOM-loop`).
///
/// The pass works on a copy of the records, so the lock is not held while an
/// upstream is asked or an effect applied, and a submit is answered at once.
/// The envelopes that were submitted about held records are placed on the
/// copy first, then the pass runs. What it placed, moved and wrote is taken
/// in under the lock when it ends; a record submitted meanwhile is not in
/// the copy and stays as it is.
async fn pass<R, A>(
    loom: &LoomParts<R>,
    held: &Mutex<Held<R>>,
    upstreams: &[HttpUpstream],
    effects: &mut A,
) where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send,
    A: Writes<R>,
{
    // A poisoned lock cannot be reached from a test; see `submit`.
    let Ok((mut working, waiting)) = held
        .lock()
        .map(|mut held| (held.records.clone(), std::mem::take(&mut held.waiting)))
    else {
        return;
    };

    // One time for the whole pass: what it places and what it moves entered
    // their states at the same moment.
    let now = unix_ms();
    let defined = loom.defined();
    for envelope in &waiting {
        // It was readable when it was submitted. If the record it is about
        // has changed so that it no longer is, it is left out, as a polled
        // record this loom cannot read is.
        if let Ok(placement) = working.placement(&defined, None, envelope) {
            working.place(envelope, placement, now);
        }
    }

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
        &defined,
        &mut working,
        &polled,
        effects,
        &mut DefaultPolicy,
        &(),
        now,
    )
    .await;
    drop(polled);

    if let Ok(mut held) = held.lock() {
        held.records.absorb(working);
        // A polled envelope is served as a record of this loom when it
        // became one: it is held under the envelope's own ID.
        let became_records: Vec<Envelope> = seen
            .into_inner()
            .unwrap_or_default()
            .into_iter()
            .filter(|envelope| held.records.get(&envelope.id).is_some())
            .collect();
        keep_first(&mut held.arrived, became_records);
        keep_latest(&mut held.produced, effects.take_written());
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
    loom: Arc<LoomParts<R>>,
    held: Arc<Mutex<Held<R>>>,
    upstreams: Vec<HttpUpstream>,
    mut effects: A,
    period: Duration,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()>
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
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
///
/// Every submit walks `gate`, and each of `upstreams` is polled for the
/// types the manifest consumes.
fn start<R, A>(
    listener: TcpListener,
    gate: &'static [Transition<EnvelopeView>],
    loom: LoomParts<R>,
    upstreams: &[String],
    effects: A,
    period: Duration,
) -> RunningLoom
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
    A: Writes<R> + Send + 'static,
{
    let manifest = loom.manifest.clone();
    let upstreams = upstreams
        .iter()
        .map(|endpoint| HttpUpstream::new(endpoint.as_str(), manifest.consumes.iter().cloned()))
        .collect();
    let loom = Arc::new(loom);
    let held = Arc::new(Mutex::new(Held {
        records: RecordSet::new(),
        arrived: Vec::new(),
        produced: Vec::new(),
        waiting: Vec::new(),
    }));
    let (stop, _) = watch::channel(());

    let records = LoomRecords {
        loom: Arc::clone(&loom),
        held: Arc::clone(&held),
    };
    let app = http::router_with(manifest.clone(), records, gate);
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
