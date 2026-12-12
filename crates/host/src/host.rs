//! The host, written once: a stol's store, what it is told, and calls to
//! `step` (decision 0035, point 1).
//!
//! [`Host`] is every choice a host makes, with no input or output and no
//! clock: it is handed the time with everything it is handed. It is handed
//! a weave's stol and a store ([`Keep`]); it names no table, no state and no
//! record type (`STOL-host`). It chooses no transition and evaluates no
//! guard: every one of those is the engine's `step`. It names no SQL, no
//! process, no container and no Worker: a place to run carries out what it
//! says (decision 0035, point 2).
//!
//! The host calls `step` on three occasions, and has the engine try one
//! record's ways out on a fourth:
//!
//! - **A record arrives.** [`Host::fetch`] given a `POST /records` calls
//!   `step` with the record that is its body, at the time now, and replies
//!   with the step's result. A post whose `Idempotency-Key` was handed to
//!   `step` before is not handed again: it is replied to with the ID its
//!   record was held under, also when that record is gone
//!   (**`STOL-arrival`**, R16). The store keeps those IDs, each in one
//!   write with the step that held its record ([`Keep::one_write`]).
//! - **The time to wake comes.** [`Host::alarm`] calls `step` with
//!   nothing: that is a timer.
//! - **A state's command ends.** [`Host::command_ended`]: see below.
//! - **A record is patched** (decision 0044, **`STOL-patch`**).
//!   [`Host::fetch`] given a `PATCH /records/{id}` has the engine lay the
//!   body over the record held under that ID and try the ways out of its
//!   state again, with the record as it now is. A patch never names a
//!   state: the weave moves the record. A `DELETE /records/{id}` has the
//!   engine forget the record (**`STOL-delete`**). A patch is refused,
//!   409, while the command of the record's state is running; a delete is
//!   not: the record is gone at once, the place is told to stop the
//!   command ([`Host::stops`]), and its ending is shown to nothing.
//!
//! **`STOL-entry`.** The weave names its start, and what the host is
//! told says nothing of where a record is placed. **`STOL-start`.** A
//! record sent to no state is placed at the start (decision 0020, point 8).
//! No upstream is polled (decision 0019).
//!
//! **Waking.** After every request and every ending the host says when it
//! next needs waking, when that is sooner than the time it last said
//! ([`Host::sooner`]); after it is woken it says the time to wake it next,
//! or none ([`Host::alarm`]). A stol with no record due needs none, and is
//! idle until something arrives. Nothing but the store decides the time,
//! so a host started again over the same store says the right time on the
//! next request. A store that fails is tried again a second on
//! ([`RETRY_MS`]).
//!
//! **An ending the store could not keep** is not lost (decision 0035,
//! "Where the two hosts differ"; finding 130). The host remembers it, asks
//! to be woken a second on, and at that wake says it again, before its
//! step, until it is kept. So no place says an ending again itself: it
//! hands each ending in once. What the host remembers it remembers in
//! memory, and a host started again remembers none: a place that may stop
//! between the failure and the wake, as a Durable Object may be evicted,
//! loses such an ending unless something outside the host says it again
//! (finding 136).
//!
//! **A state's command** (`STOL-verb`, `STOL-exit`). A step also returns
//! the commands it started, each with its number: the host says each to
//! start, as the engine's [`Started`] ([`Host::commands`]), and the place
//! finds and runs it. How command N ended comes back to
//! [`Host::command_ended`] with the number and no record (R10), as a
//! [`Ran`], which calls `step` with no arrival and that ending. The host
//! never learns which record a command was for. What the place writes to
//! its log, the end of a command's standard error and a line for each
//! record that is gone, the host says ([`Host::log`]).
//!
//! **The events** (decision 0025, points 1 and 2). Each of the six events
//! ([`crate::event`]) is written as a CloudEvent, and for each the host
//! says which of the threading's adapters take its type
//! ([`Host::deliveries`]). The place hands each to its adapters off to one
//! side: an adapter that fails or is slow stops nothing, fails no request
//! and moves no record. No event is kept.

use std::collections::BTreeMap;

use serde::Serialize;
use serde::de::DeserializeOwned;
use stol_core::StolManifest;
use stol_engine::construct::{Stol, StolParts};
use stol_engine::step::{Ending, no_such_state};
use stol_engine::{Arrival, Ended, Engine, Held, Line, Outcome, Started, StepError, Stepped};

use crate::Keep;
use crate::event::{self, Event};
use crate::request::{Request, Response, Route, route};
use crate::serve::{self, Exit, Reply, STDERR_TAIL, SubmitError, WeaveId};
use crate::threading::{Adapter, CHALLENGE, RETRY_MS, Token, allows};

/// What a host is told when it starts, beside its stol and its store. All
/// of it is data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    /// The weave `GET /health` says the stol runs: its name, which is each
    /// event's `source`, and the SHA-256 of the weave as the host was
    /// handed it.
    pub weave: WeaveId,
    /// The weave as the host was handed it, its bytes as text: what `GET
    /// /weave` serves. None when it was handed a stol's parts alone.
    pub written: Option<String>,
    /// The token every request but `GET /health` must carry. None serves
    /// every request.
    pub token: Option<Token>,
    /// The threading's adapters, as it writes them: a [`Delivery`] names
    /// those that hear its event by their place in this list.
    pub adapters: Vec<Adapter>,
    /// How much of the end of one command's stderr is kept, in bytes, in
    /// the record's log and in the events: the threading's `log_keep`.
    pub log_keep: usize,
}

/// The stol `parts` make, served at `endpoint`: the manifest's `id` is the
/// stol's name and the address, and its `endpoint` the address.
///
/// # Errors
///
/// Every reason the parts do not make a stol, on one line ([`reasons`]).
pub fn placed<R>(mut parts: StolParts<R>, endpoint: &str) -> Result<Stol<R>, String> {
    parts.manifest.id = format!("{}::{endpoint}", parts.manifest.name);
    parts.manifest.endpoint = endpoint.to_string();
    Stol::new(parts).map_err(reasons)
}

/// **`STOL-hears`.** Whether `adapters` hear only what `stol` may tell
/// them: a name an adapter hears that no way out of its weave says stops
/// the host's start, as it would never be told it (decision 0046, point
/// 12). A threading is read only with each adapter hearing something.
///
/// # Errors
///
/// Each name heard that the weave never says, with its adapter, on one
/// line ([`reasons`]).
pub fn heard<R>(stol: &Stol<R>, adapters: &[Adapter]) -> Result<(), String> {
    let unheard = crate::threading::unheard(adapters, &stol.carry().said());
    if unheard.is_empty() {
        return Ok(());
    }
    Err(reasons(unheard))
}

/// Each reason a weave is not a stol, on one line.
#[must_use]
pub fn reasons<E: ToString>(errors: Vec<E>) -> String {
    let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
    reasons.join("; ")
}

/// The end of `stderr` a host writes to its log (R11): [`STDERR_TAIL`]
/// bytes at most, trimmed.
fn stderr_tail(stderr: &[u8]) -> String {
    let tail = stderr
        .get(stderr.len().saturating_sub(STDERR_TAIL)..)
        .unwrap_or_default();
    String::from_utf8_lossy(tail).trim().to_string()
}

/// How a state's command came to its end, as the place that ran it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// It exited with this status.
    Status(i32),
    /// It ran to its end and ended some other way, said in the place's
    /// words: killed by a signal, as `signal: 9 (SIGKILL)`.
    Otherwise(String),
    /// It was not waited for to its end, and this is why, in the place's
    /// words: it was still running at its limit, it was lost, or it was
    /// never started.
    Unwaited(String),
}

/// How a state's command ended, as plain things any place can say: how it
/// came to its end, what it printed, and whether it ran past its limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// How it came to its end.
    pub end: End,
    /// Its standard output, which `take` and `query` read; none when it
    /// was not waited for.
    pub stdout: Vec<u8>,
    /// Its standard error, whose end is kept and logged; none when it was
    /// not waited for.
    pub stderr: Vec<u8>,
    /// Whether its limit passed while it ran: the move after it and its
    /// event `ended` say `TimedOut`.
    pub timed_out: bool,
}

impl Ran {
    /// **`STOL-exit`.** How it ended, as a way out reads it
    /// ([`serve::exited`]).
    fn exited(&self) -> stol_core::Exited {
        match &self.end {
            End::Status(status) => serve::exited(Some(Exit::Status(*status))),
            End::Otherwise(words) => serve::exited(Some(Exit::Otherwise(words))),
            End::Unwaited(_) => serve::exited(None),
        }
    }

    /// **`STOL-host`.** What the host writes of the command to its log
    /// (R11): the end of what it wrote on stderr, [`STDERR_TAIL`] bytes at
    /// most, trimmed; or why it was not waited for. Empty when it ran and
    /// wrote nothing there.
    fn said(&self) -> String {
        match &self.end {
            End::Unwaited(why) => why.clone(),
            End::Status(_) | End::Otherwise(_) => stderr_tail(&self.stderr),
        }
    }

    /// What the record's log is told of this ending, and the event says the
    /// same: its exit, the kept end of its stderr, `keep` bytes at most,
    /// and whether it ran past its limit. One not waited for has no stderr.
    fn ending(&self, keep: usize) -> Ending {
        let none = Ending {
            timed_out: self.timed_out,
            ..Ending::default()
        };
        match &self.end {
            End::Status(status) => Ending {
                exit: Some(*status),
                ..none
            }
            .stderr(&self.stderr, keep),
            End::Otherwise(_) => none.stderr(&self.stderr, keep),
            End::Unwaited(_) => none,
        }
    }

    /// What is said of an ending with no exit status, in the place's own
    /// words; none for one that exited.
    fn message(&self) -> Option<String> {
        match &self.end {
            End::Status(_) => None,
            End::Otherwise(words) | End::Unwaited(words) => Some(words.clone()),
        }
    }
}

/// One event to hand to the threading's adapters that hear it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    /// The event.
    pub event: Event,
    /// The event as one CloudEvent, as JSON, with its ID, its source and
    /// its time: what each adapter is handed.
    pub body: String,
    /// The adapters that hear it, each by its place in [`Told::adapters`].
    pub to: Vec<usize>,
}

/// A command started, as its ending is said: the record's ID, its state,
/// the command line, and when it started.
#[derive(Debug, Clone)]
struct Running {
    id: String,
    from: String,
    line: Line,
    began: u64,
}

/// A stol, hosted: its engine over a store, and what the host has said and
/// not yet been asked for.
pub struct Host<R, S> {
    engine: Engine<R, S>,
    /// The time the host last said to wake it at, as far as it knows.
    armed: Option<u64>,
    /// The token every request but `GET /health` must carry, when there is
    /// one.
    token: Option<Token>,
    /// The weave `GET /health` says the stol runs.
    weave: WeaveId,
    /// The weave as the host was handed it, which `GET /weave` serves.
    written: Option<String>,
    /// The threading's adapters, as it writes them.
    adapters: Vec<Adapter>,
    /// How much of the end of one command's stderr is kept, in bytes.
    log_keep: usize,
    /// The state's commands to start that have not been asked for yet: one
    /// for each a step started.
    commands: Vec<Started>,
    /// The commands to stop that have not been asked for yet, each by its
    /// number: one for each record deleted while its command ran.
    stops: Vec<u64>,
    /// The lines for the log that have not been asked for yet.
    log: Vec<String>,
    /// The events to hand to adapters that have not been asked for yet.
    deliveries: Vec<Delivery>,
    /// The time the host first said an event, in Unix milliseconds, and
    /// how many it has said since: each event's ID.
    said: Option<(u64, u64)>,
    /// Each command started and not yet ended, by its number: what its
    /// ending is said with.
    running: BTreeMap<u64, Running>,
    /// Each ending the store could not keep, by its command's number, to
    /// say again at the next wake.
    owed: BTreeMap<u64, Ran>,
    /// The time to say the endings owed again at: a second after the last
    /// was not kept.
    again: Option<u64>,
    /// How many times the host has called `step`.
    steps: u64,
}

impl<R, S> Host<R, S>
where
    R: Serialize + DeserializeOwned,
    S: Keep<R>,
{
    /// The host for `stol`, keeping its records in `store`, as `told`
    /// says. A store that already holds records is carried on with.
    pub fn new(stol: Stol<R>, store: S, told: Told) -> Self {
        Self {
            engine: Engine::new(stol, store),
            armed: None,
            token: told.token,
            weave: told.weave,
            written: told.written,
            adapters: told.adapters,
            log_keep: told.log_keep,
            commands: Vec::new(),
            stops: Vec::new(),
            log: Vec::new(),
            deliveries: Vec::new(),
            said: None,
            running: BTreeMap::new(),
            owed: BTreeMap::new(),
            again: None,
            steps: 0,
        }
    }

    /// How many times the host has called `step`, a step that failed
    /// among them, and a patch, which tries one record's ways out. A post
    /// whose key was handed to `step` before is not stepped, and reading
    /// what is held is not stepping: a stol with
    /// nothing arriving and no record due is not stepped, so this stands
    /// still while the stol is idle.
    #[must_use]
    pub const fn steps(&self) -> u64 {
        self.steps
    }

    /// Whether the host reads the body of `request`, the head of a request
    /// with its body not yet read: only a post of JSON to `/records` or a
    /// patch of JSON to a record that carries the token, when there is
    /// one. A place reads the body of no
    /// other request, and hands it to [`fetch`](Self::fetch) as it is.
    #[must_use]
    pub fn reads_body(&self, request: &Request) -> bool {
        // Asked with a body that is any JSON, `route` says whether it
        // reads one.
        let asked = Request {
            body: b"{}".to_vec(),
            ..request.clone()
        };
        let read = matches!(
            route(&asked),
            Ok(Route::Submit { .. } | Route::Patch { .. })
        );
        self.allows(request) && read
    }

    /// **Decision 0025, point 9.** Whether `request` may be served: with a
    /// token, a request but `GET /health` must carry
    /// `Authorization: Bearer <token>`.
    fn allows(&self, request: &Request) -> bool {
        allows(
            self.token.as_ref(),
            &request.method,
            &request.path,
            request.authorization.as_deref(),
        )
    }

    /// The manifest the stol serves.
    pub fn manifest(&self) -> &StolManifest {
        self.engine.stol().manifest()
    }

    /// The store the stol's records are kept in.
    pub fn store(&self) -> &S {
        self.engine.store()
    }

    /// Reply to `request` at the time `now`, in Unix milliseconds.
    ///
    /// The second result is the time to wake the host at, when it needs
    /// waking sooner than the time it last said ([`Host::sooner`]).
    ///
    /// **Decision 0025, point 9.** With a token, a request but `GET /health`
    /// that does not carry `Authorization: Bearer <token>` is answered 401
    /// with `WWW-Authenticate: Bearer`, and nothing else is done.
    pub fn fetch(&mut self, request: &Request, now: u64) -> (Response, Option<u64>) {
        if !self.allows(request) {
            let mut refused = Response::empty(401, None);
            refused.challenge = Some(CHALLENGE.1);
            return (refused, None);
        }
        let response = match route(request) {
            Err(response) => response,
            Ok(Route::Manifest) => Reply::manifest(self.manifest()).into(),
            Ok(Route::Health) => Response::health(Reply::health(&self.weave)),
            Ok(Route::Weave) => Response::weave(self.written.as_deref()),
            Ok(Route::Records { state }) => self.records(state.as_deref()).into(),
            Ok(Route::Record { id }) => self.record(&id).into(),
            Ok(Route::Patch { id, body }) => self.patch(&id, body, now).into(),
            Ok(Route::Delete { id }) => match self.delete(&id, now) {
                Ok(()) => Response::empty(204, None),
                Err(refused) => refused.into(),
            },
            Ok(Route::Submit { body, key, state }) => {
                Reply::submitted(&self.submit(body, key.as_deref(), state.as_deref(), now)).into()
            }
        };

        (response, self.sooner(now))
    }

    /// **`STOL-http-held`.** `GET /records`: every record held, or those
    /// in `state`. A state the stol does not have is refused as a post
    /// sent to it is, 422 in the same words (`STOL-side-channel`): nothing
    /// arrived, so nothing is said `refused`.
    fn records(&self, state: Option<&str>) -> Reply {
        if let Some(named) = state
            && !self
                .engine
                .stol()
                .states()
                .iter()
                .any(|state| state == named)
        {
            return Reply::refused(422, &no_such_state(named));
        }
        // In the store's own words.
        Reply::held(serve::held(&self.engine, state).map_err(in_words))
    }

    /// `GET /records/{id}`: the record held under `id`, with its log.
    fn record(&self, id: &str) -> Reply {
        // In the store's own words, as for `GET /records`.
        Reply::record(id, serve::record(&self.engine, id).map_err(in_words))
    }

    /// The record held under `id`, to patch or to delete: or the reply
    /// that refuses it. One not held is refused as a `GET` of it is, 404.
    fn find(&self, id: &str) -> Result<Held<R>, Reply> {
        let held = self.engine.store().held_under(id);
        let held = held.map_err(|error| Reply::refused(500, &error.to_string()))?;
        held.ok_or_else(|| Reply::record::<String>(id, Ok(None)))
    }

    /// **`STOL-patch`.** `PATCH /records/{id}`: lay `body`, a JSON object,
    /// over the record held under `id` as a JSON Merge Patch (RFC 7396),
    /// and have the engine try the ways out of its state again at `now`,
    /// as one write ([`Keep::one_write`]). A patch names no state: a record
    /// reaches one only by a way out the weave writes, which a field the
    /// patch set may now open. The reply is the record as `GET
    /// /records/{id}` gives it after that.
    ///
    /// Refused, with nothing changed: a body that is not a JSON object,
    /// 400; a record not held, 404; one whose state's command is running,
    /// 409; a record that, patched, this stol cannot read, 400; a store
    /// that could not keep it, 500.
    fn patch(&mut self, id: &str, body: serde_json::Value, now: u64) -> Reply {
        let patch = match serve::patch(body) {
            Ok(patch) => patch,
            Err(shape) => return Reply::submitted(&Err(shape)),
        };
        let held = match self.find(id) {
            Ok(held) => held,
            Err(refused) => return refused,
        };
        // The command was handed the record as it was: what it does, it
        // does to that, and a `take` would lay it over the patch.
        if held.command.is_some() {
            let why = format!(
                "the command of {:?} is running for record {id:?}: it was handed the record as it was",
                held.state
            );
            return Reply::refused(409, &why);
        }
        self.steps += 1;
        let kept = S::one_write(&mut self.engine, None, |engine| {
            let patched = engine.patch(held, &patch, now);
            let patched = patched.map_err(|error| (500, error.to_string()))?;
            patched.map_err(|unreadable| (400, unreadable.to_string()))
        });
        let kept = kept.map_err(|error| (500, format!("record store: {error}")));
        match kept.and_then(std::convert::identity) {
            Ok(stepped) => self.stepped(stepped, now),
            Err((status, why)) => return Reply::refused(status, &why),
        }
        self.record(id)
    }

    /// **`STOL-delete`.** `DELETE /records/{id}`: the record held under
    /// `id` is no longer held, as one write ([`Keep::one_write`]). It is
    /// said gone, with the reason `Deleted`, and the post's
    /// `Idempotency-Key` still names the ID it was held under
    /// (`STOL-arrival`).
    ///
    /// A record whose state's command is running is deleted all the same,
    /// at once (the owner, 2026-12-12). The command is no record's any
    /// longer: the host says to stop it ([`Host::stops`]), and its ending,
    /// when a place says it, is shown to nothing, moves nothing, is no
    /// failure and is not said `ended`.
    ///
    /// # Errors
    ///
    /// The reply that refuses it, with nothing changed: a record not held,
    /// 404; a store that could not let it go, 500.
    fn delete(&mut self, id: &str, now: u64) -> Result<(), Reply> {
        let held = self.find(id)?;
        let kept = S::one_write(&mut self.engine, None, |engine| engine.delete(&held));
        let kept = kept.map_err(|error| format!("record store: {error}"));
        let stepped = kept.and_then(|stepped| stepped.map_err(|error| error.to_string()));
        self.stepped(stepped.map_err(|why| Reply::refused(500, &why))?, now);
        if let Some(number) = held.command {
            self.running.remove(&number);
            self.owed.remove(&number);
            self.stops.push(number);
        }
        Ok(())
    }

    /// `POST /records`: read the body as the record and the
    /// `Idempotency-Key` as the post's own ID, call `step` with the record
    /// at `now`, sent to `state` when the sender named one, and say
    /// the ID the store handed out for it, or why it was refused.
    ///
    /// **`STOL-arrival`.** A post whose `Idempotency-Key` was handed to
    /// `step` before is not handed again: the reply is the ID its record was
    /// held under, whether or not that record is held still. The key is kept
    /// with the step's saves, once the record is held; a post that was
    /// refused may be sent again. A post with no key is always new. The
    /// step's saves and the key are one write: when either cannot be
    /// written, neither is kept, and the same post sent again is stepped
    /// again, as the first time.
    ///
    /// A post refused is a step too: a record it refused is not held, and
    /// what else the step did, the records that were due moved, is kept and
    /// said, as for any other step (finding 126). A post refused whose step
    /// the store could not keep is refused all the same: its event
    /// `refused` is said, and the reply is the store's error.
    fn submit(
        &mut self,
        body: serde_json::Value,
        key: Option<&str>,
        state: Option<&str>,
        now: u64,
    ) -> Result<String, SubmitError> {
        let record = serve::posted(body)?;
        let key = serve::idempotency_key(key)?;
        // What a weave names of the record, as it was posted: what its
        // `posted` or `refused` carries (decision 0039, points 4 and 11).
        let carried = self.engine.stol().carry().carried(&record, &[]);
        let local = |error: S::Error| SubmitError::Local {
            message: format!("record store: {error}"),
        };
        if let Some(key) = &key
            && let Some(held) = self.engine.store().sent(key).map_err(local)?
        {
            return Ok(held);
        }
        let arrival = match state {
            Some(state) => Arrival::sent(record, state),
            None => Arrival::handed(record),
        };
        let start = self.engine.stol().start().to_string();
        let placed = state.unwrap_or(&start).to_string();
        // A record refused has no ID: it is called by the post's
        // `Idempotency-Key`, or by nothing.
        let sender = key.as_deref().unwrap_or_default().to_string();
        let mut refusal = None;
        self.steps += 1;
        let kept = S::one_write(&mut self.engine, key.as_deref(), |engine| {
            let stepped = engine.step(&[arrival], &[], now);
            if let Ok(stepped) = &stepped {
                refusal = refused(stepped.outcomes.first());
            }
            stepped
        });
        let stepped = match kept {
            Ok(Ok(stepped)) => Ok(stepped),
            Ok(Err(error)) => Err(SubmitError::Local {
                message: error.to_string(),
            }),
            Err(error) => Err(local(error)),
        };
        let stepped = match stepped {
            Ok(stepped) => stepped,
            Err(error) => {
                // The post is refused whether or not its step was kept
                // (decision 0035, "Where the two hosts differ").
                if let Some(reason) = refusal {
                    let refused = Event::refused(&sender, &reason).carrying(carried);
                    self.say(&refused, now);
                }
                return Err(error);
            }
        };
        let outcome = stepped.outcomes.first().cloned();
        let event = match (&outcome, refusal) {
            (Some(Outcome::Accepted(held)), _) => Some(Event::posted(held, &placed)),
            (_, Some(reason)) => Some(Event::refused(&sender, &reason)),
            _ => None,
        };
        if let Some(event) = event {
            self.say(&event.carrying(carried), now);
        }
        // Nothing the step started is started until what it wrote is kept.
        self.stepped(stepped, now);
        serve::verdict(Ok::<_, String>(outcome))
    }

    /// **`STOL-exit`.** Call `step` at the time `now` with no arrival and
    /// how command `number` ended (R10), as one write
    /// ([`Keep::one_write`]), and write the end of its standard error, or
    /// why it has no exit, to the log with its number (R11).
    ///
    /// The first result is whether `step` was told: an ending for a number
    /// no record holds, one said a second time among them, is shown to
    /// nothing (R4). Its error says why the store could not keep it:
    /// nothing the step wrote is kept, and the host says the ending again
    /// itself at its next wake, a second on, until it is kept; the place
    /// need not. The second is the time to wake the host at, as for
    /// [`fetch`](Self::fetch): a second on, when the ending is owed.
    pub fn command_ended(
        &mut self,
        number: u64,
        ran: &Ran,
        now: u64,
    ) -> (Result<(), String>, Option<u64>) {
        let kept = self.ended(number, ran, now);
        if let Err(why) = &kept {
            self.owe(number, ran, why, now);
        }
        (kept, self.sooner(now))
    }

    /// Remember the ending of command `number`, which the store could not
    /// keep for `why`, to say again a second after `now`.
    fn owe(&mut self, number: u64, ran: &Ran, why: &str, now: u64) {
        self.log.push(format!(
            "stol: command {number}: its ending was not kept, and is said again: {why}"
        ));
        self.owed.insert(number, ran.clone());
        self.again = Some(now.saturating_add(RETRY_MS));
    }

    /// Say again each ending owed whose time has come, at `now`: one the
    /// store could not keep again is owed again.
    fn say_again(&mut self, now: u64) {
        if self.again.is_none_or(|at| at > now) {
            return;
        }
        self.again = None;
        for (number, ran) in std::mem::take(&mut self.owed) {
            if let Err(why) = self.ended(number, &ran, now) {
                self.owe(number, &ran, &why, now);
            }
        }
    }

    /// [`command_ended`](Self::command_ended), with no time to wake.
    fn ended(&mut self, number: u64, ran: &Ran, now: u64) -> Result<(), String> {
        let said = ran.said();
        if !said.is_empty() {
            self.log.push(format!("stol: command {number}: {said}"));
        }
        let ending = ran.ending(self.log_keep);
        let told = self.running.get(&number).map(|running| {
            let took = now.saturating_sub(running.began);
            Event::ending(
                &running.id,
                &running.from,
                &running.line,
                took,
                &ending,
                ran.message(),
            )
        });
        let ended = Ended {
            number,
            exited: ran.exited(),
            printed: ran.stdout.clone(),
            ending,
        };
        self.steps += 1;
        let stepped = match S::one_write(&mut self.engine, None, |engine| {
            engine.step(&[], &[ended], now)
        }) {
            Ok(Ok(stepped)) => stepped,
            Ok(Err(error)) => return Err(error.to_string()),
            Err(error) => return Err(format!("record store: {error}")),
        };
        // Said once `step` has taken it: an ending the store could not keep
        // is said again, and told then. One said again by the place as well
        // is owed no longer.
        self.running.remove(&number);
        self.owed.remove(&number);
        // It carries the named fields of the record as the step left it.
        if let Some(told) = told {
            let record = stepped
                .shown
                .iter()
                .find(|shown| shown.number == number)
                .map(|shown| shown.record.clone())
                .unwrap_or_default();
            self.say(&told.carrying(record), now);
        }
        self.stepped(stepped, now);
        Ok(())
    }

    /// The time to wake the host at, when it needs waking sooner than the
    /// time it last said; none otherwise, and the time it last said stands.
    pub fn sooner(&mut self, now: u64) -> Option<u64> {
        // A time that has come is waking the host or has woken it: it is
        // not one to wait for.
        let armed = self.armed.filter(|at| *at > now);
        let wanted = self
            .wanted(now)
            .filter(|at| armed.is_none_or(|armed| *at < armed));
        if wanted.is_some() {
            self.armed = wanted;
        }
        wanted
    }

    /// The time to wake came: say again each ending owed whose time has
    /// come ([`command_ended`](Self::command_ended)), then call `step` at
    /// the time `now` with nothing, as one write ([`Keep::one_write`]), and
    /// return when to wake the host next, or none: the stol is idle. When
    /// the store failed, nothing the step wrote is kept, and the host is
    /// woken a second on.
    pub fn alarm(&mut self, now: u64) -> Option<u64> {
        self.say_again(now);
        self.steps += 1;
        let stepped = S::one_write(&mut self.engine, None, |engine| engine.step(&[], &[], now));
        let wanted = match stepped {
            Ok(Ok(stepped)) => {
                self.stepped(stepped, now);
                self.wanted(now)
            }
            Ok(Err(_)) | Err(_) => {
                let retry = now.saturating_add(RETRY_MS);
                Some(self.again.map_or(retry, |again| again.min(retry)))
            }
        };
        self.armed = wanted;
        wanted
    }

    /// **`STOL-verb`.** The state's commands to start now: one for each a
    /// step has started since this was last asked, as the engine gives it.
    /// The place finds each in the threading's leaves (R8) and runs it.
    pub fn commands(&mut self) -> Vec<Started> {
        std::mem::take(&mut self.commands)
    }

    /// **`STOL-delete`.** The commands to stop now, each by its number: one
    /// for each record deleted while its state's command ran, since this
    /// was last asked. A place that can end a running command ends it, and
    /// need say no ending; one that cannot lets it run, and the ending it
    /// says is shown to nothing.
    pub fn stops(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.stops)
    }

    /// The lines for the place's log since this was last asked: the end of
    /// a state's command's standard error, with its number (R11), and one
    /// for each record that is gone, with the state it left (`STOL-gone`).
    /// Nothing of either is kept.
    pub fn log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// The events to hand to adapters since this was last asked: one
    /// [`Delivery`] for each event that an adapter hears, in the order the
    /// events were said.
    pub fn deliveries(&mut self) -> Vec<Delivery> {
        std::mem::take(&mut self.deliveries)
    }

    /// Say `event`, at the time `now`, to each adapter that hears it.
    ///
    /// Its ID is the time this host first said an event and how many it
    /// has said since, `<ms>-<n>`: unique to the stol, as a host started
    /// again first says one later. Its `source` is the stol's name.
    fn say(&mut self, event: &Event, now: u64) {
        let to: Vec<usize> = self
            .adapters
            .iter()
            .enumerate()
            .filter(|(_, adapter)| adapter.hears(event))
            .map(|(index, _)| index)
            .collect();
        if to.is_empty() {
            return;
        }
        let (first, count) = self.said.get_or_insert((now, 0));
        let id = format!("{first}-{count}");
        *count += 1;
        let body = event.to_json(&self.weave.name, &id, now);
        self.deliveries.push(Delivery {
            event: event.clone(),
            body,
            to,
        });
    }

    /// What a step did: each command it started, to start, and a line for
    /// the log for each record that is gone (`STOL-gone`).
    ///
    /// The events the step makes ([`Event::stepped`]) are said at the time
    /// `now`, in their order.
    fn stepped(&mut self, stepped: Stepped, now: u64) {
        for event in Event::stepped(&stepped, self.engine.stol().carry()) {
            self.say(&event, now);
        }
        for started in stepped.started {
            // The record is in the state whose command this is.
            let running = Running {
                id: started.id.clone(),
                from: started.state.clone(),
                line: started.line.clone(),
                began: now,
            };
            self.running.insert(started.number, running);
            self.commands.push(started);
        }
        for gone in &stepped.gone {
            self.log.push(event::gone_line(gone));
        }
    }

    /// When the host next needs waking, as the store stands: the earliest
    /// wake time among the records, or the time to say the endings owed
    /// again, whichever is sooner. A store that cannot be read is asked
    /// again in a second.
    fn wanted(&self, now: u64) -> Option<u64> {
        let due = match self.engine.store().next_wake() {
            Ok(wake) => wake,
            Err(_) => Some(now.saturating_add(RETRY_MS)),
        };
        match (due, self.again) {
            (Some(due), Some(again)) => Some(due.min(again)),
            (due, again) => due.or(again),
        }
    }
}

/// Why the post whose step's first `outcome` this is was refused, when it
/// was: the gate's words, or why its record cannot be read.
fn refused(outcome: Option<&Outcome>) -> Option<String> {
    match outcome? {
        Outcome::Accepted(_) => None,
        Outcome::Refused { reason } => Some(reason.clone()),
        Outcome::Unreadable(unreadable) => Some(unreadable.to_string()),
    }
}

/// A step's error in the store's own words.
fn in_words<E: std::fmt::Display>(error: StepError<E>) -> String {
    match error {
        StepError::Store(error) => error.to_string(),
        StepError::Unwritable(unwritable) => unwritable.to_string(),
    }
}
