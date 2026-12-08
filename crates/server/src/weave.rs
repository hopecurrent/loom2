//! A host: a loom's store, the clock, the network, and calls to `step`.
//!
//! [`start`] serves any loom: it is handed the loom's parts, a store and the
//! addresses of its upstreams, and knows nothing else about it. This module
//! names no table, no state and no record type (`LOOM-host`). It chooses no
//! transition and evaluates no guard: every one of those is the engine's
//! `step`.
//!
//! The host calls `step` four times and no other:
//!
//! - **A record arrives.** `POST /records` calls `step` with the envelope,
//!   at the time now, and answers with the step's answer: accepted, the
//!   gate's error, or a record the loom cannot read. The record is placed
//!   in its entry state (`LOOM-entry`) and takes its first open way out in
//!   that same step, so it does not wait to move.
//! - **An upstream poll returns records.** Each upstream is polled over
//!   HTTP through [`HttpUpstream`] every [`HostConfig::poll`], and `step` is
//!   called with what came back. A poll that returns nothing calls nothing.
//!   An upstream that cannot be reached costs nothing but that poll, and is
//!   asked again on the next one.
//! - **The wake time passes.** Every `step` answers the next time a record
//!   needs looking at, or none. The host sleeps until the time the last
//!   step answered and calls `step` with nothing. With no wake time it does
//!   not call at all: a loom with nothing to do and no upstream is idle.
//! - **A command answers.** A step returns each effect a way out names as a
//!   produced envelope typed by the effect's name (decision 0013). When the
//!   host was given a leaf for that name ([`HostConfig::leaves`]) it runs
//!   the leaf's command, off to one side, so no request and no step waits
//!   for it, and calls `step` with what the command answered: see
//!   [`crate::command`]. A command still running when its leaf's time limit
//!   passes is killed, with everything it started, and what the host calls
//!   `step` with says the effect failed.
//!   While a command is running for an effect envelope, the same envelope
//!   produced again does not start a second. A command still running when
//!   the host stops is killed and is not run again when the host starts:
//!   the definition's timeout is the record's way out.
//!
//! A posted envelope names no upstream, so its entry state is chosen by the
//! name in its `producedBy`. Nothing checks that a sender is who it says it
//! is: authenticating senders is not done here.
//!
//! A record a loom holds is served under the type it arrived as, as it
//! stands now, with the state the last step left it in and, as `entered_at`,
//! when it entered that state; what the loom produced is served under the
//! type produced. An envelope whose type is one of the loom's effects is an
//! instruction to its host, not a record for a loom downstream: it is kept
//! in the store, where an answer to it finds its record, and is not served.
//!
//! Two looms may be each other's upstream (`LOOM-weave-cycle`): each polls
//! the other for what it consumes.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use loom_core::{Envelope, LoomManifest, Stateful, Transition};
use loom_engine::{Answer, Arrival, Engine, Held, MemoryStore, Store};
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
    command::{self, Leaves},
    construct::{ConstructionError, Loom, LoomParts},
    failure::StoreError,
    http::{self, EnvelopeView, Records, SubmitError, unix_ms},
    upstream::HttpUpstream,
};

/// How often a host polls its loom's upstreams unless it is told otherwise.
pub const DEFAULT_POLL: Duration = Duration::from_secs(1);

/// How long a host waits before it calls `step` again after its store
/// failed, in milliseconds.
const RETRY_MS: u64 = 1_000;

/// What a host is told when it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    /// How long the host waits between two polls of each upstream. The
    /// first is one such wait after the loom starts. It paces nothing else:
    /// a record that arrives, or one whose wake time passes, is stepped
    /// then.
    pub poll: Duration,
    /// The leaf that carries out each effect the host is to carry out.
    /// The loom's adapters are these: an effect a way out names and no
    /// leaf is given for is a loom that does not start.
    pub leaves: Leaves,
}

impl Default for HostConfig {
    /// A poll every [`DEFAULT_POLL`], and no leaf.
    fn default() -> Self {
        Self {
            poll: DEFAULT_POLL,
            leaves: Leaves::none(),
        }
    }
}

/// A store a host can serve a loom's records from.
///
/// The engine's [`Store`] answers what a step asks. A host also answers
/// `GET /records/{type}`, which reads every record held and everything
/// produced.
pub trait Served<R>: Store<R> {
    /// Every record held, in the order each was first saved.
    fn held(&self) -> Vec<&Held<R>>;

    /// What was produced, the latest envelope of each ID.
    fn produced(&self) -> &[Envelope];
}

impl<R: Clone> Served<R> for MemoryStore<R> {
    fn held(&self) -> Vec<&Held<R>> {
        self.iter().collect()
    }

    fn produced(&self) -> &[Envelope] {
        MemoryStore::produced(self)
    }
}

/// A loom serving its manifest and records, with a host calling its `step`.
///
/// The loom runs until it is shut down or dropped: either stops its tasks.
pub struct RunningLoom {
    base_url: String,
    manifest: LoomManifest,
    /// How many times the host has called `step`.
    steps: Arc<dyn Fn() -> u64 + Send + Sync>,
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

    /// How many times the host has called `step` since the loom started.
    ///
    /// A loom with nothing arriving and no record due is not stepped, so
    /// this stands still while the loom is idle.
    pub fn steps(&self) -> u64 {
        (self.steps)()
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

/// Why a loom was not built, as the error a start answers with.
#[must_use]
pub fn refused(errors: &[ConstructionError]) -> std::io::Error {
    let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
    std::io::Error::other(reasons.join("; "))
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

/// A loom's engine with its host's side of it: the lock, the wake time the
/// last step answered, and the count of steps.
///
/// One lock, so at any moment one `step` is writing (`LOOM-writer`).
struct Hosted<R, S> {
    engine: Mutex<Engine<R, S>>,
    /// The wake time the last step answered, for the task that sleeps
    /// until it.
    wake: watch::Sender<Option<u64>>,
    steps: AtomicU64,
    /// The leaf for each effect the host carries out.
    leaves: Leaves,
    /// The ID of each effect envelope a command is running for.
    running: Mutex<HashSet<String>>,
    /// Told to stop when the loom is: a command still running is killed.
    stopped: watch::Receiver<()>,
}

impl<R, S> Hosted<R, S>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Store<R> + Send + 'static,
{
    /// Call `step` with `arrivals` at the time now, keep the wake time it
    /// answers, start the command for each effect it produced, and return
    /// its answer for each arrival.
    ///
    /// This is the only place the host calls `step`.
    ///
    /// # Errors
    ///
    /// The store's error, as words, when the step could not keep what it
    /// did. The host then calls again in a second.
    fn step(self: &Arc<Self>, arrivals: &[Arrival]) -> Result<Vec<Answer>, String> {
        let stepped = {
            // A poisoned lock is taken anyway: a step changes the store only
            // through the store, which keeps itself whole.
            let mut engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
            self.steps.fetch_add(1, Ordering::Relaxed);
            engine.step(arrivals, unix_ms())
        };
        match stepped {
            Ok(stepped) => {
                self.wake.send_replace(stepped.wake);
                for produced in stepped.produced {
                    self.carry_out(produced);
                }
                Ok(stepped.answers)
            }
            Err(error) => {
                self.wake
                    .send_replace(Some(unix_ms().saturating_add(RETRY_MS)));
                Err(error.to_string())
            }
        }
    }

    /// When `produced` is an effect the host has a command for, run the
    /// command off to one side and call `step` with what it answered
    /// (`LOOM-effects`). Any other envelope is left for whoever polls.
    ///
    /// One command runs for an effect envelope at a time: the same envelope
    /// produced again while its command runs starts nothing, and the answer
    /// that comes is the answer to both. An answer the store could not keep
    /// is lost, and the record's timeout is its way out.
    fn carry_out(self: &Arc<Self>, produced: Envelope) {
        let Some(leaf) = self.leaves.of(&produced.envelope_type) else {
            return;
        };
        let leaf = leaf.clone();
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if !running.insert(produced.id.clone()) {
            return;
        }
        drop(running);

        let hosted = Arc::clone(self);
        let mut stopped = self.stopped.clone();
        tokio::spawn(async move {
            let answered = tokio::select! {
                answer = command::carry_out(&leaf, &produced) => Some(answer),
                _ = stopped.changed() => None,
            };
            hosted
                .running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&produced.id);
            if let Some(answer) = answered {
                let _ = hosted.step(&[Arrival::polled(answer, command::SENDER)]);
            }
        });
    }
}

impl<R, S> Records for Arc<Hosted<R, S>>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Served<R> + Send + 'static,
{
    fn poll(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, StoreError> {
        let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        let store = engine.store();
        // An effect is an instruction to this host, not a record served.
        let effects = engine.loom().effects();

        let consumed = store
            .held()
            .into_iter()
            .filter(|held| {
                held.envelope.envelope_type == record_type && held.envelope.produced_at > since
            })
            .map(as_it_stands);
        let produced = store
            .produced()
            .iter()
            .filter(|envelope| {
                envelope.envelope_type == record_type
                    && envelope.produced_at > since
                    && !effects.contains(&envelope.envelope_type)
            })
            .cloned();
        Ok(consumed.chain(produced).collect())
    }

    /// Call `step` with the envelope, at the time now, and answer with the
    /// step's answer (`LOOM-host`). The gate is the engine's: the table
    /// handed in here is not walked.
    ///
    /// A record this loom cannot read is a shape error, and nothing is held
    /// for it. The same envelope again changes nothing. `SubmitError` has no
    /// variant for a store that could not write, so that is a
    /// [`SubmitError::Gate`] whose message starts `record store:`.
    fn submit(
        &self,
        _table: &[Transition<EnvelopeView, ()>],
        envelope: Envelope,
    ) -> Result<(), SubmitError> {
        let answers =
            self.step(&[Arrival::handed(envelope)])
                .map_err(|error| SubmitError::Gate {
                    message: format!("record store: {error}"),
                })?;
        match answers.into_iter().next() {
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

/// Sleep until the wake time the last step answered, then call `step` with
/// nothing; and again, until `stopped` is told to stop.
///
/// With no wake time the task waits for a step to answer one, and calls
/// nothing. A step that answers a new wake time while the task sleeps
/// changes what it sleeps until.
fn wakes<R, S>(hosted: Arc<Hosted<R, S>>, mut stopped: watch::Receiver<()>) -> JoinHandle<()>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Store<R> + Send + 'static,
{
    let mut wake = hosted.wake.subscribe();

    tokio::spawn(async move {
        loop {
            let due = *wake.borrow_and_update();
            let slept = async {
                match due {
                    Some(at) => {
                        let wait = at.saturating_sub(unix_ms());
                        tokio::time::sleep(Duration::from_millis(wait)).await;
                    }
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                // A store that failed is asked again: `step` set the time.
                () = slept => {
                    let _ = hosted.step(&[]);
                }
                _ = wake.changed() => {}
                _ = stopped.changed() => break,
            }
        }
    })
}

/// An upstream, and how far it has been polled: the highest `producedAt` it
/// has handed over. A host that starts again polls from the epoch, and what
/// arrives a second time changes nothing (`LOOM-arrival`).
struct Polled {
    upstream: HttpUpstream,
    cursor: u64,
}

/// Poll each of `upstreams` from its cursor and, when anything came back,
/// call `step` with it.
///
/// An upstream that could not be asked gives nothing and keeps its cursor,
/// so the next poll asks again from the same point. So does every upstream
/// when the step could not keep what arrived.
async fn poll_and_step<R, S>(hosted: &Arc<Hosted<R, S>>, upstreams: &mut [Polled])
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Store<R> + Send + 'static,
{
    let mut arrivals = Vec::new();
    let mut cursors = Vec::with_capacity(upstreams.len());
    for polled in upstreams.iter() {
        let mut cursor = polled.cursor;
        if let Ok(envelopes) = polled.upstream.poll::<Value>(polled.cursor).await {
            let name = polled.upstream.name();
            for envelope in envelopes {
                cursor = cursor.max(envelope.produced_at);
                arrivals.push(Arrival {
                    envelope,
                    upstream: name.clone(),
                });
            }
        }
        cursors.push(cursor);
    }

    if !arrivals.is_empty() && hosted.step(&arrivals).is_ok() {
        for (polled, cursor) in upstreams.iter_mut().zip(cursors) {
            polled.cursor = cursor;
        }
    }
}

/// Poll `upstreams` every `period` until `stopped` is told to stop.
///
/// The first poll is one period after the loom starts. One that takes longer
/// than a period delays the next; they do not pile up.
fn polls<R, S>(
    hosted: Arc<Hosted<R, S>>,
    mut upstreams: Vec<Polled>,
    period: Duration,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Store<R> + Send + 'static,
{
    // An interval of no length is refused by tokio; a millisecond is as often
    // as an upstream is asked.
    let period = period.max(Duration::from_millis(1));

    tokio::spawn(async move {
        let mut ticker = interval_at(Instant::now() + period, period);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

        loop {
            let next = async {
                ticker.tick().await;
                poll_and_step(&hosted, &mut upstreams).await;
            };
            tokio::select! {
                () = next => {}
                _ = stopped.changed() => break,
            }
        }
    })
}

/// Start the loom `parts` make on `listener`, which is already bound: keep
/// its records in `store`, serve its routes over them, poll each of
/// `upstreams` for what the loom consumes, and call `step` as the module
/// says.
///
/// This is the one way a loom is started, whatever its definition. The
/// parts are a definition's, with whatever payloads and gate words its
/// author gave them. Where the loom runs is filled in here: the manifest's
/// `id` is the loom's name and the address, its `endpoint` the address, the
/// loom's upstreams are `upstreams`, and the effects it can name are the
/// ones `config` gives a leaf for, beside any the parts already declare.
///
/// A store that already holds records is carried on with: what is due is
/// stepped at once.
///
/// Two looms that are each other's upstream need each other's address before
/// either runs; binding both listeners first gives both.
///
/// # Errors
///
/// An [`std::io::Error`] when the listener has no address, when the parts do
/// not make a loom, each reason given, or when the store cannot be read.
pub fn start<R, S>(
    listener: TcpListener,
    mut parts: LoomParts<R>,
    store: S,
    upstreams: &[String],
    config: HostConfig,
) -> Result<RunningLoom, std::io::Error>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Served<R> + Send + 'static,
{
    let base_url = base_url(&listener)?;
    parts.manifest.id = format!("{}::{base_url}", parts.manifest.name);
    parts.manifest.endpoint = base_url;
    parts.upstreams = upstreams.to_vec();
    let effects = config.leaves.effects().map(str::to_string);
    parts.effects.extend(effects);
    let loom = Loom::new(parts).map_err(|errors| refused(&errors))?;

    let manifest = loom.manifest().clone();
    let upstreams: Vec<Polled> = loom
        .upstreams()
        .iter()
        .map(|endpoint| Polled {
            upstream: HttpUpstream::new(endpoint.as_str(), manifest.consumes.iter().cloned()),
            cursor: 0,
        })
        .collect();
    let due = store
        .next_wake()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let (stop, _) = watch::channel(());
    let hosted = Arc::new(Hosted {
        engine: Mutex::new(Engine::new(loom, store)),
        wake: watch::Sender::new(due),
        steps: AtomicU64::new(0),
        leaves: config.leaves,
        running: Mutex::new(HashSet::new()),
        stopped: stop.subscribe(),
    });

    let app = http::router_with(manifest.clone(), Arc::clone(&hosted), http::ungated());
    let mut tasks = vec![
        serve(listener, app, stop.subscribe()),
        wakes(Arc::clone(&hosted), stop.subscribe()),
    ];
    // A loom with no upstream polls nothing.
    if !upstreams.is_empty() {
        tasks.push(polls(
            Arc::clone(&hosted),
            upstreams,
            config.poll,
            stop.subscribe(),
        ));
    }

    Ok(RunningLoom {
        base_url: manifest.endpoint.clone(),
        manifest,
        steps: Arc::new(move || hosted.steps.load(Ordering::Relaxed)),
        stop,
        tasks,
    })
}

/// Bind `address` and [`start`] the loom `parts` make on it; port 0 picks a
/// free port, and the manifest carries the address actually bound.
///
/// # Errors
///
/// As [`start`], and when the address cannot be bound.
pub async fn start_at<R, S>(
    address: impl ToSocketAddrs,
    parts: LoomParts<R>,
    store: S,
    upstreams: &[String],
    config: HostConfig,
) -> Result<RunningLoom, std::io::Error>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Served<R> + Send + 'static,
{
    start(
        TcpListener::bind(address).await?,
        parts,
        store,
        upstreams,
        config,
    )
}
