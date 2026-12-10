//! A host: a loom's store, the clock, the network, and calls to `step`.
//!
//! [`start`] serves any loom: it is handed the loom's parts, a store and
//! where the loom's records come from, and knows nothing else about it. This module
//! names no table, no state and no record type (`LOOM-host`). It chooses no
//! transition and evaluates no guard: every one of those is the engine's
//! `step`.
//!
//! The host calls `step` on four occasions and no other:
//!
//! - **A record arrives.** `POST /records` calls `step` with the envelope,
//!   at the time now, and replies with the step's outcome: accepted, the
//!   gate's error, or a record the loom cannot read. The record is placed
//!   in its entry state (`LOOM-entry`) and takes its first open way out in
//!   that same step, so it does not wait to move.
//! - **An upstream poll returns records.** Each upstream is polled over
//!   HTTP through [`HttpUpstream`] every [`HostConfig::poll`], and `step` is
//!   called with what came back. A poll that returns nothing calls nothing.
//!   An upstream that cannot be reached costs nothing but that poll, and is
//!   asked again on the next one. An upstream that notifies is polled then,
//!   without waiting for the next: see below.
//! - **The wake time passes.** Every `step` returns the next time a record
//!   needs looking at, or none. The host sleeps until the time the last
//!   step returned and calls `step` with nothing. With no wake time it does
//!   not call at all: a loom with nothing to do and no upstream is idle.
//! - **A command gives its result.** A step returns each effect a way out names as a
//!   produced envelope typed by the effect's name (decision 0013). The
//!   host has a command for every effect a way out runs: the host
//!   document's, the run's `sh`, or the file in the leaves folder
//!   ([`Leaves::completed`]), and a host with none for one does not start.
//!   It runs the command, off to one side, so no request and no step waits
//!   for it, and calls `step` with what the command gave as its result: see
//!   [`crate::command`]. A command still running when its leaf's time limit
//!   passes is killed, with everything it started, and what the host calls
//!   `step` with says the effect failed.
//!   While a command is running for an effect envelope, the same envelope
//!   produced again does not start a second. A command still running when
//!   the host stops is killed and is not run again when the host starts:
//!   the definition's timeout is the record's way out.
//!
//! **A state's command** (`LOOM-verb`, `LOOM-exit`, `LOOM-command`). A
//! step also returns the commands it started, one for each record that
//! entered a state with a command, each with its number. For each, the
//! host finds the leaf for its line ([`Leaves::for_line`]): the host
//! document's leaf of that name, else the file `leaves/<line>` beside the
//! definition, else the line itself, run with `sh -c`, for no longer than
//! the leaf's limit. A command written as a list is the program and each
//! argument, and is never handed to `sh -c`: its first item is looked up
//! as a line is. It runs the command off to one side, the record as
//! JSON and nothing else on its standard input, and calls `step` with no
//! arrival and how command N ended: passed on status 0, failed on any
//! other end, a kill at its limit among them, with what it printed. It
//! never learns which record the command was for: it passes the number
//! back. The end of the command's standard error is written to the host's
//! standard error with its number, and nothing of it is kept. A command
//! whose number is running is not started again. A command runs to its
//! end when its record has left the state, and `step` shows that ending to
//! nothing. A command still running when the host stops is killed, and is
//! not run again when the host starts: the state's `after` is the record's
//! way out.
//!
//! **`LOOM-entry`.** The host knows where each record arrived from: it was
//! posted, or polled from the upstream at an address, or given by the
//! leaf of an effect. It is told an entry state for each of those and each
//! record type ([`Binding`]), and tells the engine the source of every
//! arrival. A posted or polled record of a type it was told nothing for is
//! refused, with the reason; a leaf's result it was told nothing for is
//! the input to the record that ran the effect, and is not kept. An
//! upstream is polled for the types bound for it and no other.
//!
//! A host given no host document ([`HostConfig::document`]) places a
//! posted record of a type the definition consumes in the definition's
//! entry state, when it names one. When it names several, the host cannot
//! choose, and such a record is refused: the reason says a host document
//! is needed. Nothing checks that a sender is who it says it is:
//! authenticating senders is not done here.
//!
//! What the loom produced is served at `GET /records/{type}?since=` under
//! the type produced, and that is what a downstream polls. A record a loom
//! holds is served at `GET /held/{type}` under the type it arrived as, as
//! it stands now, with the state the last step left it in and, as
//! `entered_at`, when it entered that state. An envelope whose type is one of the loom's effects is an
//! instruction to its host, not a record for a loom downstream: it is kept
//! in the store, where a result to it finds its record, and is not served.
//!
//! **A notification.** The host may be told downstreams to notify
//! ([`HostConfig::notify`]). When a step produced something a downstream
//! could poll, the host sends each one `POST /notify` saying which address is
//! notifying, its own, and nothing else ([`loom_engine::serve`]). One step is
//! one notification to each downstream, however many records it produced, and
//! steps that end while a notification is on its way are one more. A notification is sent
//! off to one side: no step and no result waits for it. One that fails is
//! said on standard error and is not sent again (decision 0012: a notification may
//! be lost).
//!
//! A host that is notified polls the upstream the notification names, now, when that
//! address is one of its upstreams. A notification from any other address does
//! nothing, and is replied to the same. The records still travel by the
//! poll. The regular poll is the fallback for a notification that was lost:
//! [`HostConfig::poll`] may be long, or [`Poll::Off`].
//!
//! Two looms may be each other's upstream (`LOOM-weave-cycle`): each polls
//! the other for what it consumes.

use std::collections::{BTreeSet, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use loom_core::{Envelope, LoomManifest, Stateful};
use loom_engine::serve;
use loom_engine::{Arrival, Ended, Engine, Line, Outcome, Started, StepError, Store};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::{
    net::{TcpListener, ToSocketAddrs},
    sync::{Notify, watch},
    task::JoinHandle,
    time::{Duration, Instant, MissedTickBehavior, interval_at},
};

use crate::{
    command::{self, Leaves},
    http::{self, NOTIFY_PATH, Records, SubmitError, unix_ms},
    upstream::HttpUpstream,
};
use loom_engine::{
    construct::{Binding, ConstructionError, Loom, LoomParts, Source, bound_upstreams},
    failure::StoreError,
};

pub use loom_engine::host::DEFAULT_POLL;

/// How long a notification may take to be replied to before it is given up.
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(5);

/// What a host is told when it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    /// How long the host waits between two polls of each upstream, or
    /// that it polls none on a timer. The first is one such wait after the
    /// loom starts. It paces nothing else: a record that arrives, or one
    /// whose wake time passes, is stepped then, and an upstream that notifies
    /// is polled then.
    pub poll: Poll,
    /// The address of each downstream to notify when a step produced
    /// something it could poll.
    pub notify: Vec<String>,
    /// The leaf that carries out each effect, as the host document gives
    /// it. An effect a way out runs that has none, or whose leaf names no
    /// command, is carried out by the `sh` its run carries or the file in
    /// the leaves folder ([`Leaves::completed`]); with neither, the loom
    /// does not start.
    pub leaves: Leaves,
    /// The folder `leaves/` is looked for in: the directory of the
    /// definition's file. None is the directory the host was started in.
    pub folder: Option<PathBuf>,
    /// Whether the host was given a host document. A host given none places
    /// a posted record of a type the definition consumes in its one entry
    /// state, and refuses one when there are several.
    pub document: bool,
}

impl Default for HostConfig {
    /// A poll every [`DEFAULT_POLL`], no downstream to notify, no leaf,
    /// `leaves/` looked for in the working directory, and a host document.
    fn default() -> Self {
        Self {
            poll: Poll::Every(DEFAULT_POLL),
            notify: Vec::new(),
            leaves: Leaves::none(),
            folder: None,
            document: true,
        }
    }
}

pub use loom_engine::serve::{ENTERED_AT, Poll, Served};

/// A loom serving its manifest and records, with a host calling its `step`.
///
/// The loom runs until it is shut down or dropped: either stops its tasks.
pub struct RunningLoom {
    base_url: String,
    bound: SocketAddr,
    manifest: LoomManifest,
    /// How many times the host has called `step`.
    steps: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// How many times the host has polled an upstream.
    polls: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// The leaf that carries out each effect, each with its command.
    leaves: Leaves,
    /// Tells every task of this loom to stop, when sent on or dropped.
    stop: watch::Sender<()>,
    tasks: Vec<JoinHandle<()>>,
}

impl RunningLoom {
    /// The base URL the loom listens on, with no trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The address and port the listener is bound to, which may be every
    /// interface. [`base_url`](Self::base_url) is the address to reach it
    /// at.
    pub fn bound(&self) -> SocketAddr {
        self.bound
    }

    /// The manifest the loom serves at `/.well-known/loom.json`.
    pub fn manifest(&self) -> &LoomManifest {
        &self.manifest
    }

    /// The leaf that carries out each effect, each with the command found
    /// for it.
    pub fn leaves(&self) -> &Leaves {
        &self.leaves
    }

    /// How many times the host has called `step` since the loom started.
    ///
    /// A loom with nothing arriving and no record due is not stepped, so
    /// this stands still while the loom is idle.
    pub fn steps(&self) -> u64 {
        (self.steps)()
    }

    /// How many times the host has polled an upstream since the loom
    /// started: one for each upstream each time it is asked, whether or
    /// not it replied.
    pub fn polls(&self) -> u64 {
        (self.polls)()
    }

    /// Stop the loom and wait until it has stopped: no further step runs, and
    /// the address it served on replies no more.
    pub async fn shutdown(self) {
        // Nothing listens only when every task has already ended.
        let _ = self.stop.send(());
        for task in self.tasks {
            // A task that panicked has stopped, which is what is waited for.
            let _ = task.await;
        }
    }
}

/// Why a loom was not built, as the error a start replies with.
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

/// A loom's engine with its host's side of it: the lock, the wake time the
/// last step returned, and the count of steps.
///
/// One lock, so at any moment one `step` is writing (`LOOM-writer`).
struct Hosted<R, S> {
    engine: Mutex<Engine<R, S>>,
    /// The wake time the last step returned, for the task that sleeps
    /// until it.
    wake: watch::Sender<Option<u64>>,
    steps: AtomicU64,
    /// The leaf for each effect the host carries out.
    leaves: Leaves,
    /// The ID of each effect envelope a command is running for.
    running: Mutex<HashSet<String>>,
    /// The number of each state's command that is running.
    commands: Mutex<HashSet<u64>>,
    /// The folder `leaves/` is looked for in.
    folder: PathBuf,
    /// Told to stop when the loom is: a command still running is killed.
    stopped: watch::Receiver<()>,
    /// One for each downstream to notify, told when a step produced
    /// something a downstream could poll.
    downstreams: Vec<Arc<Notify>>,
    /// Each upstream that has notified and has not been polled since.
    notified: Mutex<BTreeSet<String>>,
    /// Told when an upstream notified: the task that polls is waiting on it.
    nudge: Notify,
    /// How many times an upstream has been polled.
    polls: AtomicU64,
    /// The definition's entry states, when the host was given no host
    /// document and there are several: a posted record of a type nothing
    /// binds is refused, saying a host document is needed.
    undecided: Option<Vec<String>>,
}

impl<R, S> Hosted<R, S>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Store<R> + Send + 'static,
{
    /// Call `step` with `arrivals`, and how each command in `ended` ended,
    /// at the time now, keep the wake time it returns, have each downstream
    /// notified when it produced something to poll, start the command for
    /// each effect it produced and each command it started, write one line
    /// to standard error for each record that is gone, with the state it
    /// left (`LOOM-gone`), and return its result for each arrival.
    ///
    /// This is the only place the host calls `step`.
    ///
    /// # Errors
    ///
    /// The step's error, as words: the store could not keep what it did,
    /// or a record that moved cannot be written as JSON. The host then
    /// calls again in a second. Nothing else is done with it here: a
    /// result handed in with a step that failed is not kept, and is lost
    /// ([`Self::carry_out`]).
    fn step(
        self: &Arc<Self>,
        arrivals: &[Arrival],
        ended: &[Ended],
    ) -> Result<Vec<Outcome>, String> {
        let (stepped, news) = {
            // A poisoned lock is taken anyway: a step changes the store only
            // through the store, which keeps itself whole.
            let mut engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
            self.steps.fetch_add(1, Ordering::Relaxed);
            let stepped = engine.step(arrivals, ended, unix_ms());
            let news = stepped
                .as_ref()
                .is_ok_and(|stepped| serve::news(&engine, &stepped.produced));
            (stepped, news)
        };
        match stepped {
            Ok(stepped) => {
                self.wake.send_replace(stepped.wake);
                // One step, one notification to each downstream. Telling waits for
                // nothing: the notification is sent by a task of its own.
                if news {
                    for told in &self.downstreams {
                        told.notify_one();
                    }
                }
                for produced in stepped.produced {
                    self.carry_out(produced);
                }
                for started in stepped.started {
                    self.start_command(started);
                }
                // `LOOM-gone`: nothing of a record that is gone is kept,
                // and this line is all that is said of it.
                for state in stepped.gone {
                    eprintln!("loom: a record left {state:?} for nowhere and is gone");
                }
                Ok(stepped.outcomes)
            }
            Err(error) => {
                self.wake
                    .send_replace(Some(unix_ms().saturating_add(loom_engine::host::RETRY_MS)));
                Err(error.to_string())
            }
        }
    }

    /// When `produced` is an effect the host has a command for, run the
    /// command off to one side and call `step` with what it gave as its result
    /// (`LOOM-effects`). Any other envelope is left for whoever polls.
    ///
    /// One command runs for an effect envelope at a time: the same envelope
    /// produced again while its command runs starts nothing, and the result
    /// that comes is the result to both. A result the store could not keep
    /// is lost, and the record's timeout is its way out.
    fn carry_out(self: &Arc<Self>, produced: Envelope) {
        let Some(leaf) = self.leaves.of(&produced.envelope_type) else {
            return;
        };
        let leaf = leaf.clone();
        // The results the run of the effect declares: what the command's
        // result is read against.
        let results = {
            let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
            engine.loom().results(&produced.envelope_type).to_vec()
        };
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if !running.insert(produced.id.clone()) {
            return;
        }
        drop(running);

        let hosted = Arc::clone(self);
        let mut stopped = self.stopped.clone();
        tokio::spawn(async move {
            let replied = tokio::select! {
                result = command::carry_out(&leaf, &results, &produced) => result,
                _ = stopped.changed() => None,
            };
            hosted
                .running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&produced.id);
            if let Some(result) = replied {
                let effect = produced.envelope_type.as_str();
                // A step that failed has set its retry, and its error is the
                // step's: the result it could not keep is lost, as `step` says.
                let _ = hosted.step(&[Arrival::leaf(result, effect)], &[]);
            }
        });
    }

    /// **`LOOM-verb`** / **`LOOM-exit`.** Run the command `step` started,
    /// off to one side, with its record as JSON on its standard input, and
    /// call `step` with how it ended, by its number.
    ///
    /// A command whose number is running already starts nothing. The end
    /// of its standard error is written to the host's, with its number
    /// (R11). An ending the store could not keep is lost, and the state's
    /// `after` is the record's way out. A command still running when the
    /// loom stops is killed, and `step` is not told of it.
    fn start_command(self: &Arc<Self>, started: Started) {
        let number = started.number;
        let mut commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        if !commands.insert(number) {
            return;
        }
        drop(commands);
        let (line, limit) = match started.line {
            Line::String(line) => {
                let leaf = command::for_line(&self.leaves, &line, &self.folder);
                // `for_line` always gives a leaf with a command.
                (Line::String(leaf.command.unwrap_or(line)), leaf.limit)
            }
            Line::List(list) => {
                let (list, limit) = command::for_list(&self.leaves, &list, &self.folder);
                (Line::List(list), limit)
            }
        };
        // A record read from JSON is written as JSON.
        let input = serde_json::to_vec(&started.record).unwrap_or_default();

        let hosted = Arc::clone(self);
        let mut stopped = self.stopped.clone();
        tokio::spawn(async move {
            let running = async {
                match &line {
                    Line::String(line) => command::run_line(line, limit, input).await,
                    Line::List(list) => command::run_list(list, limit, input).await,
                }
            };
            let ran = tokio::select! {
                ran = running => Some(ran),
                _ = stopped.changed() => None,
            };
            hosted
                .commands
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&number);
            let Some(ran) = ran else {
                return;
            };
            let said = ran.said();
            if !said.is_empty() {
                eprintln!("loom: command {number}: {said}");
            }
            let ended = Ended {
                number,
                exited: ran.exited(),
                printed: ran.stdout,
            };
            // A step that failed has set its retry, and its error is the
            // step's: the ending it could not keep is lost, as `step` says.
            let _ = hosted.step(&[], &[ended]);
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
        serve::polled(&engine, record_type, since).map_err(|error| StoreError::Unreadable {
            cause: error.to_string(),
        })
    }

    fn held(&self, record_type: &str) -> Result<Vec<Envelope>, StoreError> {
        let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        // The step's error says `record store:` itself, so the store's own
        // words are what `StoreError` is given.
        serve::held(&engine, record_type).map_err(|error| match error {
            StepError::Store(error) => StoreError::Unreadable {
                cause: error.to_string(),
            },
            StepError::Unwritable(unwritable) => StoreError::Unwritable(unwritable),
        })
    }

    /// Call `step` with the envelope, at the time now, and reply with the
    /// step's outcome (`LOOM-host`).
    ///
    /// A record this loom cannot read is a shape error, and nothing is held
    /// for it. The same envelope again changes nothing. A store that could
    /// not write is [`SubmitError::Local`], replied with 500.
    fn submit(&self, envelope: Envelope) -> Result<(), SubmitError> {
        if let Some(entries) = &self.undecided {
            let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
            let loom = engine.loom();
            let record_type = envelope.envelope_type.as_str();
            let consumed = loom.manifest().consumes.iter().any(|t| t == record_type);
            let posted = Source::Posted;
            let bound = loom.bound_types(&posted).any(|t| t == record_type);
            if consumed && !bound {
                return Err(SubmitError::Gate {
                    message: format!(
                        "no entry state is bound for {record_type:?} records from posted: the definition names several entry states, {entries:?}, so a host document is needed to say which one a posted record enters"
                    ),
                });
            }
        }
        let result = self
            .step(&[Arrival::handed(envelope)], &[])
            .map(|results| results.into_iter().next());
        serve::verdict(result)
    }

    /// Mark the upstream the notification is from as one to poll, and tell the
    /// task that polls. A notification that names no upstream of this loom marks
    /// nothing. Many notifications from one upstream before it is polled are one
    /// poll.
    fn notified(&self, body: &[u8]) {
        let from = {
            let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
            serve::notified(&engine, body)
        };
        if let Some(upstream) = from {
            let mut notified = self.notified.lock().unwrap_or_else(PoisonError::into_inner);
            notified.insert(upstream);
            drop(notified);
            self.nudge.notify_one();
        }
    }
}

/// Send `downstream` a notification from `endpoint` each time `told` is told, until
/// `stopped` is told to stop.
///
/// A notification that fails is said on standard error and is not sent again: the
/// downstream's own poll brings what it missed. Being told again while a
/// notification is on its way is one more, however many times.
fn spawn_notifier(
    endpoint: &str,
    downstream: &str,
    told: Arc<Notify>,
    client: reqwest::Client,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()> {
    let downstream = downstream.trim_end_matches('/').to_string();
    let url = format!("{downstream}{NOTIFY_PATH}");
    let body = serve::notification(endpoint);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = told.notified() => {}
                _ = stopped.changed() => break,
            }
            let sent = client.post(&url).json(&body).timeout(NOTIFY_TIMEOUT).send();
            let replied = tokio::select! {
                replied = sent => replied,
                _ = stopped.changed() => break,
            };
            if let Err(error) = replied.and_then(reqwest::Response::error_for_status) {
                eprintln!("loom: a notification to {downstream} was lost: {error}");
            }
        }
    })
}

/// Serve `app` on `listener` until `stopped` is told to stop.
fn spawn_server(
    listener: TcpListener,
    app: axum::Router,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        // axum 0.8 never returns an error here: a connection it cannot
        // accept is waited on and tried again, and it returns once
        // `stopped` says stop, which `shutdown` waits for.
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                // A sender that was dropped is a stop too.
                let _ = stopped.changed().await;
            })
            .await;
    })
}

/// Sleep until the wake time the last step returned, then call `step` with
/// nothing; and again, until `stopped` is told to stop.
///
/// With no wake time the task waits for a step to return one, and calls
/// nothing. A step that returns a new wake time while the task sleeps
/// changes what it sleeps until.
fn spawn_waker<R, S>(hosted: Arc<Hosted<R, S>>, mut stopped: watch::Receiver<()>) -> JoinHandle<()>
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
                    // Its error is the step's: it has set the time to try again.
                    let _ = hosted.step(&[], &[]);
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

/// Poll each of `upstreams` from its cursor, or only the ones `only` names
/// when it is given, and, when anything came back, call `step` with it.
///
/// An upstream that could not be asked gives nothing and keeps its cursor,
/// so the next poll asks again from the same point. So does every upstream
/// when the step could not keep what arrived.
async fn poll_and_step<R, S>(
    hosted: &Arc<Hosted<R, S>>,
    upstreams: &mut [Polled],
    only: Option<&BTreeSet<String>>,
) where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Store<R> + Send + 'static,
{
    let mut arrivals = Vec::new();
    let mut cursors = Vec::with_capacity(upstreams.len());
    for (at, polled) in upstreams.iter().enumerate() {
        if only.is_some_and(|only| !only.contains(polled.upstream.endpoint())) {
            continue;
        }
        hosted.polls.fetch_add(1, Ordering::Relaxed);
        let mut cursor = polled.cursor;
        if let Ok(envelopes) = polled.upstream.poll::<Value>(polled.cursor).await {
            for envelope in envelopes {
                cursor = cursor.max(envelope.produced_at);
                arrivals.push(Arrival::polled(envelope, polled.upstream.endpoint()));
            }
        }
        cursors.push((at, cursor));
    }

    if !arrivals.is_empty() && hosted.step(&arrivals, &[]).is_ok() {
        for (at, cursor) in cursors {
            if let Some(polled) = upstreams.get_mut(at) {
                polled.cursor = cursor;
            }
        }
    }
}

/// Poll `upstreams` as `poll` says, and each one when it notifies, until
/// `stopped` is told to stop.
///
/// The first regular poll is one period after the loom starts. One that
/// takes longer than a period delays the next; they do not pile up. A
/// regular poll asks every upstream, so it is also the poll of each that
/// had notified. With [`Poll::Off`] there is no regular poll.
fn spawn_poller<R, S>(
    hosted: Arc<Hosted<R, S>>,
    mut upstreams: Vec<Polled>,
    poll: Poll,
    mut stopped: watch::Receiver<()>,
) -> JoinHandle<()>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Store<R> + Send + 'static,
{
    let mut ticker = match poll {
        Poll::Every(period) => {
            // An interval of no length is refused by tokio; a millisecond is
            // as often as an upstream is asked.
            let period = period.max(Duration::from_millis(1));
            let mut ticker = interval_at(Instant::now() + period, period);
            ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
            Some(ticker)
        }
        Poll::Off => None,
    };

    tokio::spawn(async move {
        loop {
            let ticked = async {
                match &mut ticker {
                    Some(ticker) => {
                        ticker.tick().await;
                    }
                    None => std::future::pending().await,
                }
            };
            let regular = tokio::select! {
                () = ticked => true,
                () = hosted.nudge.notified() => false,
                _ = stopped.changed() => break,
            };
            let notified = {
                let mut notified = hosted
                    .notified
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                std::mem::take(&mut *notified)
            };
            let only = (!regular).then_some(&notified);
            tokio::select! {
                () = poll_and_step(&hosted, &mut upstreams, only) => {}
                _ = stopped.changed() => break,
            }
        }
    })
}

/// Start the loom `parts` make on `listener`, which is already bound: keep
/// its records in `store`, serve its routes over them, place what arrives as
/// `bindings` say, poll each upstream they name for the types bound for it,
/// and call `step` as the module says.
///
/// This is the one way a loom is started, whatever its definition. The
/// parts are a definition's, with whatever payloads and gate words its
/// author gave them. Where the loom runs is filled in here: the manifest's
/// `id` is the loom's name and the address, its `endpoint` the address, the
/// loom's upstreams are the ones `bindings` name, the address it notifies from
/// is the one bound, its bindings are
/// `bindings` and what each leaf of `config` says of its results, and the
/// effects it can name are the ones `config` gives a leaf for, beside any
/// the parts already declare.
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
/// not make a loom, each reason given: a binding to a state the definition
/// does not name as an entry state is one. Or when the store cannot be
/// read.
pub fn start<R, S>(
    listener: TcpListener,
    mut parts: LoomParts<R>,
    store: S,
    bindings: &[Binding],
    config: HostConfig,
) -> Result<RunningLoom, std::io::Error>
where
    R: Stateful + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Served<R> + Send + 'static,
{
    let bound = listener.local_addr()?;
    let base_url = base_url(&listener)?;
    parts.manifest.id = format!("{}::{base_url}", parts.manifest.name);
    parts.manifest.endpoint = base_url;
    parts.upstreams = bound_upstreams(bindings);
    parts.bindings = bindings.to_vec();
    let folder = config.folder.clone().unwrap_or_default();
    let leaves = config
        .leaves
        .completed(&parts.runs, |effect| command::leaf_file(effect, &folder))
        .map_err(std::io::Error::other)?;
    parts.bindings.extend(leaves.bindings());
    parts.effects.extend(leaves.effects().map(str::to_string));
    let mut undecided = None;
    if !config.document {
        match parts.entries.as_slice() {
            [entry] => {
                for record_type in &parts.manifest.consumes {
                    let posted = Source::Posted;
                    let bound = parts.bindings.iter().any(|binding| {
                        binding.source == posted && &binding.record_type == record_type
                    });
                    if !bound {
                        parts.bindings.push(Binding::posted(record_type, entry));
                    }
                }
            }
            [] => {}
            several => undecided = Some(several.to_vec()),
        }
    }
    let loom = Loom::new(parts).map_err(|errors| refused(&errors))?;

    let manifest = loom.manifest().clone();
    let upstreams: Vec<Polled> = loom
        .upstreams()
        .iter()
        .map(|endpoint| {
            let source = Source::Upstream(endpoint.clone());
            Polled {
                upstream: HttpUpstream::new(endpoint.as_str(), loom.bound_types(&source)),
                cursor: 0,
            }
        })
        .collect();
    let due = store
        .next_wake()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let (stop, _) = watch::channel(());
    let told: Vec<Arc<Notify>> = config
        .notify
        .iter()
        .map(|_| Arc::new(Notify::new()))
        .collect();
    let hosted = Arc::new(Hosted {
        engine: Mutex::new(Engine::new(loom, store)),
        wake: watch::Sender::new(due),
        steps: AtomicU64::new(0),
        leaves: leaves.clone(),
        running: Mutex::new(HashSet::new()),
        commands: Mutex::new(HashSet::new()),
        folder,
        stopped: stop.subscribe(),
        downstreams: told.clone(),
        notified: Mutex::new(BTreeSet::new()),
        nudge: Notify::new(),
        polls: AtomicU64::new(0),
        undecided,
    });

    let app = http::router(manifest.clone(), Arc::clone(&hosted));
    let mut tasks = vec![
        spawn_server(listener, app, stop.subscribe()),
        spawn_waker(Arc::clone(&hosted), stop.subscribe()),
    ];
    let client = reqwest::Client::new();
    for (downstream, told) in config.notify.iter().zip(told) {
        tasks.push(spawn_notifier(
            &manifest.endpoint,
            downstream,
            told,
            client.clone(),
            stop.subscribe(),
        ));
    }
    // A loom with no upstream polls nothing.
    if !upstreams.is_empty() {
        tasks.push(spawn_poller(
            Arc::clone(&hosted),
            upstreams,
            config.poll,
            stop.subscribe(),
        ));
    }

    let counted = Arc::clone(&hosted);
    Ok(RunningLoom {
        base_url: manifest.endpoint.clone(),
        bound,
        manifest,
        steps: Arc::new(move || hosted.steps.load(Ordering::Relaxed)),
        polls: Arc::new(move || counted.polls.load(Ordering::Relaxed)),
        leaves,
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
    bindings: &[Binding],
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
        bindings,
        config,
    )
}
