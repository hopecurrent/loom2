//! The Worker's side of the host: what its variables say, and the shared
//! host's results turned into a Worker's.
//!
//! The host itself is `stol-host`'s ([`stol_host::host`]), written once
//! for every place (decision 0035). [`Host`] here runs it over a store in
//! SQLite and carries nothing out itself: it says what a Durable Object
//! does with what the host says.
//!
//! - **A state's command** (`STOL-verb`, `STOL-exit`). Each command the
//!   host says to start is found in the threading's leaves (R8) and said as
//!   a container object is told it ([`CommandStart`], [`Host::commands`]).
//!   How command N ended comes back from its container object as a
//!   [`Finished`] ([`Host::finished`]), and is handed to the host as plain
//!   things ([`leaf::Ended::ran`](crate::leaf::Ended::ran)).
//! - **The events** (decision 0025, points 1 and 2). A threading's
//!   `adapters` are read when the host starts. A Worker has no shell, so it
//!   takes only an address: an adapter that names a `command` stops the
//!   start, in words (`address`): the refusal is the Worker's,
//!   not the host's (decision 0035, point 3). An adapter that hears a name
//!   no way out of the weave says stops the start too, in the host's words
//!   ([`shared::heard`], decision 0046). For each event the host says
//!   and each address that hears it there is one [`Post`]
//!   ([`Host::posts`]). The Worker posts each off to one side: a post that
//!   fails or is slow stops nothing, fails no request and moves no record,
//!   and is one line in its log. No event is kept.
//! - **The alarm.** A Durable Object has one alarm: the time the host says
//!   to wake it at is the time it is set to ([`Alarm`]).

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

use serde_json::Value;
use stol_engine::define::Weave;
use stol_host::event::{self, CONTENT_TYPE, LOG_KEEP};
use stol_host::host::{self as shared, Told};
use stol_host::request::Response;
use stol_host::serve::WeaveId;
use stol_host::threading::{Adapter, AdapterTo, Settled, Threading, Token};

use crate::leaf::{CommandStart, Finished, Leaves};
use crate::sql::Sql;
use crate::store::SqlStore;

/// What a host is told when it starts. All of it is data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The stol's weave, as its JSON document.
    pub weave: String,
    /// The stol's name, which its manifest carries. A weave has no
    /// name (decision 0020): [`Config::read`] names the stol after its
    /// endpoint ([`name_of`]).
    pub name: String,
    /// The address the stol is reached at, with no trailing slash.
    pub endpoint: String,
    /// The leaf for each name a state's command line may be: the command
    /// it names, and its limit.
    pub leaves: Leaves,
    /// The token every request but `GET /health` must carry: the Worker's
    /// secret `STOL_TOKEN`. None serves every request.
    pub token: Option<Token>,
    /// The addresses each event is posted to: the threading's `adapters`,
    /// each header's value read.
    pub adapters: Vec<Settled>,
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
    /// `weave` is the stol's weave, as its JSON document: the
    /// Worker knows no weave by name, and is handed the one it serves
    /// as data. It is read when the host starts ([`Host::start`]).
    /// `endpoint` is the address the Worker is reached at. A posted record
    /// is placed at the start, or in the state its sender names. The stol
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
    /// serves `weave`, the stol's weave as its JSON document: the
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
    /// a Worker's token is its secret `STOL_TOKEN`, and a Worker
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
            .map(|written| address(written, &lookup))
            .collect::<Result<_, _>>()
            .map_err(|error| format!("HOST: {error}"))?;
        Ok(config)
    }
}

/// The name of the stol a Worker reached at `endpoint` serves: the first
/// label of the endpoint's host. A Worker reached at workers.dev is reached
/// at the name its configuration gives it, so the Worker configured as
/// `stol-dev` and reached at `https://stol-dev.example.workers.dev` serves
/// the stol `stol-dev`.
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
    /// Leave none set: the stol is idle.
    None,
}

/// A stol, hosted on a Worker: the shared host over a store in SQLite, and
/// what the Worker makes of what it says.
///
/// What the Worker takes from the host as the host says it, it reaches
/// through this one ([`Deref`]): the manifest, a reply to a request
/// ([`shared::Host::fetch`]: the second result is the time to set the
/// object's alarm to, when it needs setting) and the lines for its log.
/// What it makes its own, a container to tell, an address to post to and
/// the alarm, is said here, under the host's names.
pub struct Host<Q: Sql> {
    host: shared::Host<Value, SqlStore<Q, Value>>,
    /// The leaves the threading gives, as it gives them: where a
    /// state's command is looked for (R8).
    lines: Leaves,
    /// Where each event is posted, in the order the threading lists its
    /// adapters: the host names them by that place.
    addresses: Vec<Settled>,
}

impl<Q: Sql> Host<Q> {
    /// The host for the stol `config` describes, keeping its records in
    /// `sql`.
    ///
    /// The manifest's `id` is the stol's name and the address, and its
    /// `endpoint` the address.
    ///
    /// A database that already holds records is carried on with.
    ///
    /// # Errors
    ///
    /// Every reason the host cannot start: the weave is not one, it
    /// does not make a stol, or the store's tables could not be made.
    pub fn start(config: &Config, sql: Q) -> Result<Self, String> {
        let weave = Weave::from_json(&config.weave).map_err(|error| format!("weave: {error}"))?;
        let parts = weave
            .parts::<Value, ()>(&config.name)
            .map_err(shared::reasons)?;
        let stol = shared::placed(parts, &config.endpoint)?;
        let adapters: Vec<_> = config
            .adapters
            .iter()
            .map(|address| address.written().clone())
            .collect();
        shared::heard(&stol, &adapters).map_err(|error| format!("HOST: {error}"))?;
        let store = SqlStore::open(sql).map_err(|error| format!("record store: {error}"))?;
        let told = Told {
            weave: WeaveId::of(&config.name, config.weave.as_bytes()),
            written: Some(config.weave.clone()),
            token: config.token.clone(),
            adapters,
            log_keep: config.log_keep,
        };
        Ok(Self {
            host: shared::Host::new(stol, store, told),
            lines: config.leaves.clone(),
            addresses: config.adapters.clone(),
        })
    }

    /// A container object says how its command ended: `body` is a
    /// [`Finished`], as JSON. Hand the host how command N ended at the time
    /// `now`, and reply as [`fetch`](shared::Host::fetch) does: a response for the
    /// container object, and the time to set the alarm to when it needs
    /// setting.
    ///
    /// The response is 204 when `step` was told: an ending for a number no
    /// record holds, one said a second time among them, is shown to nothing
    /// (R4). It is 422, with the reason, for a body that is not a
    /// [`Finished`]; and 503 when the store could not keep it. The host says
    /// that ending again itself at its next wake, a second on, and the
    /// container object says it again on a 503 too: the container's is the
    /// copy an object evicted before that wake does not lose. One said
    /// twice is shown to nothing the second time (R4).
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
    /// Worker says it itself, once, for a command it could not have
    /// started. One the store could not keep the host says again at the
    /// alarm it asks for (finding 130); an object evicted before that alarm
    /// loses it (finding 136).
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

    /// **`STOL-verb`.** The state's commands to start now, each found in the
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

    /// The events to post since this was last asked: one [`Post`] for each
    /// event and each address that hears it, in the order the events
    /// were said. The Worker posts each, and waits for none.
    pub fn posts(&mut self) -> Vec<Post> {
        let mut posts = Vec::new();
        for delivery in self.host.deliveries() {
            for address in delivery.to.iter().filter_map(|at| self.addresses.get(*at)) {
                // A Worker's adapter is an address: `address` refuses a
                // command when the Worker starts.
                let Some(url) = address.url() else { continue };
                posts.push(Post {
                    url: url.to_string(),
                    read_from: address.read_from().map(str::to_string),
                    headers: address.headers().to_vec(),
                    body: delivery.body.clone(),
                });
            }
        }
        posts
    }
}

impl<Q: Sql> Deref for Host<Q> {
    type Target = shared::Host<Value, SqlStore<Q, Value>>;

    fn deref(&self) -> &Self::Target {
        &self.host
    }
}

impl<Q: Sql> DerefMut for Host<Q> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.host
    }
}

/// How long one post may take, as on the laptop: one not answered by then
/// is given up, and that is one line in the Worker's log.
pub const POST_LIMIT: Duration = Duration::from_secs(10);

/// **Decision 0025, point 2.** An adapter as a Worker posts to it:
/// `written` settled as every host settles one ([`Adapter::settle`]).
///
/// # Errors
///
/// `written` names a command: a Worker has no shell to run one. Or its
/// address or a header names a variable `lookup` finds no value in.
fn address(written: Adapter, lookup: impl Fn(&str) -> Option<String>) -> Result<Settled, String> {
    if let AdapterTo::Command(line) = &written.to {
        return Err(format!(
            "the adapter {line:?} is a command, and a Worker has no shell to run one: \
             an adapter of a Worker is a \"url\""
        ));
    }
    written.settle(lookup)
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
            "stol: adapter {}: an event was not posted: {why}",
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
