//! The host document: everything a host is told, as data.
//!
//! **`LOOM-host`.** A loom is its definition, and a definition is data
//! (decision 0003). What a host needs to run one is data too, and it is one
//! JSON document:
//!
//! ```json
//! {
//!   "loom": "runner",
//!   "port": 3002,
//!   "listen": "127.0.0.1",
//!   "upstreams": {
//!     "http://127.0.0.1:3000": { "lease": "queued" }
//!   },
//!   "notify": ["http://127.0.0.1:3000"],
//!   "data": "runner.journal",
//!   "poll": "1h",
//!   "leaves": {
//!     "work": {
//!       "command": "scripts/work",
//!       "limit": "10m",
//!       "results": { "worked": "reported", "work-failed": "failed" }
//!     }
//!   }
//! }
//! ```
//!
//! | key | what it says | when it is left out |
//! |---|---|---|
//! | `loom` | the definition: a built-in name (`dev`, `ci`, `runner`), or the path of a definition's JSON document | the host does not start |
//! | `port` | the port to serve on; 0 lets the system pick one | [`DEFAULT_PORT`] |
//! | `listen` | the address of the interface to listen on; `0.0.0.0` is every interface | [`DEFAULT_LISTEN`], loopback |
//! | `posted` | for each record type that may be posted, its entry state | every posted record is refused |
//! | `upstreams` | for the address of each loom to poll, each record type to ask it for and that type's entry state | none is polled |
//! | `data` | the file the loom's records are kept in | they are kept in memory |
//! | `notify` | the address of each downstream to notify when the loom has something new | none is notified |
//! | `poll` | how long between two polls of each upstream, or `"off"`: none is polled on a timer | [`DEFAULT_POLL`] |
//! | `leaves` | for each effect the host carries out, its leaf | no effect is carried out |
//!
//! **`LOOM-entry`.** A definition names its entry states and no upstream.
//! This document binds each source and record type to one of them: what is
//! posted, what each upstream hands over, and what each leaf gives as its result. There
//! is no default. A record from a source and of a type the document binds
//! to nothing is refused when it arrives, and a binding to a state the
//! definition does not name as an entry state stops the host starting. An
//! upstream is asked for the types bound for it and no other. So one
//! definition runs under two documents that differ only in their
//! addresses.
//!
//! **A notification.** `notify` lists downstreams: looms that have this one as an
//! upstream. When a step produced something to poll, the host tells each
//! that it has something new, and a host that is told polls this one then
//! ([`crate::weave`]). The address a notification says it is from is the one this
//! host serves at, so a downstream writes that same address under its
//! `upstreams`. A notification may be lost, and `poll` is what brings the record
//! then: with notifications it may be long, `"1h"`. With `"off"` nothing does.
//!
//! A leaf is what the host binds to an effect. Today there is one kind, a
//! command: `command` is the command line, run as [`crate::command`] says,
//! and `limit` how long it may run, [`DEFAULT_LIMIT`] when it is left out.
//! A leaf with no `command` has the one the definition's run carries, or
//! the file `leaves/<effect>` (decision 0017); an effect with no leaf here
//! is found the same way. A document is no longer needed for a command.
//! A leaf says its kind by the key it has, so another kind is another key.
//! A leaf's results are records that arrive. `results` binds a result to an
//! entry state, by the result's record type, where the result has a way of
//! its own to go; `<effect>-failed`, the result the host makes when the
//! command broke, is bound the same way. A result it binds to nothing,
//! the failure included, is still accepted: it is the input to the
//! record that asked, and it is not kept. A leaf that says `done` or
//! `failed`, as leaves once did, is refused: those keys are gone, and the
//! error lists `results` among the keys a leaf has.
//!
//! A length of time is a whole number and a unit, `ms`, `s`, `m`, `h` or
//! `d`. A path is read from the directory the host is started in, as a
//! command is run there. A built-in name is tried first: a definition file
//! called `dev` is written `./dev`.
//!
//! A key the document does not know is an error, here and in a leaf.
//!
//! **Loopback unless told.** A host listens on `127.0.0.1` unless `listen`
//! or `--listen` names another address. Anyone who can reach the port can
//! post a record, and so have a command run; who may send one is not
//! checked yet.
//!
//! The command line builds this same document from its flags, and a flag
//! given beside a document stands over what the document says
//! ([`HostDocument::over`]). No flag binds a source: `posted`, `upstreams`
//! and a leaf's `results` are said in a document only. So is
//! `notify`, and a `poll` that is off.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use loom_engine::define::read_duration;
use serde::{Deserialize, Deserializer};

use crate::command::{DEFAULT_LIMIT, Leaf, Leaves, Results};
use crate::domains;
use crate::weave::{DEFAULT_POLL, HostConfig, Poll, RunningLoom};
use loom_engine::construct::Binding;

/// The port a host serves on when it is told none.
pub const DEFAULT_PORT: u16 = 3000;

/// The address a host listens on when it is told none: loopback, so only
/// this machine can reach it.
pub const DEFAULT_LISTEN: &str = "127.0.0.1";

/// Read a length of time written as the document writes one, when it is
/// there.
fn deserialize_duration<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Duration>, D::Error> {
    let text = String::deserialize(deserializer)?;
    read_duration(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// Read how often upstreams are polled, when it is there: a length of time,
/// or `"off"`.
fn deserialize_poll<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Poll>, D::Error> {
    let text = String::deserialize(deserializer)?;
    Poll::read(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// A leaf as it is written: a command, its time limit when it says one,
/// and where its results are placed when it says.
///
/// A key it does not know is an error, and the error lists the keys it
/// has: a leaf that still says `done` or `failed` is told `results`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrittenLeaf {
    /// The command line, when the leaf names one. With none, the command
    /// is the `sh` the definition's run carries, or the file
    /// `leaves/<effect>` (decision 0017).
    #[serde(default)]
    pub command: Option<String>,
    /// How long the command may run, when the leaf says.
    #[serde(default, deserialize_with = "deserialize_duration")]
    pub limit: Option<Duration>,
    /// The entry state of each result that has a way of its own, by the
    /// result's record type, when the leaf says.
    #[serde(default)]
    pub results: Option<Results>,
}

/// An entry state for each record type, by the type's name.
pub type Bound = BTreeMap<String, String>;

/// What a host is told, as it was written: each thing is there or is not.
///
/// A document read from a file and the flags of a command line are both
/// one of these, so the two are laid one over the other before anything is
/// decided ([`over`](Self::over)), and what neither says is filled in last
/// ([`host`](Self::host)).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDocument {
    /// The definition: a built-in name or the path of a definition's
    /// document.
    #[serde(default)]
    pub loom: Option<String>,
    /// The port to serve on.
    #[serde(default)]
    pub port: Option<u16>,
    /// The address to listen on; left out, loopback.
    #[serde(default)]
    pub listen: Option<String>,
    /// The entry state of each record type that may be posted.
    #[serde(default)]
    pub posted: Option<Bound>,
    /// For each upstream, by its address, the entry state of each record
    /// type it is asked for.
    #[serde(default)]
    pub upstreams: Option<BTreeMap<String, Bound>>,
    /// The address of each downstream to notify.
    #[serde(default)]
    pub notify: Option<Vec<String>>,
    /// The file the loom's records are kept in.
    #[serde(default)]
    pub data: Option<PathBuf>,
    /// How long between two polls of each upstream, or that there is no
    /// regular poll.
    #[serde(default, deserialize_with = "deserialize_poll")]
    pub poll: Option<Poll>,
    /// The leaf for each effect, by the effect's name.
    #[serde(default)]
    pub leaves: BTreeMap<String, WrittenLeaf>,
    /// The directory the document is read from: the directory of its
    /// file, or, for a document not read from a file, the working
    /// directory, an empty path. None when there is no document, only the
    /// flags. A built-in definition's `leaves/` folder is here.
    #[serde(skip)]
    pub folder: Option<PathBuf>,
}

impl HostDocument {
    /// The document `json` writes.
    ///
    /// # Errors
    ///
    /// What is wrong and where: JSON that does not parse, a key the document
    /// does not know, a value of the wrong kind, a length of time that is
    /// not one.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut document: Self = serde_json::from_str(json)?;
        document.folder = Some(PathBuf::new());
        Ok(document)
    }

    /// The document in the file at `path`.
    ///
    /// # Errors
    ///
    /// An [`io::Error`] that names the file: it could not be read, or it is
    /// not a host document, as [`from_json`](Self::from_json) says.
    pub fn read(path: &Path) -> io::Result<Self> {
        let named = |error: &dyn std::fmt::Display| {
            io::Error::other(format!("host document {}: {error}", path.display()))
        };
        let json = std::fs::read_to_string(path).map_err(|error| named(&error))?;
        let mut document = Self::from_json(&json).map_err(|error| named(&error))?;
        document.folder = Some(path.parent().map(Path::to_path_buf).unwrap_or_default());
        Ok(document)
    }

    /// This document laid over `under`: what this one says stands, and what
    /// it does not say is `under`'s.
    ///
    /// What is posted is one thing said, and so are the upstreams and the
    /// downstreams to notify: this document's, when it has them, are the
    /// whole of them. The leaves are
    /// said effect by effect: a leaf here stands over `under`'s leaf for
    /// the same effect, and keeps that leaf's limit, and its `results`,
    /// when it says none of its own.
    #[must_use]
    pub fn over(self, under: Self) -> Self {
        let mut leaves = under.leaves;
        for (effect, mut leaf) in self.leaves {
            if let Some(under) = leaves.remove(&effect) {
                leaf.command = leaf.command.or(under.command);
                leaf.limit = leaf.limit.or(under.limit);
                leaf.results = leaf.results.or(under.results);
            }
            leaves.insert(effect, leaf);
        }
        Self {
            loom: self.loom.or(under.loom),
            port: self.port.or(under.port),
            listen: self.listen.or(under.listen),
            posted: self.posted.or(under.posted),
            upstreams: self.upstreams.or(under.upstreams),
            notify: self.notify.or(under.notify),
            data: self.data.or(under.data),
            poll: self.poll.or(under.poll),
            leaves,
            folder: self.folder.or(under.folder),
        }
    }

    /// What the host is told, with what the document leaves out filled in.
    ///
    /// # Errors
    ///
    /// The document names no loom: there is nothing to serve.
    pub fn host(self) -> Result<Host, String> {
        let Some(loom) = self.loom else {
            return Err(format!(
                "no loom selected: say which with \"loom\" in a host document or with --loom, one of {:?} or the path of a definition",
                domains::BUILT_IN
            ));
        };
        let leaves = self.leaves.into_iter().map(|(effect, written)| {
            let mut leaf = Leaf::unnamed();
            leaf.command = written.command;
            leaf.limit = written.limit.unwrap_or(DEFAULT_LIMIT);
            leaf.results = written.results.unwrap_or_default();
            (effect, leaf)
        });
        let posted = self.posted.unwrap_or_default();
        let mut bindings: Vec<Binding> = posted
            .into_iter()
            .map(|(record_type, state)| Binding::posted(record_type, state))
            .collect();
        for (address, bound) in self.upstreams.unwrap_or_default() {
            for (record_type, state) in bound {
                bindings.push(Binding::upstream(&address, record_type, state));
            }
        }
        Ok(Host {
            loom,
            port: self.port.unwrap_or(DEFAULT_PORT),
            listen: self.listen.unwrap_or_else(|| DEFAULT_LISTEN.to_string()),
            bindings,
            notify: self.notify.unwrap_or_default(),
            data: self.data,
            poll: self.poll.unwrap_or(Poll::Every(DEFAULT_POLL)),
            leaves: leaves.collect(),
            folder: self.folder,
        })
    }
}

/// Everything a host is told, settled: nothing is left to fill in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// The definition: a built-in name or the path of a definition's
    /// document.
    pub loom: String,
    /// The port to serve on; 0 lets the system pick one.
    pub port: u16,
    /// The address to listen on: [`DEFAULT_LISTEN`] unless the host was
    /// told another.
    pub listen: String,
    /// **`LOOM-entry`.** The entry state of each record type that may be
    /// posted, then of each type each upstream is asked for. What a leaf
    /// results is bound by the leaf.
    pub bindings: Vec<Binding>,
    /// The address of each downstream to notify.
    pub notify: Vec<String>,
    /// The file the loom's records are kept in; none keeps them in memory.
    pub data: Option<PathBuf>,
    /// How long between two polls of each upstream, or that there is no
    /// regular poll.
    pub poll: Poll,
    /// The leaf for each effect the host document gives one for.
    pub leaves: Leaves,
    /// The directory of the host document the host was told this from;
    /// none when it was told by flags alone. A built-in definition's
    /// `leaves/` folder is here, and a host with none looks in the
    /// directory it was started in; and a host with no host document places
    /// what is posted in the definition's one entry state.
    pub folder: Option<PathBuf>,
}

impl Host {
    /// Start the loom on the address the host was told to listen on, at
    /// its port: the manifest carries the address actually bound. A caller
    /// cannot name an interface the host was not told.
    ///
    /// # Errors
    ///
    /// An [`io::Error`] when the address cannot be bound, when the
    /// definition is neither built in nor a document that can be read, and
    /// as [`crate::weave::start`]: the definition is not a loom, an effect
    /// has no leaf, an upstream is not an address, the data file cannot be
    /// opened, a source is bound to a state the definition does not name as
    /// an entry state.
    pub async fn start(self) -> io::Result<RunningLoom> {
        let config = HostConfig {
            poll: self.poll,
            notify: self.notify,
            leaves: self.leaves,
            document: self.folder.is_some(),
            folder: self.folder,
        };
        domains::start_at(
            &self.loom,
            (self.listen.as_str(), self.port),
            self.data.as_deref(),
            &self.bindings,
            config,
        )
        .await
    }
}
