//! Running looms — a definition, the engine's `step`, and the HTTP adapter.
//!
//! [`start_dev`] and [`start_ci`] compose the pure domain definitions with the
//! adapter's three routes.
//!
//! This module is a host (`LOOM-host`): it keeps the loom's store, has the
//! clock and the network, and calls `step`. It chooses no transition and
//! evaluates no guard.
//!
//! - `POST /records` calls `step` with the envelope that arrived, at the
//!   time now, and answers with the step's answer: accepted, the gate's
//!   error, or a record the loom cannot read. The record is placed in its
//!   entry state (`LOOM-entry`) and takes its first open way out in that
//!   same step.
//! - A task ticks at the loom's [`LoomConfig::tick`]. Each tick polls the
//!   loom's upstreams over HTTP through [`HttpUpstream`] and calls `step`
//!   with what came back, which also moves every record whose wake time has
//!   passed. An upstream that cannot be reached costs the tick nothing but
//!   that poll, and is asked again on the next one.
//!
//! A posted envelope names no upstream, so its entry state is chosen by the
//! name in its `producedBy`. Nothing checks that a sender is who it says it
//! is: authenticating senders is not done here.
//!
//! A record a loom holds is served under the type it arrived as, as it
//! stands now, with the state the last step left it in and, as `entered_at`,
//! when it entered that state; what the loom produced is served under the
//! type produced.
//!
//! Two looms may be each other's upstream (`LOOM-weave-cycle`): the dev loom
//! pointed at a ci loom polls it for the `admission` or `rejection` of each
//! candidate it produced, and places the work item the candidate came from
//! in `admitted` or `rejected`.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use loom_core::{Envelope, LoomManifest, Stateful, Transition};
use loom_engine::{Answer, Arrival, Engine, Held, MemoryStore, Payloads};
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
    construct::{ConstructionError, Loom, LoomParts},
    define::Definition,
    domains::{ci, dev},
    effects::dev_payloads,
    failure::StoreError,
    http::{self, EnvelopeView, Records, SubmitError, unix_ms},
    upstream::HttpUpstream,
};

/// How often a loom polls its upstreams and steps unless it is told otherwise.
pub const DEFAULT_TICK: Duration = Duration::from_secs(1);

/// What a running loom is told when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoomConfig {
    /// How long the loom waits between two polls of its upstreams. The
    /// first runs one tick after the loom starts.
    pub tick: Duration,
}

impl Default for LoomConfig {
    /// A poll every [`DEFAULT_TICK`].
    fn default() -> Self {
        Self { tick: DEFAULT_TICK }
    }
}

/// A loom serving its manifest and records, and stepping on a POST and on a
/// tick.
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

    /// Stop the loom and wait until it has stopped: no further step runs, and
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
/// [`dev::definition`] by the loom's steps. A lease lasts [`dev::LEASE`]:
/// how long is the definition's to say, not the host's.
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
/// upstream that cannot be reached yet is asked again on the next tick
/// (`LOOM-weave-cycle`).
pub fn start_dev_on(
    listener: TcpListener,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    start(
        listener,
        dev::definition(dev::LEASE),
        dev_payloads(dev::LEASE),
        "tests green, allowed paths only",
        upstreams,
        config.tick,
    )
}

/// Start a CI loom on a random localhost port, with the default
/// [`LoomConfig`].
///
/// It consumes `candidate` envelopes and produces an `admission` envelope for
/// a green candidate or a `rejection` envelope for a failed one. A candidate
/// is placed in `queued` and moved through the table of [`ci::definition`]
/// by the loom's steps. When `upstream` names a dev loom, each tick polls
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
/// An upstream is found by its manifest and polled on the tick, through
/// [`HttpUpstream`]; one that cannot be reached yet is asked again on the
/// next tick (`LOOM-weave-cycle`). The merge, type and lint checks of a
/// candidate are whatever the candidate carries; real results are plan item
/// 15.12.
pub fn start_ci_on(
    listener: TcpListener,
    upstreams: &[String],
    config: LoomConfig,
) -> Result<RunningLoom, std::io::Error> {
    start::<ci::Candidate>(
        listener,
        ci::definition(),
        Payloads::new(),
        "merge, type, and lint checks green",
        upstreams,
        config.tick,
    )
}

/// The loom `definition` makes, for serving on `listener` and polling
/// `upstreams`: its parts, checked.
///
/// The manifest is the definition's: its name, what it consumes and what it
/// produces. Where the loom runs is filled in here: the `id` is the name and
/// the address, the `endpoint` the address, and `gate` says the gate in
/// words.
fn built<R: Serialize + 'static>(
    definition: Definition,
    payloads: Payloads<R>,
    listener: &TcpListener,
    gate: &str,
    upstreams: &[String],
) -> Result<Loom<R>, std::io::Error> {
    let reasons = |errors: Vec<ConstructionError>| {
        let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
        std::io::Error::other(reasons.join("; "))
    };
    let mut parts: LoomParts<R> = definition.parts().map_err(reasons)?;

    let base_url = base_url(listener)?;
    parts.manifest.id = format!("{}::{base_url}", parts.manifest.name);
    parts.manifest.gate = gate.to_string();
    parts.manifest.endpoint = base_url;
    parts.upstreams = upstreams.to_vec();
    parts.payloads = payloads;
    Loom::new(parts).map_err(reasons)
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
// The host: a store, a clock, the network, and calls to `step`
// ---------------------------------------------------------------------------

/// The name a served record's time of entry goes by.
pub const ENTERED_AT: &str = "entered_at";

/// The envelope a record arrived in, carrying the record as it stands now
/// (`LOOM-envelope-poll`: computed from the domain record).
///
/// The served record also says when it entered the state it is in, as
/// [`ENTERED_AT`] in Unix milliseconds, so a person reading it can see how
/// long it has waited. That is the store's to know, not a field of the
/// record: it is added here, where the record is shown, and a record sent
/// back with it is read without it.
fn as_it_stands<R: Serialize>(held: &Held<R>) -> Envelope {
    let arrived = &held.envelope;
    // A record that was read from JSON is written as JSON.
    let mut record = serde_json::to_value(&arrived.record).unwrap_or_default();
    if let Some(fields) = record.as_object_mut() {
        fields.insert(ENTERED_AT.to_string(), Value::from(held.entered_at));
    }
    Envelope {
        id: arrived.id.clone(),
        envelope_type: arrived.envelope_type.clone(),
        schema_version: arrived.schema_version,
        produced_by: arrived.produced_by.clone(),
        produced_at: arrived.produced_at,
        depends_on: arrived.depends_on.clone(),
        record,
    }
}

/// A loom's engine behind the HTTP adapter. One lock, so at any moment one
/// `step` is writing (`LOOM-writer`).
struct Hosted<R> {
    engine: Arc<Mutex<Engine<R, MemoryStore<R>>>>,
}

impl<R> Records for Hosted<R>
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync,
{
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let engine = self.engine.lock().map_err(|_| StoreError::Poisoned)?;
        let store = engine.store();

        let consumed = store
            .iter()
            .filter(|held| {
                held.envelope.envelope_type == record_type && held.envelope.produced_at > since
            })
            .map(as_it_stands);
        let produced = store
            .produced()
            .iter()
            .filter(|envelope| {
                envelope.envelope_type == record_type && envelope.produced_at > since
            })
            .cloned();
        Ok(consumed.chain(produced).collect())
    }

    /// Call `step` with the envelope, at the time now, and answer with the
    /// step's answer (`LOOM-host`). The gate is the engine's: the table
    /// handed in here is not walked.
    ///
    /// A record this loom cannot read is a shape error, and nothing is held
    /// for it. The same envelope again changes nothing.
    fn submit(
        &self,
        _table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        // A poisoned lock cannot be reached from a test: nothing panics while
        // holding it. It is answered as every store here answers it.
        let Ok(mut engine) = self.engine.lock() else {
            return Ok(());
        };
        let Ok(stepped) = engine.step(&[Arrival::handed(envelope)], unix_ms());
        match stepped.answers.into_iter().next() {
            Some(Answer::Refused { reason }) => Err(SubmitError::Gate { message: reason }),
            Some(Answer::Unreadable(_)) => Err(SubmitError::Shape {
                field: "record".to_string(),
            }),
            Some(Answer::Accepted) | None => Ok(()),
        }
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

/// An upstream, and how far it has been polled: the highest `producedAt` it
/// has handed over. A host that starts again polls from the epoch, and what
/// arrives a second time changes nothing (`LOOM-arrival`).
struct Polled {
    upstream: HttpUpstream,
    cursor: u64,
}

/// Poll each of `upstreams` from its cursor and call `step` with what came
/// back, at the time now.
///
/// An upstream that could not be asked gives nothing and keeps its cursor,
/// so the next poll asks again from the same point.
async fn poll_and_step<R>(engine: &Mutex<Engine<R, MemoryStore<R>>>, upstreams: &mut [Polled])
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send,
{
    let mut arrivals = Vec::new();
    for polled in upstreams.iter_mut() {
        let Ok(envelopes) = polled.upstream.poll::<Value>(polled.cursor).await else {
            continue;
        };
        let name = polled.upstream.name();
        for envelope in envelopes {
            polled.cursor = polled.cursor.max(envelope.produced_at);
            arrivals.push(Arrival {
                envelope,
                upstream: name.clone(),
            });
        }
    }
    // A poisoned lock cannot be reached from a test; see `submit`.
    if let Ok(mut engine) = engine.lock() {
        let Ok(_stepped) = engine.step(&arrivals, unix_ms());
    }
}

/// Poll and step every `period` until `stopped` is told to stop.
///
/// The first runs one period after the loom starts. One that takes longer
/// than a period delays the next; they do not pile up.
fn tick<R>(
    engine: Arc<Mutex<Engine<R, MemoryStore<R>>>>,
    mut upstreams: Vec<Polled>,
    period: Duration,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()>
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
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
                poll_and_step(&engine, &mut upstreams).await;
            };
            tokio::select! {
                () = next => {}
                _ = stopped.changed() => break,
            }
        }
    })
}

/// Start the loom `definition` makes on `listener`: serve its routes over
/// what it holds, and step it on a POST and on a tick.
///
/// Each of `upstreams` is polled for the types the definition consumes.
fn start<R>(
    listener: TcpListener,
    definition: Definition,
    payloads: Payloads<R>,
    gate: &str,
    upstreams: &[String],
    period: Duration,
) -> Result<RunningLoom, std::io::Error>
where
    R: Stateful + Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    let loom = built(definition, payloads, &listener, gate, upstreams)?;
    let manifest = loom.manifest().clone();
    let upstreams = loom
        .upstreams()
        .iter()
        .map(|endpoint| Polled {
            upstream: HttpUpstream::new(endpoint.as_str(), manifest.consumes.iter().cloned()),
            cursor: 0,
        })
        .collect();
    let engine = Arc::new(Mutex::new(Engine::new(loom, MemoryStore::new())));
    let (stop, _) = watch::channel(());

    let records = Hosted {
        engine: Arc::clone(&engine),
    };
    let app = http::router_with(manifest.clone(), records, http::ungated());
    let tasks = vec![
        serve(listener, app, stop.subscribe()),
        tick(engine, upstreams, period, stop.subscribe()),
    ];

    Ok(RunningLoom {
        base_url: manifest.endpoint.clone(),
        manifest,
        stop,
        tasks,
    })
}
