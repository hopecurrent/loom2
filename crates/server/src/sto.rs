//! A host: a sto's store, the clock, the network, and calls to `step`.
//!
//! [`start`] serves any sto: it is handed the sto's parts, a store and
//! where the sto's records come from, and knows nothing else about it. This module
//! names no table, no state and no record type (`STOE-host`). It chooses no
//! transition and evaluates no guard: every one of those is the engine's
//! `step`.
//!
//! The host calls `step` on three occasions and no other:
//!
//! - **A record arrives.** `POST /records` calls `step` with the
//!   record that is its body, at the time now, and replies with the step's
//!   outcome: the ID the store handed out, the gate's error, or a record
//!   the sto cannot read. The record is placed in its entry state
//!   (`STOE-entry`) and takes its first open way out in that same step, so
//!   it does not wait to move. A post whose `Idempotency-Key` the host
//!   handed to `step` before is not handed again: it is replied to with
//!   the ID its
//!   record was held under, also when that record is gone
//!   (**`STOE-arrival`**, R16). The host keeps those IDs in its store
//!   ([`Sent`]), each in one write with the step that held its record.
//! - **The wake time passes.** Every `step` returns the next time a record
//!   needs looking at, or none. The host sleeps until the time the last
//!   step returned and calls `step` with nothing. With no wake time it does
//!   not call at all: a sto with nothing to do is idle.
//! - **A state's command ends.** The host calls `step` with how it ended,
//!   by its number: see below.
//!
//! **A state's command** (`STOE-verb`, `STOE-exit`, `STOE-command`). A
//! step also returns the commands it started, one for each record that
//! entered a state with a command, each with its number. For each, the
//! host finds the leaf for its line ([`Leaves::for_line`]): the
//! threading's leaf of that name, else the file `leaves/<line>` beside the
//! weave, else the line itself, run with `sh -c`, for no longer than
//! the leaf's limit. A command written as a list is the program and each
//! argument, and is never handed to `sh -c`: its first item is looked up
//! as a line is. It runs the command off to one side, the record as
//! JSON and nothing else on its standard input, and calls `step` with no
//! arrival and how command N ended: completed on status 0, failed on any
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
//! **Events** (decision 0025). After each step the host says what it did,
//! and it says each command it starts and each that ends, with its exit,
//! the end of its stderr and how long it ran, to the threading's adapters
//! ([`events`]). A command the host killed at its limit is said `TimedOut`,
//! in its ending and in the move after it. Saying an event never waits.
//!
//! **`STOE-entry`.** Every record the host is handed was posted, and it
//! tells the engine only the state its sender named. **`STOE-start`.** A
//! posted record sent to no state is placed at the start (decision 0020,
//! point 8). No upstream is polled (decision 0019). Nothing
//! checks that a sender is who it says it is: authenticating senders is
//! not done here.
//!
//! Nothing produced is served. Every record a sto
//! holds is served at `GET /held`, whatever type it arrived as, as it
//! stands now, with its ID and since when it has been in the state the last
//! step left it in, beside it.

use std::collections::HashMap;
use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use stoe_core::StoManifest;
use stoe_engine::{Arrival, Ended, Engine, Line, Outcome, Started, StepError};
use stoe_host::serve::{self, WeaveId, WithLog};
use stoe_host::threading::Token;
use tokio::{
    net::{TcpListener, ToSocketAddrs},
    sync::watch,
    task::JoinHandle,
    time::Duration,
};

use crate::{
    command::{self, Leaves},
    events::{self, Events},
    http::{self, Records, SubmitError, unix_ms},
};
use stoe_engine::step::Ending;
use stoe_engine::{
    construct::{ConstructionError, Sto, StoParts},
    failure::StoreError,
};
use stoe_host::event::{self, Event, LOG_KEEP};

/// What a host is told when it starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostConfig {
    /// The leaf for each name a state's command line may be, as the
    /// threading gives it: the command it names, and its limit
    /// ([`Leaves::for_line`]).
    pub leaves: Leaves,
    /// The folder `leaves/` is looked for in: the directory of the
    /// weave's file. None is the directory the host was started in.
    pub folder: Option<PathBuf>,
    /// The token every request but `GET /health` must carry; none serves
    /// every request ([`http::guarded`]).
    pub token: Option<Token>,
    /// Who is told each event the host says ([`events`]): none when empty.
    pub adapters: Vec<events::Adapter>,
    /// How much of the end of one command's stderr is kept, in bytes, in
    /// the record's log and in the events: the threading's `log_keep`.
    /// None keeps [`LOG_KEEP`].
    pub log_keep: Option<usize>,
    /// The SHA-256 of the weave's bytes as the host was handed them, which
    /// `GET /health` says; none when it was handed a sto's parts alone.
    pub weave_sha256: Option<String>,
    /// The image every command is run in, a new container of it for each,
    /// as the threading's `image` names it ([`command`]); none runs each
    /// command on the machine itself.
    pub image: Option<String>,
    /// The variables each container is handed, by name, as the
    /// threading's `variables` names them: each one set is passed as
    /// `docker run -e NAME` ([`command`]). Nothing without an image.
    pub variables: Vec<String>,
}

pub use stoe_host::serve::{AsItStands, Served};

/// **`STOE-arrival`.** What a host's store keeps of the posts the host
/// handed to `step` (R16): each one's `Idempotency-Key`, with the ID the store handed out
/// for its record, a record that is gone included. A sender that tries
/// again does not make two records.
///
/// What a store does not keep, the host keeps in memory for as long as it
/// runs: that is all a store in memory does.
pub trait Sent<R>: Served<R> {
    /// Each `Idempotency-Key` kept, with the ID its record was held under, as the
    /// store read them when it was opened.
    fn sent(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Hold what the store is handed from here on, until
    /// [`Sent::write_held`]: the host calls it before each step.
    fn hold(&mut self) {}

    /// Write what was held since [`Sent::hold`], with, when `sent` is
    /// some, that the post whose key it names was handed to `step` and its
    /// record held under the ID beside it, as one write: a store killed in
    /// it keeps all of it or none (`STOE-arrival`).
    ///
    /// # Errors
    ///
    /// When the store could not keep it.
    fn write_held(&mut self, sent: Option<(&str, &str)>) -> Result<(), Self::Error> {
        let _ = sent;
        Ok(())
    }
}

impl<R: Clone> Sent<R> for stoe_engine::MemoryStore<R> {}

/// A sto serving its manifest and records, with a host calling its `step`.
///
/// The sto runs until it is shut down or dropped: either stops its tasks.
pub struct RunningSto {
    base_url: String,
    bound: SocketAddr,
    manifest: StoManifest,
    /// How many times the host has called `step`.
    steps: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// The leaf for each name a state's command line may be.
    leaves: Leaves,
    /// Tells every task of this sto to stop, when sent on or dropped.
    stop: watch::Sender<()>,
    tasks: Vec<JoinHandle<()>>,
}

impl RunningSto {
    /// The base URL the sto listens on, with no trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The address and port the listener is bound to, which may be every
    /// interface. [`base_url`](Self::base_url) is the address to reach it
    /// at.
    pub fn bound(&self) -> SocketAddr {
        self.bound
    }

    /// The manifest the sto serves at `/.well-known/stoe.json`.
    pub fn manifest(&self) -> &StoManifest {
        &self.manifest
    }

    /// The leaf for each name a state's command line may be, as the host
    /// was told.
    pub fn leaves(&self) -> &Leaves {
        &self.leaves
    }

    /// How many times the host has called `step` since the sto started.
    ///
    /// A sto with nothing arriving and no record due is not stepped, so
    /// this stands still while the sto is idle.
    pub fn steps(&self) -> u64 {
        (self.steps)()
    }

    /// Stop the sto and wait until it has stopped: no further step runs, and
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

/// Why a sto was not built, as the error a start replies with.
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

/// A sto's engine with its host's side of it: the lock, the wake time the
/// last step returned, and the count of steps.
///
/// One lock, so at any moment one `step` is writing (`STOE-writer`).
struct Hosted<R, S> {
    engine: Mutex<Engine<R, S>>,
    /// The wake time the last step returned, for the task that sleeps
    /// until it.
    wake: watch::Sender<Option<u64>>,
    steps: AtomicU64,
    /// The leaf for each name a state's command line may be.
    leaves: Leaves,
    /// The number of each state's command that is running.
    commands: Mutex<HashSet<u64>>,
    /// The folder `leaves/` is looked for in.
    folder: PathBuf,
    /// Told to stop when the sto is: a command still running is killed.
    stopped: watch::Receiver<()>,
    /// **`STOE-arrival`.** Each `Idempotency-Key` handed to `step`, with the ID
    /// its record was held under, as the store kept them ([`Sent`]).
    sent: Mutex<HashMap<String, String>>,
    /// Where each event is said (decision 0025).
    events: Events,
    /// The sto's start: where a record sent to no state is placed.
    start: String,
    /// How much of the end of one command's stderr is kept, in bytes.
    log_keep: usize,
    /// The image every command is run in; none runs each on the machine.
    image: Option<String>,
    /// The variables each container is handed, by name.
    variables: Vec<String>,
}

impl<R, S> Hosted<R, S>
where
    R: Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Sent<R> + Send + 'static,
{
    /// Call `step` with `arrivals`, and how each command in `ended` ended,
    /// at the time now, have the store write what the step did as one
    /// write, with `key` when it is the `Idempotency-Key` of an arrival held,
    /// keep the wake time it returns, start each command it
    /// started, write one line to standard error for each record that is
    /// gone, with the state it left (`STOE-gone`), and return its result for
    /// each arrival.
    ///
    /// What the step did is said as events (decision 0025): each arrival
    /// posted or refused, each move, each record gone and each command
    /// started.
    ///
    /// This is the only place the host calls `step`.
    ///
    /// # Errors
    ///
    /// The step's error, as words: the store could not keep what it did,
    /// or a record that moved cannot be written as JSON. What the step
    /// saved before its error is written. The host then
    /// calls again in a second. Nothing else is done with it here: how a
    /// command ended, handed in with a step that failed, is not kept, and is
    /// lost ([`Self::start_command`]).
    fn step(
        self: &Arc<Self>,
        arrivals: &[Arrival],
        ended: &[Ended],
        key: Option<&str>,
    ) -> Result<Vec<Outcome>, String> {
        let stepped = {
            // A poisoned lock is taken anyway: a step changes the store only
            // through the store, which keeps itself whole.
            let mut engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
            self.steps.fetch_add(1, Ordering::Relaxed);
            engine.store_mut().hold();
            let stepped = engine.step(arrivals, ended, unix_ms());
            let sent = match (&stepped, key) {
                (Ok(stepped), Some(key)) => match stepped.outcomes.first() {
                    Some(Outcome::Accepted(held)) => Some((key, held.as_str())),
                    _ => None,
                },
                _ => None,
            };
            let written = engine.store_mut().write_held(sent);
            match (stepped, written) {
                (Err(error), _) => Err(error.to_string()),
                (Ok(_), Err(error)) => Err(format!("record store: {error}")),
                (Ok(stepped), Ok(())) => Ok(stepped),
            }
        };
        match stepped {
            Ok(stepped) => {
                self.wake.send_replace(stepped.wake);
                self.events.stepped(arrivals, &stepped, &self.start, key);
                for started in stepped.started {
                    self.start_command(started);
                }
                // `STOE-gone`: nothing of a record that is gone is kept,
                // and this line is all that is said of it.
                for gone in &stepped.gone {
                    eprintln!("{}", event::gone_line(gone));
                }
                Ok(stepped.outcomes)
            }
            Err(error) => {
                self.wake.send_replace(Some(
                    unix_ms().saturating_add(stoe_host::threading::RETRY_MS),
                ));
                Err(error)
            }
        }
    }

    /// **`STOE-verb`** / **`STOE-exit`.** Run the command `step` started,
    /// off to one side, with its record as JSON on its standard input, and
    /// call `step` with how it ended, by its number.
    ///
    /// Its event `started` is said with the step's ([`Event::stepped`]).
    /// A command whose number is running already starts nothing. The end
    /// of its standard error is written to the host's, with its number
    /// (R11). An ending the store could not keep is lost, and the state's
    /// `after` is the record's way out. A command still running when the
    /// sto stops is killed, and `step` is not told of it.
    fn start_command(self: &Arc<Self>, started: Started) {
        let number = started.number;
        let mut commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        if !commands.insert(number) {
            return;
        }
        drop(commands);
        // The record is in the state whose command this is, and stays in it
        // while the command runs.
        let id = started.id;
        let from = started.state.clone();
        let written = started.line.clone();
        let inside = self.image.is_some();
        let (line, limit) = match started.line {
            Line::String(line) => {
                let leaf = command::for_line(&self.leaves, &line, &self.folder, inside);
                // `for_line` always gives a leaf with a command.
                (Line::String(leaf.command.unwrap_or(line)), leaf.limit)
            }
            Line::List(list) => {
                let (list, limit) = command::for_list(&self.leaves, &list, &self.folder, inside);
                (Line::List(list), limit)
            }
        };
        let container = self
            .image
            .as_deref()
            .map(|image| command::Container::of(image, &self.variables, number));
        // A record read from JSON is written as JSON.
        let input = serde_json::to_vec(&started.record).unwrap_or_default();

        let hosted = Arc::clone(self);
        let mut stopped = self.stopped.clone();
        tokio::spawn(async move {
            let began = std::time::Instant::now();
            let running = async {
                match (&container, &line) {
                    (Some(container), line) => container.run(line, limit, input).await,
                    (None, Line::String(line)) => command::run_line(line, limit, input).await,
                    (None, Line::List(list)) => command::run_list(list, limit, input).await,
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
                eprintln!("sto: command {number}: {said}");
            }
            let timed_out = ran.timed_out;
            let took = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
            // What the record's log is told of this ending, and the event
            // says the same: its exit, the kept end of its stderr, and
            // whether it was killed at its limit. One with no exit status
            // to wait for has no stderr either.
            let none = Ending {
                timed_out,
                ..Ending::default()
            };
            let ending = match &ran.exit {
                Ok(status) => Ending {
                    exit: status.code(),
                    ..none
                }
                .stderr(&ran.stderr, hosted.log_keep),
                Err(_) => none,
            };
            // Ended by a signal: no exit status, and the words say which.
            let message = match &ran.exit {
                Ok(status) => status.code().is_none().then(|| status.to_string()),
                Err(why) => Some(why.clone()),
            };
            hosted
                .events
                .say(&Event::ending(&id, &from, &written, took, &ending, message));
            let ended = Ended {
                number,
                exited: ran.exited(),
                printed: ran.stdout,
                ending,
            };
            // A step that failed has set its retry, and its error is the
            // step's: the ending it could not keep is lost, as `step` says.
            let _ = hosted.step(&[], &[ended], None);
        });
    }
}

/// A step's error as a [`StoreError`]. The step's error says
/// `record store:` itself, so the store's own words are what it is given.
fn store_error<E: std::fmt::Display>(error: StepError<E>) -> StoreError {
    match error {
        StepError::Store(error) => StoreError::Unreadable {
            cause: error.to_string(),
        },
        StepError::Unwritable(unwritable) => StoreError::Unwritable(unwritable),
    }
}

impl<R, S> Records for Arc<Hosted<R, S>>
where
    R: Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Sent<R> + Send + 'static,
{
    fn held(&self) -> Result<Vec<AsItStands>, StoreError> {
        let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        // The step's error says `record store:` itself, so the store's own
        // words are what `StoreError` is given.
        serve::held(&engine).map_err(store_error)
    }

    fn record(&self, id: &str) -> Result<Option<WithLog>, StoreError> {
        let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        serve::record(&engine, id).map_err(store_error)
    }

    /// Call `step` with the record, sent to `state` when the sender named
    /// one (`STOE-side-channel`), at the time now, and reply with the step's
    /// outcome (`STOE-host`).
    ///
    /// A record this sto cannot read is a shape error, and nothing is held
    /// for it. A store that could not write is [`SubmitError::Local`],
    /// replied with 500. A record held is replied with the ID the store
    /// handed out for it.
    ///
    /// **`STOE-arrival`.** A post whose `Idempotency-Key` was handed to
    /// `step` before is not handed again: it is replied to with the ID its
    /// record was held under, whether or not that record is held still. The
    /// key is kept in the same write as the record; a post that was refused
    /// may be sent again. A post with no key is always new.
    fn submit(
        &self,
        record: Value,
        key: Option<String>,
        state: Option<&str>,
    ) -> Result<String, SubmitError> {
        // Held across the step, so the same key posted twice at once is
        // stepped once.
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = key.as_ref().and_then(|key| sent.get(key)) {
            return Ok(held.clone());
        }
        let arrival = match state {
            Some(state) => Arrival::sent(record, state),
            None => Arrival::handed(record),
        };
        let result = self
            .step(&[arrival], &[], key.as_deref())
            .map(|results| results.into_iter().next());
        let held = serve::verdict(result)?;
        if let Some(key) = key {
            sent.insert(key, held.clone());
        }
        Ok(held)
    }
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
    R: Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Sent<R> + Send + 'static,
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
                    let _ = hosted.step(&[], &[], None);
                }
                _ = wake.changed() => {}
                _ = stopped.changed() => break,
            }
        }
    })
}

/// Start the sto `parts` make on `listener`, which is already bound: keep
/// its records in `store`, serve its routes over them, and call `step` as the
/// module says.
///
/// This is the one way a sto is started, whatever its weave. The
/// parts are a weave's, with whatever payloads its author gave them.
/// Where the sto runs is filled in here: the manifest's
/// `id` is the sto's name and the address, and its `endpoint` the address.
///
/// A store that already holds records is carried on with: what is due is
/// stepped at once.
///
/// # Errors
///
/// An [`std::io::Error`] when the listener has no address, when the parts do
/// not make a sto, each reason given, or when the store cannot be read.
pub fn start<R, S>(
    listener: TcpListener,
    mut parts: StoParts<R>,
    store: S,
    config: HostConfig,
) -> Result<RunningSto, std::io::Error>
where
    R: Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Sent<R> + Send + 'static,
{
    let bound = listener.local_addr()?;
    let base_url = base_url(&listener)?;
    parts.manifest.id = format!("{}::{base_url}", parts.manifest.name);
    parts.manifest.endpoint = base_url;
    let folder = config.folder.clone().unwrap_or_default();
    let leaves = config.leaves;
    let sto = Sto::new(parts).map_err(|errors| refused(&errors))?;

    let manifest = sto.manifest().clone();
    let due = store
        .next_wake()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let sent = store.sent();
    let (stop, _) = watch::channel(());
    let (events, mut tasks) = Events::start(&manifest.name, config.adapters, &stop.subscribe());
    let hosted = Arc::new(Hosted {
        start: sto.start().to_string(),
        log_keep: config.log_keep.unwrap_or(LOG_KEEP),
        image: config.image,
        variables: config.variables,
        events,
        engine: Mutex::new(Engine::new(sto, store)),
        wake: watch::Sender::new(due),
        steps: AtomicU64::new(0),
        leaves: leaves.clone(),
        commands: Mutex::new(HashSet::new()),
        folder,
        stopped: stop.subscribe(),
        sent: Mutex::new(sent.into_iter().collect()),
    });

    let app = http::guarded(
        http::router(
            manifest.clone(),
            Arc::clone(&hosted),
            WeaveId {
                name: manifest.name.clone(),
                sha256: config.weave_sha256,
            },
        ),
        config.token,
    );
    tasks.push(spawn_server(listener, app, stop.subscribe()));
    tasks.push(spawn_waker(Arc::clone(&hosted), stop.subscribe()));

    Ok(RunningSto {
        base_url: manifest.endpoint.clone(),
        bound,
        manifest,
        steps: Arc::new(move || hosted.steps.load(Ordering::Relaxed)),
        leaves,
        stop,
        tasks,
    })
}

/// Bind `address` and [`start`] the sto `parts` make on it; port 0 picks a
/// free port, and the manifest carries the address actually bound.
///
/// # Errors
///
/// As [`start`], and when the address cannot be bound.
pub async fn start_at<R, S>(
    address: impl ToSocketAddrs,
    parts: StoParts<R>,
    store: S,
    config: HostConfig,
) -> Result<RunningSto, std::io::Error>
where
    R: Serialize + DeserializeOwned + Send + Sync + 'static,
    S: Sent<R> + Send + 'static,
{
    start(TcpListener::bind(address).await?, parts, store, config)
}
