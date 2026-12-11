//! The host: a loom's store, what it is told, and calls to `step`.
//!
//! [`Host`] is everything the Worker does for a loom that is not a Worker
//! type. It is handed a weave, as data, and a database; it names no
//! table, no state and no record type (`STOE-host`). It chooses no
//! transition and evaluates no guard: every one of those is the engine's
//! `step`. A record is the JSON that arrived.
//!
//! The host calls `step` on three occasions and no other:
//!
//! - **A record arrives.** [`Host::fetch`] given a `POST /records` calls
//!   `step` with the record that is its body, at the time now, and replies
//!   with the step's result, as the native host does. A post whose
//!   `Idempotency-Key` was handed to `step` before is not handed again: it
//!   is replied to with the
//!   ID its record was held under, also when that record is gone
//!   (**`STOE-arrival`**, R16). The store keeps those IDs in a table of
//!   their own.
//! - **The alarm fires.** [`Host::alarm`] calls `step` with nothing: that
//!   is a timer.
//! - **A state's command ends.** [`Host::finished`]: see below.
//!
//! **`STOE-entry`.** The weave names its start, and what the host is
//! told says nothing of where a record is placed. **`STOE-start`.** A
//! record sent to no state is placed at the start, as on the native host
//! (decision 0020, point 8). No upstream is polled (decision 0019).
//!
//! **The alarm.** A Durable Object has one alarm. After every request and
//! every alarm the host says when it next needs one: the wake time the step
//! replied. A loom with no record due needs none, and is idle until
//! something arrives. Nothing but the store
//! decides the wake time, so a host that was stopped at any moment sets the
//! right alarm on the next request.
//!
//! **A state's command** (`STOE-verb`, `STOE-exit`). A step also returns
//! the commands it started, each with its number. The host says which to
//! start ([`Host::commands`]), each found in the threading's leaves
//! (R8), and the Worker tells a container object for each, named by the
//! number. How command N ended comes back to [`Host::finished`] with the
//! number and no record (R10), which calls `step` with no arrival and that
//! ending. The host never learns which record a command was for. What the
//! Worker writes to its log, the end of a command's standard error and a
//! line for each record that is gone, the host says ([`Host::log`]).
//!
//! **The events** (decision 0025, points 1 and 2). A threading's
//! `adapters` are read when the host starts. A Worker has no shell, so it
//! takes only an address: an adapter that names a `command` stops the
//! start, in words. Each of the six events ([`stoe_engine::event`]) is
//! written as a CloudEvent, as on the laptop, and for every address that
//! takes its type the host says one [`Post`] ([`Host::posts`]). The Worker
//! posts each off to one side: a post that fails or is slow stops nothing,
//! fails no request and moves no record, and is one line in its log. No
//! event is kept.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde_json::Value;
use stoe_core::LoomManifest;
use stoe_engine::construct::Loom;
use stoe_engine::define::Weave;
use stoe_engine::event::{CONTENT_TYPE, Event, LOG_KEEP};
use stoe_engine::host::{
    Adapter, AdapterTo, CHALLENGE, RETRY_MS, Threading, Token, UrlValue, allows,
};
use stoe_engine::serve::{self, Reply, SubmitError, WeaveId};
use stoe_engine::step::Ending;
use stoe_engine::{Arrival, Ended, Engine, Line, Outcome, StepError, Stepped, Store};

use crate::http::{Request, Response, Route, route};
use crate::leaf::{self, CommandStart, Finished, Leaves};
use crate::sql::Sql;
use crate::store::SqlStore;

/// What a host is told when it starts. All of it is data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The loom's weave, as its JSON document.
    pub weave: String,
    /// The loom's name, which its manifest carries. A weave has no
    /// name (decision 0020): [`Config::read`] names the loom after its
    /// endpoint ([`name_of`]).
    pub name: String,
    /// The address the loom is reached at, with no trailing slash.
    pub endpoint: String,
    /// The leaf for each name a state's command line may be: the command
    /// it names, and its limit.
    pub leaves: Leaves,
    /// The token every request but `GET /health` must carry: the Worker's
    /// secret `STOE_TOKEN`. None serves every request.
    pub token: Option<Token>,
    /// The addresses each event is posted to: the threading's `adapters`,
    /// each header's value read.
    pub adapters: Vec<Address>,
    /// How much of the end of one command's stderr is kept, in bytes, in
    /// the record's log and in the events: the threading's `log_keep`,
    /// [`LOG_KEEP`] when it says none.
    pub log_keep: usize,
}

impl Config {
    /// The weave a Worker is handed: its variable `WEAVE`, as `weave`
    /// gives it. `definition` is its variable `DEFINITION`, the name it
    /// had before item 23.23e: set with no `WEAVE`, it is refused in words
    /// that say what to set, not taken.
    ///
    /// # Errors
    ///
    /// No `WEAVE`: why, naming the variable to set.
    pub fn weave_of(weave: Option<String>, definition: Option<String>) -> Result<String, String> {
        match (weave, definition) {
            (Some(weave), _) => Ok(weave),
            (None, Some(_)) => {
                Err("DEFINITION is not read: the weave is the variable WEAVE".to_string())
            }
            (None, None) => Err("WEAVE: not set".to_string()),
        }
    }

    /// What a Worker's variables say.
    ///
    /// `weave` is the loom's weave, as its JSON document: the
    /// Worker knows no weave by name, and is handed the one it serves
    /// as data. It is read when the host starts ([`Host::start`]).
    /// `endpoint` is the address the Worker is reached at. A posted record
    /// is placed at the start, or in the state its sender names. The loom
    /// is named after `endpoint` ([`name_of`]).
    #[must_use]
    pub fn read(weave: &str, endpoint: &str) -> Self {
        Self {
            weave: weave.to_string(),
            name: name_of(endpoint),
            endpoint: endpoint.trim().trim_end_matches('/').to_string(),
            leaves: Leaves::default(),
            token: None,
            adapters: Vec::new(),
            log_keep: LOG_KEEP,
        }
    }

    /// What a threading says, for a Worker reached at `endpoint` that
    /// serves `weave`, the loom's weave as its JSON document: the
    /// same threading a native host is started with (`--host`), and
    /// every key of it.
    ///
    /// ```json
    /// {
    ///   "leaves": {
    ///     "work": { "command": "scripts/work", "limit": "10m" }
    ///   }
    /// }
    /// ```
    ///
    /// `weave`, `port`, `listen`, `data` and `token` are read and not used:
    /// a Worker's token is its secret `STOE_TOKEN`, and a Worker
    /// is handed its weave as data, is reached at its own address, and
    /// keeps its records in its object's storage. A state's command is run in a container
    /// ([`crate::leaf`]). A key the document does not know is an error, as
    /// it is on the native host.
    ///
    /// # Errors
    ///
    /// What is wrong with the document; and a header that names a
    /// variable, as none is read here ([`Config::document_in`] reads them).
    pub fn document(json: &str, weave: &str, endpoint: &str) -> Result<Self, String> {
        Self::document_in(json, weave, endpoint, |_| None)
    }

    /// [`Config::document`], with each adapter's header that names a
    /// variable, `{ "env": "NAME" }`, read by `lookup`: on a Worker, its
    /// secret or variable of that name.
    ///
    /// # Errors
    ///
    /// What is wrong with the document; an adapter that names a command,
    /// which a Worker cannot run; a header whose variable `lookup` finds no
    /// value in.
    pub fn document_in(
        json: &str,
        weave: &str,
        endpoint: &str,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let document = Threading::from_json(json).map_err(|error| format!("HOST: {error}"))?;
        let mut config = Self::read(weave, endpoint);
        config.log_keep = document.log_keep();
        config.leaves = document
            .leaves
            .into_iter()
            .map(|(effect, written)| (effect, written.leaf()))
            .collect();
        config.adapters = document
            .adapters
            .into_iter()
            .map(|written| Address::settle(written, &lookup))
            .collect::<Result<_, _>>()
            .map_err(|error| format!("HOST: {error}"))?;
        Ok(config)
    }
}

/// The name of the loom a Worker reached at `endpoint` serves: the first
/// label of the endpoint's host. A Worker reached at workers.dev is reached
/// at the name its configuration gives it, so the Worker configured as
/// `stoe-dev` and reached at `https://stoe-dev.example.workers.dev` serves
/// the loom `stoe-dev`.
#[must_use]
pub fn name_of(endpoint: &str) -> String {
    let endpoint = endpoint.trim();
    let host = endpoint
        .split_once("://")
        .map_or(endpoint, |(_, host)| host);
    host.split(['.', ':', '/'])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// What the host wants of the object's alarm after an alarm has fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alarm {
    /// Set it to this time, in Unix milliseconds.
    At(u64),
    /// Leave none set: the loom is idle.
    None,
}

/// A loom, hosted: its engine over a store in SQLite.
pub struct Host<Q: Sql> {
    engine: Engine<Value, SqlStore<Q, Value>>,
    /// The database the store is kept in: a post's step and its `sent` row
    /// are one transaction of it.
    sql: Q,
    /// The time the alarm was last set to, as far as this host knows.
    armed: Option<u64>,
    /// The leaves the threading gives, as it gives them: where a
    /// state's command is looked for (R8).
    lines: Leaves,
    /// The token every request but `GET /health` must carry, when there is
    /// one.
    token: Option<Token>,
    /// The weave `GET /health` says the loom runs: its name, and the
    /// SHA-256 of the weave as the host was handed it.
    weave: WeaveId,
    /// The state's commands to start that have not been asked for yet: one
    /// for each a step started.
    commands: Vec<CommandStart>,
    /// The lines for the Worker's log that have not been asked for yet.
    log: Vec<String>,
    /// Where each event is posted.
    addresses: Vec<Address>,
    /// The events to post that have not been asked for yet.
    posts: Vec<Post>,
    /// The time the host first said an event, in Unix milliseconds, and
    /// how many it has said since: each event's ID.
    said: Option<(u64, u64)>,
    /// Each command started and not yet ended, by its number: what its
    /// ending is said with.
    running: BTreeMap<u64, Running>,
    /// How much of the end of one command's stderr is kept, in bytes.
    log_keep: usize,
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

impl<Q: Sql> Host<Q> {
    /// The host for the loom `config` describes, keeping its records in
    /// `sql`.
    ///
    /// The manifest's `id` is the loom's name and the address, and its
    /// `endpoint` the address.
    ///
    /// A database that already holds records is carried on with.
    ///
    /// # Errors
    ///
    /// Every reason the host cannot start: the weave is not one, it
    /// does not make a loom, or the store's tables could not be made.
    pub fn start(config: &Config, sql: Q) -> Result<Self, String> {
        let weave = Weave::from_json(&config.weave).map_err(|error| format!("weave: {error}"))?;
        let mut parts = weave
            .parts::<Value, ()>(&config.name)
            .map_err(join_reasons)?;
        parts.manifest.id = format!("{}::{}", parts.manifest.name, config.endpoint);
        parts.manifest.endpoint.clone_from(&config.endpoint);
        let loom = Loom::new(parts).map_err(join_reasons)?;
        let store =
            SqlStore::open(sql.clone()).map_err(|error| format!("record store: {error}"))?;
        Ok(Self {
            engine: Engine::new(loom, store),
            sql,
            armed: None,
            lines: config.leaves.clone(),
            token: config.token.clone(),
            weave: WeaveId::of(&config.name, config.weave.as_bytes()),
            commands: Vec::new(),
            log: Vec::new(),
            addresses: config.adapters.clone(),
            log_keep: config.log_keep,
            posts: Vec::new(),
            said: None,
            running: BTreeMap::new(),
        })
    }

    /// The manifest the loom serves.
    pub fn manifest(&self) -> &LoomManifest {
        self.engine.loom().manifest()
    }

    /// The store the loom's records are kept in.
    pub fn store(&self) -> &SqlStore<Q, Value> {
        self.engine.store()
    }

    /// Reply to `request` at the time `now`, in Unix milliseconds.
    ///
    /// The second result is the time to set the object's alarm to, when it
    /// needs setting: the host needs one sooner than the one it last set.
    /// Otherwise the alarm is left as it is.
    ///
    /// **Decision 0025, point 9.** With a token, a request but `GET /health`
    /// that does not carry `Authorization: Bearer <token>` is answered 401
    /// with `WWW-Authenticate: Bearer`, and nothing else is done.
    pub fn fetch(&mut self, request: &Request, now: u64) -> (Response, Option<u64>) {
        let authorization = request.authorization.as_deref();
        if !allows(
            self.token.as_ref(),
            &request.method,
            &request.path,
            authorization,
        ) {
            let mut refused = Response::empty(401, None);
            refused.challenge = Some(CHALLENGE.1);
            return (refused, None);
        }
        let response = match route(request) {
            Err(response) => response,
            Ok(Route::Manifest) => Reply::manifest(self.manifest()).into(),
            Ok(Route::Health) => Response::health(Reply::health(&self.weave)),
            Ok(Route::Held) => {
                // In the store's own words.
                let held = serve::held(&self.engine).map_err(|error| match error {
                    StepError::Store(error) => error.to_string(),
                    StepError::Unwritable(unwritable) => unwritable.to_string(),
                });
                Reply::held(held).into()
            }
            Ok(Route::Record { id }) => {
                // In the store's own words, as for `GET /held`.
                let record = serve::record(&self.engine, &id).map_err(|error| match error {
                    StepError::Store(error) => error.to_string(),
                    StepError::Unwritable(unwritable) => unwritable.to_string(),
                });
                Reply::record(&id, record).into()
            }
            Ok(Route::Submit { body, key, state }) => {
                Reply::submitted(&self.submit(body, key.as_deref(), state.as_deref(), now)).into()
            }
        };

        (response, self.sooner(now))
    }

    /// `POST /records`: read the body as the record and the
    /// `Idempotency-Key` as the post's own ID, call `step` with the record
    /// at `now`, sent to `state` when the sender named one, and say
    /// the ID the store handed out for it, or why it was refused.
    ///
    /// **`STOE-arrival`.** A post whose `Idempotency-Key` was handed to
    /// `step` before is not handed again: the reply is the ID its record was
    /// held under, whether or not that record is held still. The key is kept
    /// with the step's saves, once the record is held; a post that was
    /// refused may be sent again. A post with no key is always new. The
    /// step's saves and the key are one transaction: when either cannot be
    /// written, neither is kept, and the same post sent again is stepped
    /// again, as the first time.
    fn submit(
        &mut self,
        body: Value,
        key: Option<&str>,
        state: Option<&str>,
        now: u64,
    ) -> Result<String, SubmitError> {
        let record = serve::posted(body)?;
        let key = serve::idempotency_key(key)?;
        let local = |error: crate::store::SqlStoreError<Q::Error>| SubmitError::Local {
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
        let start = self.engine.loom().start().to_string();
        let placed = state.unwrap_or(&start).to_string();
        let engine = &mut self.engine;
        let mut refused = None;
        let kept = self.sql.transaction(|| {
            let (outcome, stepped) = match engine.step(&[arrival], &[], now) {
                Ok(mut stepped) => (Ok(stepped.outcomes.pop()), Some(stepped)),
                Err(error) => (Err(error), None),
            };
            refused = match &outcome {
                Ok(Some(Outcome::Refused { reason })) => Some(reason.clone()),
                Ok(Some(Outcome::Unreadable(unreadable))) => Some(unreadable.to_string()),
                _ => None,
            };
            let held = serve::verdict(outcome)?;
            if let Some(key) = &key {
                engine.store_mut().keep_sent(key, &held).map_err(local)?;
            }
            Ok((held, stepped))
        });
        let kept = kept
            .map_err(|error| SubmitError::Local {
                message: format!("record store: {error}"),
            })
            .flatten();
        if let Some(reason) = refused {
            // A record refused has no ID: it is called by the post's
            // `Idempotency-Key`, or by nothing, as on the laptop.
            let subject = key.as_deref().unwrap_or_default();
            self.say(&Event::refused(subject, &reason), now);
        }
        let (held, stepped) = kept?;
        self.say(&Event::posted(&held, &placed), now);
        // Nothing the step started is started until what it wrote is kept.
        if let Some(stepped) = stepped {
            self.stepped(stepped, now);
        }
        Ok(held)
    }

    /// A container object says how its command ended: `body` is a
    /// [`Finished`], as JSON. Call `step` at the time `now` with no arrival
    /// and how command N ended; and reply as [`fetch`](Self::fetch) does: a
    /// response for the container object, and the time to set the alarm to
    /// when it needs setting.
    ///
    /// The response is 204 when `step` was told: an ending for a number no
    /// record holds, one said a second time among them, is shown to nothing
    /// (R4). It is 422, with the reason, for a body that is not a
    /// [`Finished`]; and 503 when the store could not keep it, which is the
    /// one case worth saying again.
    pub fn finished(&mut self, body: &[u8], now: u64) -> (Response, Option<u64>) {
        match serde_json::from_slice(body) {
            Ok(finished) => self.ended(finished, now),
            Err(error) => {
                let reason = format!("not how a command ended: {error}");
                (Response::text(422, reason), self.sooner(now))
            }
        }
    }

    /// [`finished`](Self::finished), with the ending already read: the
    /// Worker says it itself for a command it could not have started.
    pub fn ended(&mut self, finished: Finished, now: u64) -> (Response, Option<u64>) {
        let taken = self.command_ended(finished.number, finished.ended, now);
        let response = match taken {
            Ok(()) => Response::empty(204, None),
            Err((status, reason)) => Response::text(status, reason),
        };
        (response, self.sooner(now))
    }

    /// **`STOE-exit`.** Call `step` with no arrival and how command
    /// `number` ended (R10), and write the end of its standard error, or
    /// why it has no exit, to the log with its number (R11). The error is
    /// the status to reply with, and why: the store could not keep it.
    fn command_ended(
        &mut self,
        number: u64,
        ended: leaf::Ended,
        now: u64,
    ) -> Result<(), (u16, String)> {
        let said = ended.said();
        if !said.is_empty() {
            self.log.push(format!("loom: command {number}: {said}"));
        }
        // What the record's log is told of this ending, and the event says
        // the same: its exit, the kept end of its stderr, and whether it
        // ran past its limit. One with no exit has no stderr either.
        let none = Ending {
            timed_out: matches!(ended, leaf::Ended::Limit),
            ..Ending::default()
        };
        let kept = match &ended {
            leaf::Ended::Ran { status, stderr, .. } => Ending {
                exit: Some(*status),
                ..none
            }
            .stderr(stderr.as_bytes(), self.log_keep),
            leaf::Ended::Limit | leaf::Ended::Lost(_) | leaf::Ended::NotStarted(_) => none,
        };
        let told = self
            .running
            .get(&number)
            .map(|running| ending(running, &ended, &kept, now));
        let ended = Ended {
            number,
            exited: ended.exited(),
            printed: ended.printed(),
            ending: kept,
        };
        let stepped = self
            .engine
            .step(&[], &[ended], now)
            .map_err(|error| (503, error.to_string()))?;
        // Said once `step` has taken it: an ending the store could not keep
        // is said again by its container object, and told then.
        self.running.remove(&number);
        if let Some(told) = told {
            self.say(&told, now);
        }
        self.stepped(stepped, now);
        Ok(())
    }

    /// The time to set the object's alarm to, when it needs setting: the
    /// host needs one sooner than the one it last set.
    fn sooner(&mut self, now: u64) -> Option<u64> {
        // An alarm whose time has come is firing or has fired: it is not
        // one to wait for.
        let armed = self.armed.filter(|at| *at > now);
        let wanted = self
            .wanted(now)
            .filter(|at| armed.is_none_or(|armed| *at < armed));
        if wanted.is_some() {
            self.armed = wanted;
        }
        wanted
    }

    /// The alarm fired: call `step` at the time `now` with nothing, and
    /// return what the alarm is set to next. When the store failed, the
    /// alarm is set a second on.
    pub fn alarm(&mut self, now: u64) -> Alarm {
        let wanted = match self.engine.step(&[], &[], now) {
            Ok(stepped) => {
                self.stepped(stepped, now);
                self.wanted(now)
            }
            Err(_) => Some(now.saturating_add(RETRY_MS)),
        };
        self.armed = wanted;
        wanted.map_or(Alarm::None, Alarm::At)
    }

    /// **`STOE-verb`.** The state's commands to start now: one for each a
    /// step has started since this was last asked. The Worker tells a
    /// container object for each, named by its number.
    pub fn commands(&mut self) -> Vec<CommandStart> {
        std::mem::take(&mut self.commands)
    }

    /// The lines for the Worker's log since this was last asked: the end of
    /// a state's command's standard error, with its number (R11), and one
    /// for each record that is gone, with the state it left (`STOE-gone`).
    /// Nothing of either is kept.
    pub fn log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// The events to post since this was last asked: one [`Post`] for each
    /// event and each address that takes its type, in the order the events
    /// were said. The Worker posts each, and waits for none.
    pub fn posts(&mut self) -> Vec<Post> {
        std::mem::take(&mut self.posts)
    }

    /// Say `event`, at the time `now`, to each address that takes its type.
    ///
    /// Its ID is the time this host first said an event and how many it
    /// has said since, `<ms>-<n>`: unique to the loom, as a host started
    /// again first says one later. Its `source` is the loom's name.
    fn say(&mut self, event: &Event, now: u64) {
        let mut takers = self
            .addresses
            .iter()
            .filter(|address| address.written.takes(event.kind))
            .peekable();
        if takers.peek().is_none() {
            return;
        }
        let (first, count) = self.said.get_or_insert((now, 0));
        let id = format!("{first}-{count}");
        *count += 1;
        let body = event.to_json(&self.weave.name, &id, now);
        self.posts.extend(takers.map(|address| Post {
            url: address.url.clone(),
            read_from: address.read_from(),
            headers: address.headers.clone(),
            body: body.clone(),
        }));
    }

    /// What a step did: a [`CommandStart`] for each command it started, found in the threading's leaves (R8), and a
    /// line for the log for each record that is gone (`STOE-gone`), as the
    /// native host writes it.
    ///
    /// Each move, each record gone and each command started is said as an
    /// event at the time `now`, in that order, as on the laptop. A move
    /// says the reason the step says: `TimedOut` for a command that ran
    /// past its limit.
    fn stepped(&mut self, stepped: Stepped, now: u64) {
        for moved in &stepped.moved {
            self.say(&Event::moved(moved), now);
        }
        for gone in &stepped.gone {
            self.say(&Event::gone(gone), now);
        }
        for started in stepped.started {
            // The record is in the state whose command this is.
            let running = Running {
                id: started.id.clone(),
                from: started.state.clone(),
                line: started.line.clone(),
                began: now,
            };
            let event = Event::started(&running.id, &running.from, &running.line);
            self.say(&event, now);
            self.running.insert(started.number, running);
            self.commands.push(CommandStart::of(started, &self.lines));
        }
        for gone in stepped.gone {
            self.log.push(format!(
                "loom: a record left {:?} for nowhere and is gone",
                gone.from
            ));
        }
    }

    /// When the host next needs its alarm, as the store stands: the
    /// earliest wake time among the records. A store that cannot be read is
    /// asked again in a second.
    fn wanted(&self, now: u64) -> Option<u64> {
        match self.engine.store().next_wake() {
            Ok(wake) => wake,
            Err(_) => Some(now.saturating_add(RETRY_MS)),
        }
    }
}

/// Each reason a weave is not a loom, on one line.
fn join_reasons<E: ToString>(errors: Vec<E>) -> String {
    let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
    reasons.join("; ")
}

/// The event a command `running` ended with, `ended`, at the time `now`:
/// its exit and the kept end of its stderr as `kept`, the ending the
/// record's log is told, keeps it, or why it has none. One that ran past
/// its limit says `TimedOut`.
fn ending(running: &Running, ended: &leaf::Ended, kept: &Ending, now: u64) -> Event {
    let took = now.saturating_sub(running.began);
    let mut told = Event::ended(&running.id, &running.from, &running.line, took);
    match ended {
        leaf::Ended::Ran { status, .. } => {
            told.data.exit = Some(*status);
            told.data.stderr.clone_from(&kept.stderr);
        }
        leaf::Ended::Limit => {
            told.data.message = Some(ended.said());
            told = told.timed_out();
        }
        leaf::Ended::Lost(_) | leaf::Ended::NotStarted(_) => {
            told.data.message = Some(ended.said());
        }
    }
    told
}

/// How long one post may take, as on the laptop: one not answered by then
/// is given up, and that is one line in the Worker's log.
pub const POST_LIMIT: Duration = Duration::from_secs(10);

/// **Decision 0025, point 2.** An adapter as a Worker posts to it: an
/// address, the kinds it takes, and each header's value read. Its `Debug`
/// names no header's value, as one may be a secret, and no address read
/// from a variable (decision 0031, point 2).
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    written: Adapter,
    url: String,
    headers: Vec<(String, String)>,
}

impl Address {
    /// `written`, its address and each of its headers that names a
    /// variable read by `lookup`.
    ///
    /// # Errors
    ///
    /// `written` names a command: a Worker has no shell to run one. Or its
    /// address or a header names a variable `lookup` finds no value in.
    pub fn settle(
        written: Adapter,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        if let AdapterTo::Command(line) = &written.to {
            return Err(format!(
                "the adapter {line:?} is a command, and a Worker has no shell to run one: \
                 an adapter of a Worker is a \"url\""
            ));
        }
        let said = |error: String| format!("the adapter {}: {error}", written.label());
        let url = written.url(&lookup).map_err(said)?.unwrap_or_default();
        let headers = written.headers(&lookup).map_err(said)?;
        Ok(Self {
            written,
            url,
            headers,
        })
    }

    /// The address.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The variable the address was read from, when it was.
    fn read_from(&self) -> Option<String> {
        match &self.written.to {
            AdapterTo::Url {
                url: UrlValue::Env(env),
                ..
            } => Some(env.env.clone()),
            _ => None,
        }
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        formatter
            .debug_struct("Address")
            .field("url", &self.written.label())
            .field("events", &self.written.events)
            .field("headers", &names)
            .finish()
    }
}

/// One event to post to one address: `POST`, with
/// `Content-Type: application/cloudevents+json` ([`Post::CONTENT_TYPE`])
/// and the adapter's headers. Its `Debug` names no header's value.
#[derive(Clone, PartialEq, Eq)]
pub struct Post {
    /// The address.
    pub url: String,
    /// The variable the address was read from, when it was (decision
    /// 0031, point 2): the address is never said then, `$NAME` is.
    pub read_from: Option<String>,
    /// The adapter's headers, each value read.
    pub headers: Vec<(String, String)>,
    /// The event: one CloudEvent, as JSON.
    pub body: String,
}

impl Post {
    /// The media type an event is posted as.
    pub const CONTENT_TYPE: &str = CONTENT_TYPE;

    /// The line the Worker writes to its log for this post, which was not
    /// made: `why`. The address is named up to its query, which may be
    /// long or hold a key; one read from a variable is named by the
    /// variable, and is in no part of the line.
    #[must_use]
    pub fn failed(&self, why: &str) -> String {
        let why = match &self.read_from {
            Some(_) => why.replace(&self.url, &self.label()),
            None => why.to_string(),
        };
        format!(
            "loom: adapter {}: an event was not posted: {why}",
            self.label()
        )
    }

    /// What the post's adapter is called: its address up to its query, or
    /// `$NAME`, the variable it was read from.
    fn label(&self) -> String {
        self.read_from
            .as_ref()
            .map_or_else(|| label(&self.url), |name| format!("${name}"))
    }
}

impl fmt::Debug for Post {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        formatter
            .debug_struct("Post")
            .field("url", &self.label())
            .field("headers", &names)
            .field("body", &self.body)
            .finish()
    }
}

/// An address up to its query.
fn label(url: &str) -> String {
    url.split('?').next().unwrap_or(url).to_string()
}
