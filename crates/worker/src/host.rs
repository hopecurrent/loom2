//! The host: a loom's store, what it is told, and calls to `step`.
//!
//! [`Host`] is everything the Worker does for a loom that is not a Worker
//! type. It is handed a definition, as data, and a database; it names no
//! table, no state and no record type (`LOOM-host`). It chooses no
//! transition and evaluates no guard: every one of those is the engine's
//! `step`. A record is the JSON that arrived.
//!
//! The host calls `step` on two occasions and no other:
//!
//! - **A record arrives.** [`Host::fetch`] given a `POST /records` calls
//!   `step` with the envelope, at the time now, and replies with the step's
//!   result, as the native host does.
//!
//! **`LOOM-entry`.** The definition names its start and no upstream. What
//! the host is told may bind a source and record type to any state the
//! loom has ([`Config::bindings`]): what is posted, and what each upstream
//! hands over. **`LOOM-start`.** A record from a source and of a type bound
//! to nothing is placed at the start, as on the native host (decision 0020,
//! point 8), and an upstream is asked for the types bound for it and no
//! other.
//! - **The alarm fires.** The Worker polls each upstream ([`Host::polls`],
//!   [`crate::upstream::poll`]) and [`Host::alarm`] calls `step` with what
//!   arrived, which may be nothing: that is a timer.
//!
//! **The alarm.** A Durable Object has one alarm. After every request and
//! every alarm the host says when it next needs one: the wake time the step
//! replied, or one poll interval from now when the loom has upstreams and
//! polls them on a timer, whichever is sooner; or now, when an upstream has
//! notified. A loom with no record due, and no upstream or a poll that is off,
//! needs none, and is idle until something arrives. Nothing but the store
//! decides the wake time, so a host that was stopped at any moment sets the
//! right alarm on the next request.
//!
//! **A notification.** A `POST /notify` from one of the loom's upstreams marks that
//! upstream and asks for the alarm now ([`Host::fetch`]); the alarm polls
//! it. From any other address it does nothing, and the result is the same.
//! Which upstreams have notified is kept in memory: a host that is dropped
//! before its alarm fires has lost those notifications (decision 0012: a notification may
//! be lost), and the regular poll is what brings the records then. With
//! [`Poll::Off`] there is no regular poll: the alarm polls only the
//! upstreams that notified, and an idle loom has no alarm.
//!
//! When a step produced something a downstream could poll, the host says
//! which downstreams to notify ([`Host::notifications`]), once for the step however
//! many records it produced, and the Worker sends them
//! ([`crate::upstream::notify`]).
//!
//! **Effects.** A step returns each effect a way out names as an envelope
//! produced. An effect the host was given a leaf for ([`Config::leaves`])
//! is carried out by running the leaf's command, in a container
//! ([`crate::leaf`]): the host says which commands to start
//! ([`Host::starts`]), the Worker tells a container object for each, and
//! how the command ended comes back to [`Host::finished`], which calls
//! `step` with it as an arrival from that leaf. An effect with no
//! leaf is not carried out: its envelope is kept in the store and is not
//! served, and the definition's timeout is the record's way out.
//!
//! **A state's command** (`LOOM-verb`, `LOOM-exit`). A step also returns
//! the commands it started, each with its number. The host says which to
//! start ([`Host::commands`]), each found in the host document's leaves
//! (R8), and the Worker tells a container object for each, named by the
//! number. How command N ended comes back to [`Host::finished`] with the
//! number and no record (R10), which calls `step` with no arrival and that
//! ending. The host never learns which record a command was for. What the
//! Worker writes to its log, the end of a command's standard error and a
//! line for each record that is gone, the host says ([`Host::log`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use loom_core::{Envelope, LoomManifest};
use loom_engine::construct::{Binding, Loom, Source, bound_upstreams};
use loom_engine::define::Definition;
use loom_engine::host::{DEFAULT_POLL, HostDocument, RETRY_MS};
use loom_engine::serve::{self, NOTIFIED, Poll, Reply};
use loom_engine::{Arrival, Ended, Engine, Outcome, StepError, Stepped, Store};
use serde::Deserialize;
use serde_json::Value;

use crate::http::{Request, Response, Route, route};
use crate::leaf::{self, CommandStart, Finished, Leaves, Start};
use crate::sql::Sql;
use crate::store::SqlStore;
use crate::upstream::{Notifications, Polled, Polling};

/// What a host is told when it starts. All of it is data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The loom's definition, as its JSON document.
    pub definition: String,
    /// The loom's name, which its manifest carries. A definition has no
    /// name (decision 0020): [`Config::read`] names the loom after its
    /// endpoint ([`name_of`]).
    pub name: String,
    /// The address the loom is reached at, with no trailing slash.
    pub endpoint: String,
    /// **`LOOM-entry`.** The state each record type that may be posted is
    /// placed in, and each type each upstream is asked for; one bound to
    /// none is placed at the start.
    pub bindings: Vec<Binding>,
    /// How long between two polls of each upstream, or that none is polled
    /// on a timer.
    pub poll: Poll,
    /// The address of each downstream to notify when the loom has something
    /// new.
    pub notify: Vec<String>,
    /// The leaf for each effect the host carries out.
    pub leaves: Leaves,
}

/// Where a loom's records come from, as a Worker's `SOURCES` variable
/// writes it: the same two keys a native host document has.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    /// The state each record type that may be posted is placed in.
    #[serde(default)]
    posted: BTreeMap<String, String>,
    /// For each upstream, by its address, the state each record type it is
    /// asked for is placed in.
    #[serde(default)]
    upstreams: BTreeMap<String, BTreeMap<String, String>>,
}

impl Sources {
    /// The bindings these write: what is posted, then each upstream.
    fn bindings(self) -> Vec<Binding> {
        let mut bindings: Vec<Binding> = self
            .posted
            .into_iter()
            .map(|(record_type, state)| Binding::posted(record_type, state))
            .collect();
        for (address, bound) in self.upstreams {
            for (record_type, state) in bound {
                bindings.push(Binding::upstream(&address, record_type, state));
            }
        }
        bindings
    }
}

impl Config {
    /// What a Worker's variables say.
    ///
    /// `definition` is the loom's definition, as its JSON document: the
    /// Worker knows no definition by name, and is handed the one it serves
    /// as data. It is read when the host starts ([`Host::start`]).
    /// `endpoint` is the address the Worker is reached at. `sources` binds
    /// each source and record type to a state, as JSON:
    ///
    /// ```json
    /// {
    ///   "posted": { "work-item": "queued" },
    ///   "upstreams": {
    ///     "https://runner.example": { "work-result": "returned" }
    ///   }
    /// }
    /// ```
    ///
    /// Empty, it binds nothing: every record is refused and no upstream is
    /// polled. The loom is named after `endpoint` ([`name_of`]). `poll` is
    /// a length of time as a definition writes one
    /// (`10s`, `1m`), or `off`; empty is [`DEFAULT_POLL`]. `notify` is
    /// the address of each downstream to notify, as a JSON array:
    ///
    /// ```json
    /// ["https://ci.example", "https://runner.example"]
    /// ```
    ///
    /// Empty, none is notified.
    ///
    /// # Errors
    ///
    /// Which variable is wrong, and how.
    pub fn read(
        definition: &str,
        endpoint: &str,
        sources: &str,
        poll: &str,
        notify: &str,
    ) -> Result<Self, String> {
        let poll = if poll.trim().is_empty() {
            Poll::Every(DEFAULT_POLL)
        } else {
            Poll::read(poll.trim()).map_err(|error| format!("POLL: {error}"))?
        };
        let notify: Vec<String> = if notify.trim().is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(notify).map_err(|error| format!("NOTIFY: {error}"))?
        };
        let sources = if sources.trim().is_empty() {
            Sources::default()
        } else {
            serde_json::from_str(sources).map_err(|error| format!("SOURCES: {error}"))?
        };
        Ok(Self {
            definition: definition.to_string(),
            name: name_of(endpoint),
            endpoint: endpoint.trim().trim_end_matches('/').to_string(),
            bindings: sources.bindings(),
            poll,
            notify: notify
                .iter()
                .map(|address| address.trim().trim_end_matches('/').to_string())
                .collect(),
            leaves: Leaves::default(),
        })
    }

    /// What a host document says, for a Worker reached at `endpoint` that
    /// serves `definition`, the loom's definition as its JSON document: the
    /// same host document a native host is started with (`--host`), and
    /// every key of it.
    ///
    /// ```json
    /// {
    ///   "upstreams": { "https://dev.example": { "lease": "queued" } },
    ///   "notify": ["https://dev.example"],
    ///   "poll": "1h",
    ///   "leaves": {
    ///     "work": {
    ///       "command": "scripts/work",
    ///       "limit": "10m",
    ///       "results": { "worked": "reported", "work-failed": "failed" }
    ///     }
    ///   }
    /// }
    /// ```
    ///
    /// `loom`, `port`, `listen` and `data` are read and not used: a Worker
    /// is handed its definition as data, is reached at its own address, and
    /// keeps its records in its object's storage. `poll` left out is
    /// [`DEFAULT_POLL`]. A leaf's command is run in a container
    /// ([`crate::leaf`]). A key the document does not know is an error, as
    /// it is on the native host.
    ///
    /// # Errors
    ///
    /// What is wrong with the document.
    pub fn document(json: &str, definition: &str, endpoint: &str) -> Result<Self, String> {
        let document = HostDocument::from_json(json).map_err(|error| format!("HOST: {error}"))?;
        let sources = Sources {
            posted: document.posted.unwrap_or_default(),
            upstreams: document.upstreams.unwrap_or_default(),
        };
        let mut config = Self::read(definition, endpoint, "", "", "")?;
        config.bindings = sources.bindings();
        config.poll = document.poll.unwrap_or(Poll::Every(DEFAULT_POLL));
        config.notify = document
            .notify
            .unwrap_or_default()
            .iter()
            .map(|address| address.trim().trim_end_matches('/').to_string())
            .collect();
        config.leaves = document
            .leaves
            .into_iter()
            .map(|(effect, written)| (effect, written.leaf()))
            .collect();
        Ok(config)
    }
}

/// The name of the loom a Worker reached at `endpoint` serves: the first
/// label of the endpoint's host. A Worker reached at workers.dev is reached
/// at the name its configuration gives it, so the Worker configured as
/// `loom-dev` and reached at `https://loom-dev.example.workers.dev` serves
/// the loom `loom-dev`.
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
    /// How long between two polls of each upstream, or that none is polled
    /// on a timer.
    poll: Poll,
    /// The address of each downstream to notify.
    downstreams: Vec<String>,
    /// Each upstream that has notified and has not been polled since. Kept in
    /// memory: a host that starts again has lost them.
    notified: BTreeSet<String>,
    /// Whether a step has produced something a downstream could poll since
    /// the notifications were last asked for.
    news: bool,
    /// The manifest of each upstream that has replied with one, by its
    /// endpoint. Kept in memory: a host that starts again asks again.
    manifests: HashMap<String, LoomManifest>,
    /// The time the alarm was last set to, as far as this host knows.
    armed: Option<u64>,
    /// The leaf for each effect the host carries out.
    leaves: Leaves,
    /// The commands to start that have not been asked for yet: one for
    /// each effect envelope a step produced that a leaf carries out.
    starts: Vec<Start>,
    /// The leaves the host document gives, as it gives them: where a
    /// state's command is looked for (R8).
    lines: Leaves,
    /// The state's commands to start that have not been asked for yet: one
    /// for each a step started.
    commands: Vec<CommandStart>,
    /// The lines for the Worker's log that have not been asked for yet.
    log: Vec<String>,
}

impl<Q: Sql> Host<Q> {
    /// The host for the loom `config` describes, keeping its records in
    /// `sql`.
    ///
    /// The manifest's `id` is the loom's name and the address, and its
    /// `endpoint` the address. Every effect the definition names is
    /// declared, and every effect a way out runs has a command: the host
    /// document's, the run's `sh`, or `leaves/<effect>` in the container
    /// ([`Leaves::completed`]). What each leaf gives as its result is bound as the leaf
    /// says.
    ///
    /// A database that already holds records is carried on with.
    ///
    /// # Errors
    ///
    /// Every reason the host cannot start: the definition is not one, it
    /// does not make a loom, a source is bound to a state the loom does not
    /// have, or the store's tables could not be made.
    pub fn start(config: &Config, sql: Q) -> Result<Self, String> {
        let definition = Definition::from_json(&config.definition)
            .map_err(|error| format!("definition: {error}"))?;
        let mut parts = definition
            .parts::<Value, ()>(&config.name)
            .map_err(join_reasons)?;
        parts.manifest.id = format!("{}::{}", parts.manifest.name, config.endpoint);
        parts.manifest.endpoint.clone_from(&config.endpoint);
        parts.upstreams = bound_upstreams(&config.bindings);
        parts.bindings.clone_from(&config.bindings);
        let leaves = config
            .leaves
            .clone()
            .completed(&parts.runs, |effect| Ok(format!("leaves/{effect}")))?;
        parts.bindings.extend(leaves.bindings());
        let named: Vec<String> = parts
            .table
            .iter()
            .flat_map(|row| row.effects.iter().cloned())
            .collect();
        parts.effects.extend(named);
        let loom = Loom::new(parts).map_err(join_reasons)?;
        let store = SqlStore::open(sql).map_err(|error| format!("record store: {error}"))?;
        Ok(Self {
            engine: Engine::new(loom, store),
            poll: config.poll,
            downstreams: config.notify.clone(),
            notified: BTreeSet::new(),
            news: false,
            manifests: HashMap::new(),
            armed: None,
            leaves,
            starts: Vec::new(),
            lines: config.leaves.clone(),
            commands: Vec::new(),
            log: Vec::new(),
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
    /// Otherwise the alarm is left as it is. A notification from an upstream needs
    /// the alarm now.
    pub fn fetch(&mut self, request: &Request, now: u64) -> (Response, Option<u64>) {
        let response = match route(request) {
            Err(response) => response,
            Ok(Route::Manifest) => Reply::manifest(self.manifest()).into(),
            Ok(Route::Poll { record_type, since }) => {
                Reply::polled(serve::polled(&self.engine, &record_type, since)).into()
            }
            Ok(Route::Held(record_type)) => {
                // In the store's own words, as a poll is.
                let held = serve::held(&self.engine, &record_type).map_err(|error| match error {
                    StepError::Store(error) => error.to_string(),
                    StepError::Unwritable(unwritable) => unwritable.to_string(),
                });
                Reply::polled(held).into()
            }
            Ok(Route::Submit { envelope, state }) => {
                let (reply, stepped) =
                    serve::submit(&mut self.engine, envelope, state.as_deref(), now);
                if let Some(stepped) = stepped {
                    self.stepped(stepped);
                }
                reply.into()
            }
            Ok(Route::Notify(body)) => {
                if let Some(upstream) = serve::notified(&self.engine, &body) {
                    self.notified.insert(upstream);
                }
                Response::empty(NOTIFIED, None)
            }
        };

        (response, self.sooner(now))
    }

    /// A container object says how its command ended: `body` is a
    /// [`Finished`], as JSON. Call `step` at the time `now` with the leaf's
    /// result as an arrival, or, for a state's command, with no arrival and
    /// how command N ended; and reply as [`fetch`](Self::fetch) does: a
    /// response for the container object, and the time to set the alarm to
    /// when it needs setting.
    ///
    /// The response is 204 when the result is held, whether it was kept
    /// now or the same effect envelope was replied to before: then the first
    /// result stands and this one changes nothing. For a state's command it
    /// is 204 when `step` was told: an ending for a number no record holds,
    /// one said a second time among them, is shown to nothing (R4). It is
    /// 422, with the reason, for a body that is not a [`Finished`], an
    /// effect the host has no leaf for, and a result the loom refuses; and
    /// 503 when the store could not keep it, which is the one case worth
    /// saying again.
    pub fn finished(&mut self, body: &[u8], now: u64) -> (Response, Option<u64>) {
        match serde_json::from_slice(body) {
            Ok(finished) => self.ended(finished, now),
            Err(error) => {
                let reason = format!("not a leaf's result: {error}");
                (Response::text(422, reason), self.sooner(now))
            }
        }
    }

    /// [`finished`](Self::finished), with the result already read: the
    /// Worker says it itself for a command it could not have started.
    pub fn ended(&mut self, finished: Finished, now: u64) -> (Response, Option<u64>) {
        let taken = match finished {
            Finished::Effect { effect, ended } => self.take(effect, ended, now),
            Finished::Command { number, ended } => self.command_ended(number, ended, now),
        };
        let response = match taken {
            Ok(()) => Response::empty(NOTIFIED, None),
            Err((status, reason)) => Response::text(status, reason),
        };
        (response, self.sooner(now))
    }

    /// **`LOOM-exit`.** Call `step` with no arrival and how command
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
        let ended = Ended {
            number,
            exited: ended.exited(),
            printed: ended.printed(),
        };
        let stepped = self
            .engine
            .step(&[], &[ended], now)
            .map_err(|error| (503, error.to_string()))?;
        self.stepped(stepped);
        Ok(())
    }

    /// Hand `step` the leaf's result. The error is the status to reply with
    /// with, and why.
    fn take(
        &mut self,
        effect: Envelope,
        ended: leaf::Ended,
        now: u64,
    ) -> Result<(), (u16, String)> {
        let name = effect.envelope_type.clone();
        let leaf = self
            .leaves
            .of(&name)
            .ok_or_else(|| (422, format!("no leaf carries out the effect {name:?}")))?;
        let results = self.engine.loom().results(&name);
        let Some(result) = serve::leaf_result(&effect, results, leaf::outcome(leaf, ended)) else {
            // The effect is not waited for, and its command did not break:
            // nothing arrives.
            return Ok(());
        };
        let mut stepped = self
            .engine
            .step(&[Arrival::leaf(result, name)], &[], now)
            .map_err(|error| (503, error.to_string()))?;
        let refused = match stepped.outcomes.pop() {
            Some(Outcome::Refused { reason }) => Some(reason),
            Some(Outcome::Unreadable(reason)) => Some(reason.to_string()),
            Some(Outcome::Accepted) | None => None,
        };
        self.stepped(stepped);
        refused.map_or(Ok(()), |reason| Err((422, reason)))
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

    /// The upstreams to poll when the alarm fires, each with the record
    /// types bound for it and how far it has been polled: every upstream
    /// when the loom polls on a timer, and with [`Poll::Off`] the ones that
    /// have notified. Asking takes the notifications: one that arrives after this is
    /// for the next alarm. A cursor that cannot be read is 0: what arrives
    /// a second time changes nothing (`LOOM-arrival`).
    pub fn polls(&mut self) -> Vec<Polling> {
        let notified = std::mem::take(&mut self.notified);
        let every = matches!(self.poll, Poll::Every(_));
        let loom = self.engine.loom();
        loom.upstreams()
            .iter()
            .filter(|endpoint| every || notified.contains(*endpoint))
            .filter_map(|endpoint| {
                let source = Source::Upstream(endpoint.clone());
                // An upstream whose cursor cannot be read is not polled this
                // time: the alarm asks again, and a poll from 0 would fetch
                // everything the upstream ever produced.
                let cursor = self.engine.store().cursor(endpoint).ok()?;
                Some(Polling {
                    endpoint: endpoint.clone(),
                    types: loom.bound_types(&source).map(str::to_string).collect(),
                    cursor,
                    manifest: self.manifests.get(endpoint).cloned(),
                })
            })
            .collect()
    }

    /// The alarm fired: call `step` at the time `now` with what the poll of
    /// each upstream handed over, and return what the alarm is set to next.
    ///
    /// When the step kept what arrived, each upstream's cursor moves to
    /// where its poll ended. When the store failed, no cursor moves, the
    /// alarm is set a second on, and that alarm polls the same upstreams
    /// again.
    pub fn alarm(&mut self, polled: Vec<Polled>, now: u64) -> Alarm {
        let mut arrivals: Vec<Arrival> = Vec::new();
        let mut cursors = Vec::with_capacity(polled.len());
        for upstream in polled {
            arrivals.extend(upstream.arrivals);
            if let Some(manifest) = upstream.manifest {
                self.manifests.insert(upstream.endpoint.clone(), manifest);
            }
            cursors.push((upstream.endpoint, upstream.cursor));
        }

        let kept = match self.engine.step(&arrivals, &[], now) {
            Ok(stepped) => {
                self.stepped(stepped);
                self.moved(&cursors)
            }
            Err(_) => None,
        };
        let wanted = if kept.is_some() {
            self.wanted(now)
        } else {
            // With a regular poll the alarm asks every upstream anyway.
            if self.poll == Poll::Off {
                let again = cursors.into_iter().map(|(endpoint, _)| endpoint);
                self.notified.extend(again);
            }
            Some(now.saturating_add(RETRY_MS))
        };
        self.armed = wanted;
        wanted.map_or(Alarm::None, Alarm::At)
    }

    /// Keep where each upstream's poll ended. `None` when one could not be
    /// kept: a store error here is "not kept", and the alarm retries.
    fn moved(&self, cursors: &[(String, u64)]) -> Option<()> {
        for (endpoint, cursor) in cursors {
            let store = self.engine.store();
            if store.cursor(endpoint).ok()? != *cursor {
                store.set_cursor(endpoint, *cursor).ok()?;
            }
        }
        Some(())
    }

    /// The downstreams to notify now, and the address the notifications are from:
    /// every downstream the host was told, when a step has produced
    /// something a downstream could poll since this was last asked. One
    /// result for however many records and steps that was.
    pub fn notifications(&mut self) -> Option<Notifications> {
        let news = std::mem::take(&mut self.news);
        (news && !self.downstreams.is_empty()).then(|| Notifications {
            from: self.manifest().endpoint.clone(),
            to: self.downstreams.clone(),
        })
    }

    /// The commands to start now: one for each effect envelope a step has
    /// produced, since this was last asked, that a leaf carries out. The
    /// Worker tells a container object for each ([`crate::leaf::start`]).
    pub fn starts(&mut self) -> Vec<Start> {
        std::mem::take(&mut self.starts)
    }

    /// **`LOOM-verb`.** The state's commands to start now: one for each a
    /// step has started since this was last asked. The Worker tells a
    /// container object for each, named by its number.
    pub fn commands(&mut self) -> Vec<CommandStart> {
        std::mem::take(&mut self.commands)
    }

    /// The lines for the Worker's log since this was last asked: the end of
    /// a state's command's standard error, with its number (R11), and one
    /// for each record that is gone, with the state it left (`LOOM-gone`).
    /// Nothing of either is kept.
    pub fn log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// What a step did: [`Self::produced`], a [`CommandStart`] for each
    /// command it started, found in the host document's leaves (R8), and a
    /// line for the log for each record that is gone (`LOOM-gone`), as the
    /// native host writes it.
    fn stepped(&mut self, stepped: Stepped) {
        self.produced(&stepped.produced);
        for started in stepped.started {
            self.commands.push(CommandStart::of(started, &self.lines));
        }
        for state in stepped.gone {
            self.log.push(format!(
                "loom: a record left {state:?} for nowhere and is gone"
            ));
        }
    }

    /// What a step produced: note whether a downstream could poll any of
    /// it, and each effect envelope that a leaf carries out
    /// (`LOOM-effects`). An envelope of any other type is left for whoever
    /// polls, and an effect with no leaf is not carried out.
    fn produced(&mut self, produced: &[Envelope]) {
        if serve::news(&self.engine, produced) {
            self.news = true;
        }
        for envelope in produced {
            let leaf = self.leaves.of(&envelope.envelope_type);
            if let Some((leaf, command)) = leaf.and_then(|l| Some((l, l.command.clone()?))) {
                self.starts.push(Start {
                    command,
                    effect: envelope.clone(),
                    limit: leaf.limit,
                });
            }
        }
    }

    /// When the host next needs its alarm, as the store stands: now, when
    /// an upstream has notified and has not been polled; else the earliest
    /// wake time among the records, or one poll interval from `now` when
    /// there are upstreams and they are polled on a timer, whichever is
    /// sooner. A store that cannot be read is asked again in a second.
    fn wanted(&self, now: u64) -> Option<u64> {
        if !self.notified.is_empty() {
            return Some(now);
        }
        let wake = match self.engine.store().next_wake() {
            Ok(wake) => wake,
            Err(_) => Some(now.saturating_add(RETRY_MS)),
        };
        let poll = match self.poll {
            Poll::Every(period) if !self.engine.loom().upstreams().is_empty() => {
                let period = u64::try_from(period.as_millis()).unwrap_or(u64::MAX);
                Some(now.saturating_add(period.max(1)))
            }
            Poll::Every(_) | Poll::Off => None,
        };
        match (wake, poll) {
            (Some(wake), Some(poll)) => Some(wake.min(poll)),
            (wake, poll) => wake.or(poll),
        }
    }
}

/// Each reason a definition is not a loom, on one line.
fn join_reasons<E: ToString>(errors: Vec<E>) -> String {
    let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
    reasons.join("; ")
}
