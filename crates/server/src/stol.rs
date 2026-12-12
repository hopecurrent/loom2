//! The laptop's host: the one host, [`stol_host::host::Host`], carried out
//! with tokio, axum, processes and the journal (decision 0035, point 2).
//!
//! [`start`] serves any stol: it is handed the stol's parts, a store and
//! what the threading says, and knows nothing else about it. Every choice is
//! the host's: what a request is answered, when `step` is called, the events
//! and their IDs, how a command's ending is read and the time to wake. This
//! module names no table, no state and no record type (`STOL-host`); it
//! calls `step` nowhere, and holds the host behind one lock, so at any
//! moment one `step` is writing (`STOL-writer`). It only carries out what
//! the host says:
//!
//! - **listen.** axum hands each request to [`Host::fetch`](shared::Host::fetch) and sends its
//!   reply ([`http`]).
//! - **run** (`STOL-verb`, `STOL-exit`, `STOL-command`). Each command the
//!   host says to start ([`Host::commands`](shared::Host::commands)) is found for its line
//!   ([`Leaves::for_line`]): the threading's leaf of that name, else the
//!   file `leaves/<line>` beside the weave, else the line itself, run with
//!   `sh -c`, for no longer than the leaf's limit; in a new container of
//!   the threading's image when it names one ([`command`]). A command
//!   written as a list is the program and each argument, and is never
//!   handed to `sh -c`: its first item is looked up as a line is. It runs
//!   off to one side, the record as JSON and nothing else on its standard
//!   input, and how it ended is handed back by its number
//!   ([`Host::command_ended`](shared::Host::command_ended)), once: an ending the store could not keep
//!   the host says again itself, at the wake it asks for a second later
//!   (decision 0035, "Where the two hosts differ"). A command whose number
//!   is running is not started again. A command still running when the stol stops is killed, and is
//!   not run again when it starts: the state's `after` is the record's way
//!   out. A command whose record is deleted while it runs
//!   ([`Host::stops`](shared::Host::stops)) is killed the same way
//!   (`STOL-delete`).
//! - **deliver** (decision 0025). Each event the host says
//!   ([`Host::deliveries`](shared::Host::deliveries)) is queued for the adapters it names ([`events`](crate::events)):
//!   delivering never waits.
//! - **wake.** One task sleeps until the time the host last asked for, and
//!   calls [`Host::alarm`](shared::Host::alarm). With no time it calls nothing: a stol with
//!   nothing to do is idle.
//! - **log.** Each line the host says ([`Host::log`](shared::Host::log)) is written to
//!   standard error.
//!
//! What the laptop does that another place need not: a command is killed
//! when the stol stops, an adapter's queue drops an event when it is full,
//! and [`RunningStol::steps`] counts the calls to `step`.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Serialize, de::DeserializeOwned};
use stol_core::StolManifest;
use stol_engine::construct::{ConstructionError, StolParts};
use stol_engine::{Line, Started};
use stol_host::Keep;
use stol_host::event::LOG_KEEP;
use stol_host::host::{self as shared, Ran, Told};
use stol_host::request::{Request, Response};
use stol_host::serve::{WeaveId, sha256};
use stol_host::threading::{Settled, Token};
use tokio::{
    net::{TcpListener, ToSocketAddrs},
    sync::{Notify, watch},
    task::JoinHandle,
    time::Duration,
};

use crate::{
    command::{self, Leaves},
    events::Events,
    http::{self, Fetch},
};

/// The host this module carries out, over the store `S`.
type Host<R, S> = shared::Host<R, S>;

/// A record a stol on the laptop holds: read and written as JSON, and
/// handed between its tasks.
pub trait Record: Serialize + DeserializeOwned + Send + Sync + 'static {}

impl<R: Serialize + DeserializeOwned + Send + Sync + 'static> Record for R {}

/// A store a stol on the laptop keeps its records in, handed between its
/// tasks.
pub trait Kept<R>: Keep<R> + Send + 'static {}

impl<R, S: Keep<R> + Send + 'static> Kept<R> for S {}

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
    /// every request. The host checks it ([`Host::fetch`](shared::Host::fetch)).
    pub token: Option<Token>,
    /// Who is told each event the host says ([`events`](crate::events)): none when empty.
    pub adapters: Vec<Settled>,
    /// How much of the end of one command's stderr is kept, in bytes, in
    /// the record's log and in the events: the threading's `log_keep`.
    /// None keeps [`LOG_KEEP`].
    pub log_keep: Option<usize>,
    /// The weave as the host was handed it, its bytes as text: `GET
    /// /weave` serves it, and `GET /health` says its SHA-256. None when
    /// it was handed a stol's parts alone.
    pub weave: Option<String>,
    /// The image every command is run in, a new container of it for each,
    /// as the threading's `image` names it ([`command`]); none runs each
    /// command on the machine itself.
    pub image: Option<String>,
    /// The variables each container is handed, by name, as the
    /// threading's `variables` names them: each one set is passed as
    /// `docker run -e NAME` ([`command`]). Nothing without an image.
    pub variables: Vec<String>,
}

pub use stol_host::serve::{AsItStands, Served};

/// A stol serving its manifest and records, with a host calling its `step`.
///
/// The stol runs until it is shut down or dropped: either stops its tasks.
pub struct RunningStol {
    base_url: String,
    bound: SocketAddr,
    manifest: StolManifest,
    /// How many times the host has called `step`.
    steps: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// The leaf for each name a state's command line may be.
    leaves: Leaves,
    /// Tells every task of this stol to stop, when sent on or dropped.
    stop: watch::Sender<()>,
    tasks: Vec<JoinHandle<()>>,
}

impl RunningStol {
    /// The base URL the stol listens on, with no trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The address and port the listener is bound to, which may be every
    /// interface. [`base_url`](Self::base_url) is the address to reach it
    /// at.
    pub fn bound(&self) -> SocketAddr {
        self.bound
    }

    /// The manifest the stol serves at `/.well-known/stol.json`.
    pub fn manifest(&self) -> &StolManifest {
        &self.manifest
    }

    /// The leaf for each name a state's command line may be, as the host
    /// was told.
    pub fn leaves(&self) -> &Leaves {
        &self.leaves
    }

    /// How many times the host has called `step` since the stol started.
    ///
    /// A stol with nothing arriving and no record due is not stepped, so
    /// this stands still while the stol is idle.
    pub fn steps(&self) -> u64 {
        (self.steps)()
    }

    /// Stop the stol and wait until it has stopped: no further step runs, and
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

/// Why a stol was not built, as the error a start replies with.
#[must_use]
pub fn refused(errors: &[ConstructionError]) -> std::io::Error {
    std::io::Error::other(shared::reasons(errors.iter().collect()))
}

/// The time now, in Unix milliseconds.
///
/// A clock set before 1970 reads as zero, and one past the range of `u64`
/// as its largest value.
fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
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

/// The host with the laptop's side of it: the one lock, the time to wake
/// at, and what carries out the commands and the events.
struct Hosted<R, S> {
    /// The host. One lock, so at any moment one `step` is writing
    /// (`STOL-writer`).
    host: Mutex<Host<R, S>>,
    /// The time the host last asked to be woken at, for the task that
    /// sleeps until it.
    wake: watch::Sender<Option<u64>>,
    /// The leaf for each name a state's command line may be.
    leaves: Leaves,
    /// Each state's command that is running, by its number, with what
    /// stops it: told when its record is deleted (`STOL-delete`).
    running: Mutex<HashMap<u64, Arc<Notify>>>,
    /// The folder `leaves/` is looked for in.
    folder: PathBuf,
    /// Told to stop when the stol is: a command still running is killed.
    stopped: watch::Receiver<()>,
    /// Where each event is delivered (decision 0025).
    events: Events,
    /// The image every command is run in; none runs each on the machine.
    image: Option<String>,
    /// The variables each container is handed, by name.
    variables: Vec<String>,
}

impl<R, S> Hosted<R, S>
where
    R: Record,
    S: Kept<R>,
{
    /// The host, under its lock. A poisoned lock is taken anyway: a step
    /// changes the store only through the store, which keeps itself whole.
    fn host(&self) -> MutexGuard<'_, Host<R, S>> {
        self.host.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The host asked to be woken at `at` when it is some.
    fn wake_at(&self, at: Option<u64>) {
        if let Some(at) = at {
            self.wake.send_replace(Some(at));
        }
    }

    /// Carry out what `host` has said since it was last asked: write each
    /// line to standard error, queue each event for its adapters, and run
    /// each command. Done under the host's lock, so events are queued in
    /// the order they were said; none of it waits.
    fn carry_out(self: &Arc<Self>, host: &mut Host<R, S>) {
        for line in host.log() {
            eprintln!("{line}");
        }
        for delivery in host.deliveries() {
            self.events.deliver(&delivery);
        }
        for started in host.commands() {
            self.run(started);
        }
        // After the commands, so one started and stopped in one turn is
        // stopped.
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        for number in host.stops() {
            if let Some(stop) = running.get(&number) {
                stop.notify_one();
            }
        }
    }

    /// The time to wake came: the host is woken, and asks for the next.
    fn alarm(self: &Arc<Self>) {
        let mut host = self.host();
        let next = host.alarm(unix_ms());
        self.wake.send_replace(next);
        self.carry_out(&mut host);
    }

    /// Hand the host how command `number` ended. One the store could not
    /// keep the host says again itself, at the wake it asks for.
    fn ended(self: &Arc<Self>, number: u64, ran: &Ran) {
        let mut host = self.host();
        let (_, wake) = host.command_ended(number, ran, unix_ms());
        self.wake_at(wake);
        self.carry_out(&mut host);
    }

    /// **`STOL-verb`** / **`STOL-exit`.** Run the command the host said to
    /// start, off to one side, with its record as JSON on its standard
    /// input, and hand back how it ended, by its number.
    ///
    /// A command whose number is running already starts nothing: a store
    /// that hands out a number twice runs its command once. A command still
    /// running when the stol stops, or when its record is deleted
    /// ([`Host::stops`](shared::Host::stops)), is killed, and the host is
    /// not told of it.
    fn run(self: &Arc<Self>, started: Started) {
        let number = started.number;
        let stop = Arc::new(Notify::new());
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if running.contains_key(&number) {
            return;
        }
        running.insert(number, Arc::clone(&stop));
        drop(running);
        let inside = self.image.is_some();
        let (line, limit) = command::found(&self.leaves, started.line, &self.folder, inside);
        let container = self
            .image
            .as_deref()
            .map(|image| command::Container::of(image, &self.variables, number));
        // A record read from JSON is written as JSON.
        let input = serde_json::to_vec(&started.record).unwrap_or_default();

        let hosted = Arc::clone(self);
        let mut stopped = self.stopped.clone();
        tokio::spawn(async move {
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
                // Its record was deleted: it is killed as when the stol
                // stops, and the host is not told of it.
                () = stop.notified() => None,
            };
            hosted
                .running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&number);
            let Some(ran) = ran else {
                return;
            };
            hosted.ended(number, &ran.ran());
        });
    }
}

impl<R, S> Fetch for Arc<Hosted<R, S>>
where
    R: Record,
    S: Kept<R>,
{
    fn reads_body(&self, request: &Request) -> bool {
        self.host().reads_body(request)
    }

    fn fetch(&self, request: &Request) -> Response {
        let mut host = self.host();
        let (response, wake) = host.fetch(request, unix_ms());
        self.wake_at(wake);
        self.carry_out(&mut host);
        response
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

/// Sleep until the time the host last asked to be woken at, then wake it;
/// and again, until `stopped` is told to stop.
///
/// With no time the task waits for the host to ask for one, and calls
/// nothing. A time asked for while the task sleeps changes what it sleeps
/// until.
fn spawn_waker<R, S>(hosted: Arc<Hosted<R, S>>, mut stopped: watch::Receiver<()>) -> JoinHandle<()>
where
    R: Record,
    S: Kept<R>,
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
                () = slept => hosted.alarm(),
                _ = wake.changed() => {}
                _ = stopped.changed() => break,
            }
        }
    })
}

/// Start the stol `parts` make on `listener`, which is already bound: keep
/// its records in `store`, and carry out the host over them as the module
/// says.
///
/// This is the one way a stol is started, whatever its weave. The
/// parts are a weave's, with whatever payloads its author gave them.
/// Where the stol runs is filled in here: the manifest's
/// `id` is the stol's name and the address, and its `endpoint` the address.
///
/// A store that already holds records is carried on with: what is due is
/// stepped at once.
///
/// # Errors
///
/// An [`std::io::Error`] when the listener has no address, when the parts do
/// not make a stol, each reason given, or when the store cannot be read.
pub fn start<R, S>(
    listener: TcpListener,
    parts: StolParts<R>,
    store: S,
    config: HostConfig,
) -> Result<RunningStol, std::io::Error>
where
    R: Record,
    S: Kept<R>,
{
    let bound = listener.local_addr()?;
    let base_url = base_url(&listener)?;
    let stol = shared::placed(parts, &base_url).map_err(std::io::Error::other)?;
    let adapters: Vec<_> = config
        .adapters
        .iter()
        .map(|adapter| adapter.written().clone())
        .collect();
    shared::heard(&stol, &adapters).map_err(std::io::Error::other)?;
    let manifest = stol.manifest().clone();
    store
        .next_wake()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let told = Told {
        weave: WeaveId {
            name: manifest.name.clone(),
            sha256: config
                .weave
                .as_deref()
                .map(|weave| sha256(weave.as_bytes())),
        },
        written: config.weave,
        token: config.token,
        adapters,
        log_keep: config.log_keep.unwrap_or(LOG_KEEP),
    };
    let mut host = Host::new(stol, store, told);
    let due = host.sooner(unix_ms());
    let (stop, _) = watch::channel(());
    let (events, mut tasks) = Events::start(config.adapters, &stop.subscribe());
    let hosted = Arc::new(Hosted {
        host: Mutex::new(host),
        wake: watch::Sender::new(due),
        leaves: config.leaves.clone(),
        running: Mutex::new(HashMap::new()),
        folder: config.folder.unwrap_or_default(),
        stopped: stop.subscribe(),
        events,
        image: config.image,
        variables: config.variables,
    });

    let app = http::router(Arc::new(Arc::clone(&hosted)));
    tasks.push(spawn_server(listener, app, stop.subscribe()));
    tasks.push(spawn_waker(Arc::clone(&hosted), stop.subscribe()));

    Ok(RunningStol {
        base_url: manifest.endpoint.clone(),
        bound,
        manifest,
        steps: Arc::new(move || hosted.host().steps()),
        leaves: config.leaves,
        stop,
        tasks,
    })
}

/// Bind `address` and [`start`] the stol `parts` make on it; port 0 picks a
/// free port, and the manifest carries the address actually bound.
///
/// # Errors
///
/// As [`start`], and when the address cannot be bound.
pub async fn start_at<R: Record, S: Kept<R>>(
    address: impl ToSocketAddrs,
    parts: StolParts<R>,
    store: S,
    config: HostConfig,
) -> std::io::Result<RunningStol> {
    start(TcpListener::bind(address).await?, parts, store, config)
}
