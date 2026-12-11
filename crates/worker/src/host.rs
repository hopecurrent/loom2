//! The Worker's side of the host: what its variables say, and the shared
//! host's results turned into a Worker's.
//!
//! The host itself is `stoe-host`'s ([`stoe_host::host`]), written once
//! for every place (decision 0035). [`Host`] here runs it over a store in
//! SQLite and carries nothing out itself: it says what a Durable Object
//! does with what the host says.
//!
//! - **A state's command** (`STOE-verb`, `STOE-exit`). Each command the
//!   host says to start is found in the threading's leaves (R8) and said as
//!   a container object is told it ([`CommandStart`], [`Host::commands`]).
//!   How command N ended comes back from its container object as a
//!   [`Finished`] ([`Host::finished`]), and is handed to the host as plain
//!   things ([`leaf::Ended::ran`]).
//! - **The events** (decision 0025, points 1 and 2). A threading's
//!   `adapters` are read when the host starts. A Worker has no shell, so it
//!   takes only an address: an adapter that names a `command` stops the
//!   start, in words ([`Address::settle`]): the refusal is the Worker's,
//!   not the host's (decision 0035, point 3). For each event the host says
//!   and each address that takes it there is one [`Post`]
//!   ([`Host::posts`]). The Worker posts each off to one side: a post that
//!   fails or is slow stops nothing, fails no request and moves no record,
//!   and is one line in its log. No event is kept.
//! - **The alarm.** A Durable Object has one alarm: the time the host says
//!   to wake it at is the time it is set to ([`Alarm`]).

use std::fmt;
use std::time::Duration;

use serde_json::Value;
use stoe_core::StoManifest;
use stoe_engine::define::Weave;
use stoe_host::event::{self, CONTENT_TYPE, LOG_KEEP};
use stoe_host::host::{self as shared, Told};
use stoe_host::request::{Request, Response};
use stoe_host::serve::WeaveId;
use stoe_host::threading::{Adapter, AdapterTo, Threading, Token, UrlValue};

use crate::leaf::{CommandStart, Finished, Leaves};
use crate::sql::Sql;
use crate::store::SqlStore;

/// What a host is told when it starts. All of it is data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The sto's weave, as its JSON document.
    pub weave: String,
    /// The sto's name, which its manifest carries. A weave has no
    /// name (decision 0020): [`Config::read`] names the sto after its
    /// endpoint ([`name_of`]).
    pub name: String,
    /// The address the sto is reached at, with no trailing slash.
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
    /// `weave` is the sto's weave, as its JSON document: the
    /// Worker knows no weave by name, and is handed the one it serves
    /// as data. It is read when the host starts ([`Host::start`]).
    /// `endpoint` is the address the Worker is reached at. A posted record
    /// is placed at the start, or in the state its sender names. The sto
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
    /// serves `weave`, the sto's weave as its JSON document: the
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

/// The name of the sto a Worker reached at `endpoint` serves: the first
/// label of the endpoint's host. A Worker reached at workers.dev is reached
/// at the name its configuration gives it, so the Worker configured as
/// `stoe-dev` and reached at `https://stoe-dev.example.workers.dev` serves
/// the sto `stoe-dev`.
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
    /// Leave none set: the sto is idle.
    None,
}

/// A sto, hosted on a Worker: the shared host over a store in SQLite, and
/// what the Worker makes of what it says.
pub struct Host<Q: Sql> {
    host: shared::Host<Value, SqlStore<Q, Value>>,
    /// The leaves the threading gives, as it gives them: where a
    /// state's command is looked for (R8).
    lines: Leaves,
    /// Where each event is posted, in the order the threading lists its
    /// adapters: the host names them by that place.
    addresses: Vec<Address>,
}

impl<Q: Sql> Host<Q> {
    /// The host for the sto `config` describes, keeping its records in
    /// `sql`.
    ///
    /// The manifest's `id` is the sto's name and the address, and its
    /// `endpoint` the address.
    ///
    /// A database that already holds records is carried on with.
    ///
    /// # Errors
    ///
    /// Every reason the host cannot start: the weave is not one, it
    /// does not make a sto, or the store's tables could not be made.
    pub fn start(config: &Config, sql: Q) -> Result<Self, String> {
        let weave = Weave::from_json(&config.weave).map_err(|error| format!("weave: {error}"))?;
        let parts = weave
            .parts::<Value, ()>(&config.name)
            .map_err(shared::reasons)?;
        let sto = shared::placed(parts, &config.endpoint)?;
        let store = SqlStore::open(sql).map_err(|error| format!("record store: {error}"))?;
        let told = Told {
            weave: WeaveId::of(&config.name, config.weave.as_bytes()),
            token: config.token.clone(),
            adapters: config
                .adapters
                .iter()
                .map(|address| address.written.clone())
                .collect(),
            log_keep: config.log_keep,
        };
        Ok(Self {
            host: shared::Host::new(sto, store, told),
            lines: config.leaves.clone(),
            addresses: config.adapters.clone(),
        })
    }

    /// The manifest the sto serves.
    pub fn manifest(&self) -> &StoManifest {
        self.host.manifest()
    }

    /// The store the sto's records are kept in.
    pub fn store(&self) -> &SqlStore<Q, Value> {
        self.host.store()
    }

    /// Reply to `request` at the time `now`, in Unix milliseconds
    /// ([`shared::Host::fetch`]). The second result is the time to set the
    /// object's alarm to, when it needs setting; otherwise the alarm is
    /// left as it is.
    pub fn fetch(&mut self, request: &Request, now: u64) -> (Response, Option<u64>) {
        self.host.fetch(request, now)
    }

    /// A container object says how its command ended: `body` is a
    /// [`Finished`], as JSON. Hand the host how command N ended at the time
    /// `now`, and reply as [`fetch`](Self::fetch) does: a response for the
    /// container object, and the time to set the alarm to when it needs
    /// setting.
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
                (Response::text(422, reason), self.host.sooner(now))
            }
        }
    }

    /// [`finished`](Self::finished), with the ending already read: the
    /// Worker says it itself for a command it could not have started.
    pub fn ended(&mut self, finished: Finished, now: u64) -> (Response, Option<u64>) {
        let ran = finished.ended.ran();
        let (kept, alarm) = self.host.command_ended(finished.number, &ran, now);
        let response = match kept {
            Ok(()) => Response::empty(204, None),
            Err(reason) => Response::text(503, reason),
        };
        (response, alarm)
    }

    /// The alarm fired: the host steps at the time `now`
    /// ([`shared::Host::alarm`]), and this is what the alarm is set to
    /// next.
    pub fn alarm(&mut self, now: u64) -> Alarm {
        self.host.alarm(now).map_or(Alarm::None, Alarm::At)
    }

    /// **`STOE-verb`.** The state's commands to start now, each found in the
    /// threading's leaves (R8): one for each a step has started since this
    /// was last asked. The Worker tells a container object for each, named
    /// by its number.
    pub fn commands(&mut self) -> Vec<CommandStart> {
        self.host
            .commands()
            .into_iter()
            .map(|started| CommandStart::of(started, &self.lines))
            .collect()
    }

    /// The lines for the Worker's log since this was last asked
    /// ([`shared::Host::log`]).
    pub fn log(&mut self) -> Vec<String> {
        self.host.log()
    }

    /// The events to post since this was last asked: one [`Post`] for each
    /// event and each address that takes its type, in the order the events
    /// were said. The Worker posts each, and waits for none.
    pub fn posts(&mut self) -> Vec<Post> {
        let mut posts = Vec::new();
        for delivery in self.host.deliveries() {
            for address in delivery.to.iter().filter_map(|at| self.addresses.get(*at)) {
                posts.push(Post {
                    url: address.url.clone(),
                    read_from: address.read_from(),
                    headers: address.headers.clone(),
                    body: delivery.body.clone(),
                });
            }
        }
        posts
    }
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
            "sto: adapter {}: an event was not posted: {why}",
            self.label()
        )
    }

    /// What the post's adapter is called: its address up to its query, or
    /// `$NAME`, the variable it was read from.
    fn label(&self) -> String {
        self.read_from
            .as_ref()
            .map_or_else(|| event::label(&self.url), |name| format!("${name}"))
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
