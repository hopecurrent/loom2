//! The host document: everything a host is told, as data.
//!
//! **`LOOM-host`.** A loom is its definition, and a definition is data
//! (decision 0003). What a host needs to run one is data too, and it is one
//! JSON document:
//!
//! ```json
//! {
//!   "loom": "examples/definitions/runner.json",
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
//! | `loom` | the definition: the path of a definition's JSON document | the host does not start |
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
//! and `limit` how long it may run, [`crate::command::DEFAULT_LIMIT`] when
//! it is left out. A leaf with no `command` has the one the definition's
//! run carries, or the file `leaves/<effect>` (decision 0017); an effect
//! with no leaf here is found the same way. A document is no longer
//! needed for a command.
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
//! command is run there. No host knows a definition by name: `loom` is
//! always a file.
//!
//! **The loom's name.** A definition has no name (decision 0020). The loom
//! is named where it is started: `--name`, or else the definition's file
//! name without `.json` ([`name_of`]). The manifest carries it.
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

use std::io;
use std::path::{Path, PathBuf};

use loom_engine::MemoryStore;
use loom_engine::construct::Binding;
use loom_engine::define::Definition;
use serde_json::Value;
use tokio::net::{TcpListener, ToSocketAddrs};

use crate::command::Leaves;
use crate::journal::Journal;
use crate::weave::{self, DEFAULT_POLL, HostConfig, Poll, RunningLoom};
pub use loom_engine::host::{Bound, HostDocument, WrittenLeaf};

/// The port a host serves on when it is told none.
pub const DEFAULT_PORT: u16 = 3000;

/// The address a host listens on when it is told none: loopback, so only
/// this machine can reach it.
pub const DEFAULT_LISTEN: &str = "127.0.0.1";

/// The document in the file at `path`.
///
/// # Errors
///
/// An [`io::Error`] that names the file: it could not be read, or it is
/// not a host document, as [`HostDocument::from_json`] says.
pub fn read(path: &Path) -> io::Result<HostDocument> {
    let named = |error: &dyn std::fmt::Display| {
        io::Error::other(format!("host document {}: {error}", path.display()))
    };
    let json = std::fs::read_to_string(path).map_err(|error| named(&error))?;
    let mut document = HostDocument::from_json(&json).map_err(|error| named(&error))?;
    document.folder = Some(path.parent().map(Path::to_path_buf).unwrap_or_default());
    Ok(document)
}

/// What the host is told, with what the document leaves out filled in.
///
/// # Errors
///
/// The document names no loom: there is nothing to serve.
pub fn settle(document: HostDocument) -> Result<Host, String> {
    let Some(loom) = document.loom else {
        return Err(
            "no loom selected: say which with \"loom\" in a host document or with --loom, the path of a definition"
                .to_string(),
        );
    };
    let leaves = document
        .leaves
        .into_iter()
        .map(|(effect, written)| (effect, written.leaf()));
    let posted = document.posted.unwrap_or_default();
    let mut bindings: Vec<Binding> = posted
        .into_iter()
        .map(|(record_type, state)| Binding::posted(record_type, state))
        .collect();
    for (address, bound) in document.upstreams.unwrap_or_default() {
        for (record_type, state) in bound {
            bindings.push(Binding::upstream(&address, record_type, state));
        }
    }
    Ok(Host {
        loom,
        name: None,
        port: document.port.unwrap_or(DEFAULT_PORT),
        listen: document
            .listen
            .unwrap_or_else(|| DEFAULT_LISTEN.to_string()),
        bindings,
        notify: document.notify.unwrap_or_default(),
        data: document.data,
        poll: document.poll.unwrap_or(Poll::Every(DEFAULT_POLL)),
        leaves: leaves.collect(),
        folder: document.folder,
    })
}

/// Everything a host is told, settled: nothing is left to fill in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// The definition: the path of a definition's document.
    pub loom: String,
    /// The loom's name, as `--name` gives it; none names it after its
    /// definition's file ([`name_of`]).
    pub name: Option<String>,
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
    /// none when it was told by flags alone. A host with no host document
    /// places what is posted in the definition's one entry state.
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
    /// definition is not a document that can be read, and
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
        let path = Path::new(&self.loom);
        let name = self.name.unwrap_or_else(|| name_of(path));
        let listener = TcpListener::bind((self.listen.as_str(), self.port)).await?;
        start_named(
            path,
            &name,
            listener,
            self.data.as_deref(),
            &self.bindings,
            config,
        )
    }
}

/// The name of a loom started from the definition at `path` with no name
/// of its own: the file's name without `.json`, so
/// `examples/definitions/dev.json` is `dev`.
#[must_use]
pub fn name_of(path: &Path) -> String {
    let file = path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    file.strip_suffix(".json").unwrap_or(&file).to_string()
}

/// The definition written in the JSON document at `path`.
///
/// # Errors
///
/// An [`io::Error`] that names the file: it could not be read, or it is not
/// a definition's document.
fn read_definition(path: &Path) -> io::Result<Definition> {
    let named = |error: &dyn std::fmt::Display| {
        io::Error::other(format!("definition {}: {error}", path.display()))
    };
    let json = std::fs::read_to_string(path).map_err(|error| named(&error))?;
    Definition::from_json(&json).map_err(|error| named(&error))
}

/// Start the loom whose definition is the JSON document at `path` on
/// `listener`, which is already bound, placing what arrives as `bindings`
/// say and polling every upstream they name. The loom is named after its
/// definition's file ([`name_of`]).
///
/// The loom's records are JSON: each is the JSON that arrived, a
/// `serde_json::Value` whose `state` field is its state. Nothing checks a
/// record's shape. A guard that reads a field the record does not have does
/// not pass.
///
/// With a `journal` the loom keeps its records in that file and carries on
/// from it when it starts again ([`Journal`]); with none it keeps them in
/// memory.
///
/// The definition's `leaves/` folder is beside its file: that is where the
/// host looks for an effect's command when the host document names none and
/// the run carries none (decision 0017).
///
/// # Errors
///
/// An [`io::Error`] when the definition's document cannot be read or is not
/// a loom, when the journal cannot be opened, and as [`weave::start`].
pub fn start_on(
    path: &Path,
    listener: TcpListener,
    journal: Option<&Path>,
    bindings: &[Binding],
    config: HostConfig,
) -> io::Result<RunningLoom> {
    start_named(path, &name_of(path), listener, journal, bindings, config)
}

/// Start the loom called `name` as [`start_on`] does.
fn start_named(
    path: &Path,
    name: &str,
    listener: TcpListener,
    journal: Option<&Path>,
    bindings: &[Binding],
    mut config: HostConfig,
) -> io::Result<RunningLoom> {
    let parts = read_definition(path)?
        .parts::<Value, _>(name)
        .map_err(|errors| weave::refused(&errors))?;
    config.folder = path.parent().map(Path::to_path_buf);
    match journal {
        Some(file) => weave::start(listener, parts, Journal::open(file)?, bindings, config),
        None => weave::start(listener, parts, MemoryStore::new(), bindings, config),
    }
}

/// Bind `address` and start the loom whose definition is the document at
/// `path` on it, as [`start_on`] does; port 0 picks a free port.
///
/// # Errors
///
/// As [`start_on`], and when the address cannot be bound.
pub async fn start_at(
    path: &Path,
    address: impl ToSocketAddrs,
    journal: Option<&Path>,
    bindings: &[Binding],
    config: HostConfig,
) -> io::Result<RunningLoom> {
    start_on(
        path,
        TcpListener::bind(address).await?,
        journal,
        bindings,
        config,
    )
}
