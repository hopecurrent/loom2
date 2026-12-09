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
//!   `step` with the envelope, at the time now, and answers with the step's
//!   answer, as the native host does.
//!
//! **`LOOM-entry`.** The definition names its entry states and no upstream.
//! What the host is told binds each source and record type to one of them
//! ([`Config::bindings`]): what is posted, and what each upstream hands
//! over. There is no default: a record from a source and of a type bound to
//! nothing is refused, and an upstream is asked for the types bound for it
//! and no other.
//! - **The alarm fires.** The Worker polls each upstream ([`Host::polls`],
//!   [`crate::upstream::poll`]) and [`Host::alarm`] calls `step` with what
//!   arrived, which may be nothing: that is a timer.
//!
//! **The alarm.** A Durable Object has one alarm. After every request and
//! every alarm the host says when it next needs one: the wake time the step
//! answered, or one poll interval from now when the loom has upstreams and
//! polls them on a timer, whichever is sooner; or now, when an upstream has
//! notified. A loom with no record due, and no upstream or a poll that is off,
//! needs none, and is idle until something arrives. Nothing but the store
//! decides the wake time, so a host that was stopped at any moment sets the
//! right alarm on the next request.
//!
//! **A notification.** A `POST /notify` from one of the loom's upstreams marks that
//! upstream and asks for the alarm now ([`Host::fetch`]); the alarm polls
//! it. From any other address it does nothing, and the answer is the same.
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
//! produced. This host has no leaf to carry one out, so an effect envelope
//! is kept in the store, where an answer to it would find its record, and
//! is not served. See [`Host::carry_out`] for where a leaf will go.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use loom_core::{Envelope, LoomManifest};
use loom_engine::construct::{Binding, Loom, Source, bound_upstreams};
use loom_engine::define::Definition;
use loom_engine::serve::{self, NOTIFIED, Poll, Reply};
use loom_engine::{Arrival, Engine, Store};
use serde::Deserialize;
use serde_json::Value;

use crate::http::{Request, Response, Route, route};
use crate::sql::Sql;
use crate::store::SqlStore;
use crate::upstream::{Notifications, Polled, Polling};

/// How long between two polls of each upstream unless the host is told
/// otherwise, in milliseconds: the native host's.
pub const DEFAULT_POLL_MS: u64 = 1_000;

/// How long the host waits before it calls `step` again after its store
/// failed, in milliseconds.
const RETRY_MS: u64 = 1_000;

/// The definitions built into the Worker, by name: the documents in
/// `examples/definitions`.
const BUNDLED: [(&str, &str); 3] = [
    (
        "dev",
        include_str!("../../../examples/definitions/dev.json"),
    ),
    ("ci", include_str!("../../../examples/definitions/ci.json")),
    (
        "runner",
        include_str!("../../../examples/definitions/runner.json"),
    ),
];

/// What a host is told when it starts. All of it is data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The loom's definition, as its JSON document.
    pub definition: String,
    /// The address the loom is reached at, with no trailing slash.
    pub endpoint: String,
    /// **`LOOM-entry`.** The entry state of each record type that may be
    /// posted, and of each type each upstream is asked for.
    pub bindings: Vec<Binding>,
    /// How long between two polls of each upstream, or that none is polled
    /// on a timer.
    pub poll: Poll,
    /// The address of each downstream to notify when the loom has something
    /// new.
    pub notify: Vec<String>,
}

/// Where a loom's records come from, as a Worker's `SOURCES` variable
/// writes it: the same two keys a native host document has.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    /// The entry state of each record type that may be posted.
    #[serde(default)]
    posted: BTreeMap<String, String>,
    /// For each upstream, by its address, the entry state of each record
    /// type it is asked for.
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
    /// `loom` names a definition built in (`dev`, `ci`, `runner`).
    /// `endpoint` is the address the Worker is reached at. `sources` binds
    /// each source and record type to an entry state, as JSON:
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
    /// polled. `poll` is a length of time as a definition writes one
    /// (`10s`, `1m`), or `off`; empty is [`DEFAULT_POLL_MS`]. `notify` is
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
        loom: &str,
        endpoint: &str,
        sources: &str,
        poll: &str,
        notify: &str,
    ) -> Result<Self, String> {
        let definition = BUNDLED
            .iter()
            .find(|(name, _)| *name == loom)
            .map(|(_, json)| (*json).to_string())
            .ok_or_else(|| {
                let names: Vec<&str> = BUNDLED.iter().map(|(name, _)| *name).collect();
                format!("LOOM: no definition is called {loom:?}: there are {names:?}")
            })?;
        let poll = if poll.trim().is_empty() {
            Poll::Every(Duration::from_millis(DEFAULT_POLL_MS))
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
            definition,
            endpoint: endpoint.trim().trim_end_matches('/').to_string(),
            bindings: sources.bindings(),
            poll,
            notify: notify
                .iter()
                .map(|address| address.trim().trim_end_matches('/').to_string())
                .collect(),
        })
    }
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
    /// The manifest of each upstream that has answered with one, by its
    /// endpoint. Kept in memory: a host that starts again asks again.
    manifests: HashMap<String, LoomManifest>,
    /// The time the alarm was last set to, as far as this host knows.
    armed: Option<u64>,
}

impl<Q: Sql> Host<Q> {
    /// The host for the loom `config` describes, keeping its records in
    /// `sql`.
    ///
    /// The manifest's `id` is the loom's name and the address, and its
    /// `endpoint` the address. Every effect the definition names is
    /// declared: none stops the loom starting, and none is carried out.
    ///
    /// A database that already holds records is carried on with.
    ///
    /// # Errors
    ///
    /// Every reason the host cannot start: the definition is not one, it
    /// does not make a loom, a source is bound to a state the definition
    /// does not name as an entry state, or the store's tables could not be
    /// made.
    pub fn start(config: &Config, sql: Q) -> Result<Self, String> {
        let definition = Definition::from_json(&config.definition)
            .map_err(|error| format!("definition: {error}"))?;
        let mut parts = definition.parts::<Value, ()>().map_err(reasons)?;
        parts.manifest.id = format!("{}::{}", parts.manifest.name, config.endpoint);
        parts.manifest.endpoint.clone_from(&config.endpoint);
        parts.upstreams = bound_upstreams(&config.bindings);
        parts.bindings.clone_from(&config.bindings);
        let named: Vec<String> = parts
            .table
            .iter()
            .flat_map(|row| row.effects.iter().cloned())
            .collect();
        parts.effects.extend(named);
        let loom = Loom::new(parts).map_err(reasons)?;
        let store = SqlStore::open(sql).map_err(|error| format!("record store: {error}"))?;
        Ok(Self {
            engine: Engine::new(loom, store),
            poll: config.poll,
            downstreams: config.notify.clone(),
            notified: BTreeSet::new(),
            news: false,
            manifests: HashMap::new(),
            armed: None,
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

    /// Answer `request` at the time `now`, in Unix milliseconds.
    ///
    /// The second answer is the time to set the object's alarm to, when it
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
            Ok(Route::Submit(envelope)) => {
                let (reply, stepped) = serve::submit(&mut self.engine, envelope, now);
                if let Some(stepped) = stepped {
                    self.produced(&stepped.produced);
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

        // An alarm whose time has come is firing or has fired: it is not
        // one to wait for.
        let armed = self.armed.filter(|at| *at > now);
        let wanted = self
            .wanted(now)
            .filter(|at| armed.is_none_or(|armed| *at < armed));
        if wanted.is_some() {
            self.armed = wanted;
        }
        (response, wanted)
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
            .map(|endpoint| {
                let source = Source::Upstream(endpoint.clone());
                Polling {
                    endpoint: endpoint.clone(),
                    types: loom.bound_types(&source).map(str::to_string).collect(),
                    cursor: self.engine.store().cursor(endpoint).unwrap_or(0),
                    manifest: self.manifests.get(endpoint).cloned(),
                }
            })
            .collect()
    }

    /// The alarm fired: call `step` at the time `now` with what the poll of
    /// each upstream handed over, and answer what the alarm is set to next.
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

        let kept = match self.engine.step(&arrivals, now) {
            Ok(stepped) => {
                self.produced(&stepped.produced);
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
    /// kept.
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
    /// answer for however many records and steps that was.
    pub fn notifications(&mut self) -> Option<Notifications> {
        let news = std::mem::take(&mut self.news);
        (news && !self.downstreams.is_empty()).then(|| Notifications {
            from: self.manifest().endpoint.clone(),
            to: self.downstreams.clone(),
        })
    }

    /// What a step produced: note whether a downstream could poll any of
    /// it, and carry out what is an effect.
    fn produced(&mut self, produced: &[Envelope]) {
        if serve::news(&self.engine, produced) {
            self.news = true;
        }
        Self::carry_out(produced);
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

    /// **Where a leaf will go.** `produced` is what a step produced. An
    /// envelope in it whose type is one of the loom's effects is an
    /// instruction to this host (`LOOM-effects`).
    ///
    /// The native host binds an effect to a command. A Worker cannot run
    /// one; its leaf will be an HTTP request (an `http` leaf), made here
    /// for each effect envelope that has one, with its answer handed to
    /// `step` as an arrival. Until then nothing is carried out: the
    /// envelope stays in the store, is not served, and the definition's
    /// timeout is the record's way out.
    fn carry_out(_produced: &[Envelope]) {}
}

/// Each reason a definition is not a loom, on one line.
fn reasons<E: ToString>(errors: Vec<E>) -> String {
    let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
    reasons.join("; ")
}
