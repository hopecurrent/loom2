//! The threading: everything a host is told, as data.
//!
//! **`STOE-host`.** A loom is its weave, and a weave is data
//! (decision 0003). What a host needs to run one is data too, and it is one
//! JSON document:
//!
//! ```json
//! {
//!   "weave": "weaves/dev.sto.json",
//!   "port": 3000,
//!   "listen": "127.0.0.1",
//!   "data": "dev.journal",
//!   "leaves": {
//!     "work": { "command": "scripts/work", "limit": "10m" },
//!     "check": { "command": "scripts/check", "limit": "10m" }
//!   }
//! }
//! ```
//!
//! | key | what it says | when it is left out |
//! |---|---|---|
//! | `weave` | the weave: the path of a weave's JSON document, read from the document's own folder when it is relative ([`beside`]) | the host does not start |
//! | `port` | the port to serve on; 0 lets the system pick one | [`DEFAULT_PORT`] |
//! | `listen` | the address of the interface to listen on; `0.0.0.0` is every interface | [`DEFAULT_LISTEN`], loopback |
//! | `data` | the file the loom's records are kept in | they are kept in memory |
//! | `leaves` | for each effect the host carries out, its leaf | no effect is carried out |
//! | `token` | `{ "env": "NAME" }`: the variable holding the token every request but `GET /health` carries | the host is open, and says so on stderr |
//! | `adapters` | who is told each event: `{ "command": … }` or `{ "url": …, "headers": … }`, each with an optional `events` list ([`crate::events`]) | no event is said |
//! | `log_keep` | how much of the end of one command's stderr is kept, in the record's log and in the events: a whole number and `b`, `kb` or `mb`, as in `"8kb"` | 8 KB ([`stoe_engine::event::LOG_KEEP`]) |
//! | `image` | the image every command of the weave is run in, as `docker run` takes it: each command runs in a new container of it ([`crate::command`]) | each command runs on the machine itself |
//! | `variables` | the names of the variables a command's container is handed, with `image`: each one set here is passed as `docker run -e NAME`, its value never on a command line ([`crate::command`]) | a container is handed no variable |
//!
//! **`STOE-entry`.** A weave names its start, and this document says
//! nothing of where a record is placed. **`STOE-start`.** A posted record
//! sent to no state is placed at the start when it arrives. No upstream is
//! polled (decision 0019).
//!
//! A leaf is what the host binds to a name a state's command line may be:
//! `command` is the command line, run as [`crate::command`] says, and
//! `limit` how long it may run, [`crate::command::DEFAULT_LIMIT`] when it
//! is left out. A leaf with no `command` keeps its limit, and its command
//! is the file `leaves/<line>`, or the line itself (decision 0017); a line
//! with no leaf here is found the same way. A document is no longer needed
//! for a command. A name that is in neither, or a file there that cannot
//! be run, refuses the start ([`start_on`]). A leaf that says `done`, `failed` or `results`, as leaves
//! once did, is refused: those keys are gone, and the error lists the keys
//! a leaf has.
//!
//! A length of time is a whole number and a unit, `ms`, `s`, `m`, `h` or
//! `d`. A relative `weave` in a document's file is read from that file's
//! folder, wherever the host is started, as the weave's `leaves/`
//! folder is found beside the weave; an absolute one is as written.
//! `--weave`, or a weave given as the one argument, is read from the
//! directory the host is started in, as any path typed on a command line
//! is. Every other path, `data` among them, is read from the directory the
//! host is started in, and a command is run there. No host knows a
//! weave by name: `weave` is always a file.
//!
//! **The loom's name.** A weave has no name (decision 0020). The loom
//! is named where it is started: `--name`, or else the weave's file
//! name without `.sto.json` or `.json` ([`name_of`]). The manifest
//! carries it.
//!
//! A key the document does not know is an error, here and in a leaf.
//!
//! **Loopback unless told.** A host listens on `127.0.0.1` unless `listen`
//! or `--listen` names another address. With no `token`, anyone who can
//! reach the port can post a record, and so have a command run. With one,
//! a request without `Authorization: Bearer <token>` is answered 401 and
//! nothing else is done (decision 0025, point 9). A variable `token` names
//! that is not set stops the host from starting.
//!
//! The command line builds this same document from its flags, and a flag
//! given beside a document stands over what the document says
//! ([`Threading::over`]).

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;
use stoe_engine::MemoryStore;
use stoe_engine::define::Weave;
use stoe_engine::serve::sha256;
use tokio::net::{TcpListener, ToSocketAddrs};

use crate::command::{self, Leaves};
use crate::events;
use crate::journal::Journal;
use crate::loom::{self, HostConfig, RunningLoom};
pub use stoe_engine::host::{FromEnv, Threading, Token, WrittenLeaf};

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
/// not a threading, as [`Threading::from_json`] says.
pub fn read(path: &Path) -> io::Result<Threading> {
    let named = |error: &dyn std::fmt::Display| {
        io::Error::other(format!("threading {}: {error}", path.display()))
    };
    let json = std::fs::read_to_string(path).map_err(|error| named(&error))?;
    let document = Threading::from_json(&json).map_err(|error| named(&error))?;
    Ok(beside(document, path))
}

/// `document`, as read from the file at `path`: its folder is the file's,
/// and a relative `weave` is that folder joined to it, so the weave is
/// found beside the document wherever the host is started. An absolute
/// `weave` is kept as written.
///
/// [`read`] reads a document through this, and so do `sto check --host`
/// and `sto dash`, so the three find the same weave.
pub fn beside(mut document: Threading, path: &Path) -> Threading {
    let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
    document.weave = document
        .weave
        .map(|weave| folder.join(weave).to_string_lossy().into_owned());
    document.folder = Some(folder);
    document
}

/// What the host is told, with what the document leaves out filled in.
///
/// # Errors
///
/// The document names no weave: there is nothing to serve.
pub fn settle(document: Threading) -> Result<Host, String> {
    settle_with(document, |name| std::env::var(name).ok())
}

/// [`settle`], with each environment variable the document names read by
/// `lookup`.
///
/// # Errors
///
/// As [`settle`], and the document names a variable, for its token or an
/// adapter's header, that `lookup`
/// finds no value in.
pub fn settle_with(
    document: Threading,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<Host, String> {
    let log_keep = document.log_keep();
    let token = document
        .token
        .as_ref()
        .map(|named| named.read(&lookup))
        .transpose()?;
    let adapters = document
        .adapters
        .into_iter()
        .map(|written| events::Adapter::settle(written, &lookup))
        .collect::<Result<_, _>>()?;
    let Some(weave) = document.weave else {
        return Err(
            "no weave selected: say which with \"weave\" in a threading or with --weave, the path of a weave"
                .to_string(),
        );
    };
    let leaves = document
        .leaves
        .into_iter()
        .map(|(effect, written)| (effect, written.leaf()));
    Ok(Host {
        weave,
        name: None,
        port: document.port.unwrap_or(DEFAULT_PORT),
        listen: document
            .listen
            .unwrap_or_else(|| DEFAULT_LISTEN.to_string()),
        data: document.data,
        leaves: leaves.collect(),
        folder: document.folder,
        token,
        adapters,
        log_keep,
        image: document.image,
        variables: document.variables,
    })
}

/// Everything a host is told, settled: nothing is left to fill in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// The weave: the path of a weave's document.
    pub weave: String,
    /// The loom's name, as `--name` gives it; none names it after its
    /// weave's file ([`name_of`]).
    pub name: Option<String>,
    /// The port to serve on; 0 lets the system pick one.
    pub port: u16,
    /// The address to listen on: [`DEFAULT_LISTEN`] unless the host was
    /// told another.
    pub listen: String,
    /// The file the loom's records are kept in; none keeps them in memory.
    pub data: Option<PathBuf>,
    /// The leaf for each effect the threading gives one for.
    pub leaves: Leaves,
    /// The directory of the threading the host was told this from;
    /// none when it was told by flags alone.
    pub folder: Option<PathBuf>,
    /// The token every request but `GET /health` must carry, read from the
    /// variable the document's `token` names; none serves every request.
    pub token: Option<Token>,
    /// Who is told each event, each header's variable read.
    pub adapters: Vec<events::Adapter>,
    /// How much of the end of one command's stderr is kept, in bytes, in
    /// the record's log and in the events.
    pub log_keep: usize,
    /// The image every command is run in, a new container of it for each;
    /// none runs each command on the machine itself.
    pub image: Option<String>,
    /// The variables a command's container is handed, by name, each one
    /// that is set; nothing without an image.
    pub variables: Vec<String>,
}

impl Host {
    /// Start the loom on the address the host was told to listen on, at
    /// its port: the manifest carries the address actually bound. A caller
    /// cannot name an interface the host was not told.
    ///
    /// # Errors
    ///
    /// An [`io::Error`] when the address cannot be bound, when the
    /// weave is not a document that can be read, and
    /// as [`crate::loom::start`]: the weave is not a loom, an effect
    /// has no leaf, the data file cannot be
    /// opened.
    pub async fn start(self) -> io::Result<RunningLoom> {
        if self.token.is_none() {
            eprintln!(
                "sto: no token is set: this loom is open, and serves anyone who can reach {}:{}",
                self.listen, self.port
            );
        }
        let config = HostConfig {
            leaves: self.leaves,
            folder: self.folder,
            token: self.token,
            adapters: self.adapters,
            log_keep: Some(self.log_keep),
            weave_sha256: None,
            image: self.image,
            variables: self.variables,
        };
        let path = Path::new(&self.weave);
        let name = self.name.unwrap_or_else(|| name_of(path));
        let listener = TcpListener::bind((self.listen.as_str(), self.port)).await?;
        start_named(path, &name, listener, self.data.as_deref(), config)
    }
}

/// The name of a loom started from the weave at `path` with no name
/// of its own: the file's name without `.sto.json` (decision 0026, point
/// 8), or else without `.json`, so `examples/weaves/dev.sto.json` and
/// `weaves/dev.json` are both `dev`. A file with any other name is the
/// loom's name as it is.
#[must_use]
pub fn name_of(path: &Path) -> String {
    let file = path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    file.strip_suffix(".sto.json")
        .or_else(|| file.strip_suffix(".json"))
        .unwrap_or(&file)
        .to_string()
}

/// The weave written in the JSON document at `path`, and the SHA-256
/// of the document's bytes.
///
/// # Errors
///
/// An [`io::Error`] that names the file: it could not be read, or it is not
/// a weave's document.
fn read_weave(path: &Path) -> io::Result<(Weave, String)> {
    let named = |error: &dyn std::fmt::Display| {
        io::Error::other(format!("weave {}: {error}", path.display()))
    };
    let bytes = std::fs::read(path).map_err(|error| named(&error))?;
    let json = String::from_utf8(bytes).map_err(|error| named(&error))?;
    let weave = Weave::from_json(&json).map_err(|error| named(&error))?;
    Ok((weave, sha256(json.as_bytes())))
}

/// Start the loom whose weave is the JSON document at `path` on
/// `listener`, which is already bound. The loom is named after its
/// weave's file ([`name_of`]).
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
/// The weave's `leaves/` folder is beside its file: that is where the
/// host looks for an effect's command when the threading names none and
/// the run carries none (decision 0017).
///
/// **`STOE-command`.** A command that would be run as a file, in that
/// folder or at a path a list names, is looked for before the loom starts:
/// one that is not there or cannot be run is refused, as
/// [`command::missing`] says, and the loom does not start.
///
/// # Errors
///
/// An [`io::Error`] when the weave's document cannot be read or is not
/// a loom, when a command it names is missing, when the journal cannot be
/// opened, and as [`loom::start`].
pub fn start_on(
    path: &Path,
    listener: TcpListener,
    journal: Option<&Path>,
    config: HostConfig,
) -> io::Result<RunningLoom> {
    start_named(path, &name_of(path), listener, journal, config)
}

/// Start the loom called `name` as [`start_on`] does.
fn start_named(
    path: &Path,
    name: &str,
    listener: TcpListener,
    journal: Option<&Path>,
    mut config: HostConfig,
) -> io::Result<RunningLoom> {
    let (weave, sha256) = read_weave(path)?;
    let parts = weave
        .parts::<Value, _>(name)
        .map_err(|errors| loom::refused(&errors))?;
    config.weave_sha256 = Some(sha256);
    config.folder = path.parent().map(Path::to_path_buf);
    let folder = config.folder.clone().unwrap_or_default();
    let missing = command::missing(&config.leaves, &parts.commands, &folder);
    if !missing.is_empty() {
        return Err(io::Error::other(format!(
            "weave {}: {}",
            path.display(),
            missing.join("; ")
        )));
    }
    match journal {
        Some(file) => loom::start(listener, parts, Journal::open(file)?, config),
        None => loom::start(listener, parts, MemoryStore::new(), config),
    }
}

/// Bind `address` and start the loom whose weave is the document at
/// `path` on it, as [`start_on`] does; port 0 picks a free port.
///
/// # Errors
///
/// As [`start_on`], and when the address cannot be bound.
pub async fn start_at(
    path: &Path,
    address: impl ToSocketAddrs,
    journal: Option<&Path>,
    config: HostConfig,
) -> io::Result<RunningLoom> {
    start_on(path, TcpListener::bind(address).await?, journal, config)
}
