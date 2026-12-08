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
//!   "upstreams": ["http://127.0.0.1:3000"],
//!   "data": "runner.journal",
//!   "poll": "1s",
//!   "leaves": {
//!     "work": { "command": "scripts/work", "limit": "10m" }
//!   }
//! }
//! ```
//!
//! | key | what it says | when it is left out |
//! |---|---|---|
//! | `loom` | the definition: a built-in name (`dev`, `ci`, `runner`), or the path of a definition's JSON document | the host does not start |
//! | `port` | the port to serve on; 0 lets the system pick one | [`DEFAULT_PORT`] |
//! | `upstreams` | the address of each loom to poll | none is polled |
//! | `data` | the file the loom's records are kept in | they are kept in memory |
//! | `poll` | how long between two polls of each upstream | [`DEFAULT_POLL`] |
//! | `leaves` | for each effect the host carries out, its leaf | no effect is carried out |
//!
//! A leaf is what the host binds to an effect. Today there is one kind, a
//! command: `command` is the command line, run as [`crate::command`] says,
//! and `limit` how long it may run, [`DEFAULT_LIMIT`] when it is left out.
//! A leaf says its kind by the key it has, so another kind is another key.
//!
//! A length of time is a whole number and a unit, `ms`, `s`, `m`, `h` or
//! `d`. A path is read from the directory the host is started in, as a
//! command is run there. A built-in name is tried first: a definition file
//! called `dev` is written `./dev`.
//!
//! A key the document does not know is an error, here and in a leaf.
//!
//! The command line builds this same document from its flags, and a flag
//! given beside a document stands over what the document says
//! ([`HostDocument::over`]).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use loom_engine::define::read_duration;
use serde::{Deserialize, Deserializer};

use crate::command::{DEFAULT_LIMIT, Leaf, Leaves};
use crate::domains;
use crate::weave::{DEFAULT_POLL, HostConfig, RunningLoom};

/// The port a host serves on when it is told none.
pub const DEFAULT_PORT: u16 = 3000;

/// Read a length of time written as the document writes one, when it is
/// there.
fn span<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Duration>, D::Error> {
    let text = String::deserialize(deserializer)?;
    read_duration(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// A leaf as it is written: a command, and its time limit when it says one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrittenLeaf {
    /// The command line.
    pub command: String,
    /// How long the command may run, when the leaf says.
    #[serde(default, deserialize_with = "span")]
    pub limit: Option<Duration>,
}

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
    /// The address of each upstream.
    #[serde(default)]
    pub upstreams: Option<Vec<String>>,
    /// The file the loom's records are kept in.
    #[serde(default)]
    pub data: Option<PathBuf>,
    /// How long between two polls of each upstream.
    #[serde(default, deserialize_with = "span")]
    pub poll: Option<Duration>,
    /// The leaf for each effect, by the effect's name.
    #[serde(default)]
    pub leaves: BTreeMap<String, WrittenLeaf>,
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
        serde_json::from_str(json)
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
        Self::from_json(&json).map_err(|error| named(&error))
    }

    /// This document laid over `under`: what this one says stands, and what
    /// it does not say is `under`'s.
    ///
    /// The upstreams are one thing said: this document's list, when it has
    /// one, is the whole list. The leaves are said effect by effect: a leaf
    /// here stands over `under`'s leaf for the same effect, and keeps that
    /// leaf's limit when it says none of its own.
    #[must_use]
    pub fn over(self, under: Self) -> Self {
        let mut leaves = under.leaves;
        for (effect, mut leaf) in self.leaves {
            let said_under = leaves.get(&effect).and_then(|under| under.limit);
            leaf.limit = leaf.limit.or(said_under);
            leaves.insert(effect, leaf);
        }
        Self {
            loom: self.loom.or(under.loom),
            port: self.port.or(under.port),
            upstreams: self.upstreams.or(under.upstreams),
            data: self.data.or(under.data),
            poll: self.poll.or(under.poll),
            leaves,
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
        let leaves = self.leaves.into_iter().map(|(effect, leaf)| {
            let limit = leaf.limit.unwrap_or(DEFAULT_LIMIT);
            (effect, Leaf::command(leaf.command).limited(limit))
        });
        Ok(Host {
            loom,
            port: self.port.unwrap_or(DEFAULT_PORT),
            upstreams: self.upstreams.unwrap_or_default(),
            data: self.data,
            poll: self.poll.unwrap_or(DEFAULT_POLL),
            leaves: leaves.collect(),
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
    /// The address of each upstream.
    pub upstreams: Vec<String>,
    /// The file the loom's records are kept in; none keeps them in memory.
    pub data: Option<PathBuf>,
    /// How long between two polls of each upstream.
    pub poll: Duration,
    /// The leaf for each effect the host carries out.
    pub leaves: Leaves,
}

impl Host {
    /// Start the loom on `interface`, at the host's port: the manifest
    /// carries the address actually bound.
    ///
    /// # Errors
    ///
    /// An [`io::Error`] when the address cannot be bound, when the
    /// definition is neither built in nor a document that can be read, and
    /// as [`crate::weave::start`]: the definition is not a loom, an effect
    /// has no leaf, an upstream is not an address, the data file cannot be
    /// opened.
    pub async fn start(self, interface: &str) -> io::Result<RunningLoom> {
        let config = HostConfig {
            poll: self.poll,
            leaves: self.leaves,
        };
        domains::start_at(
            &self.loom,
            (interface, self.port),
            self.data.as_deref(),
            &self.upstreams,
            config,
        )
        .await
    }
}
