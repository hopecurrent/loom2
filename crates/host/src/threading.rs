//! What every host is told, whichever host it is.
//!
//! **`STOL-host`.** A native host and a Worker run one engine, and each is
//! told the same things, in the same threading ([`Threading`]):
//! which command a state's line names, how long a command may run, how
//! long to wait before a store is tried again. They are written here once. What a host does
//! with them, a process group or a container, a listener or an alarm, is
//! the host's own.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Deserializer};

use stol_engine::define::read_duration;

use stol_engine::Line;

use crate::event::{self, Event, Kind, LOG_KEEP};

/// How long a command may run when its leaf writes no limit: thirty minutes.
///
/// It is as long as the runner example waits for its work before it gives
/// the lease up, so a host that is told no limit kills no command a
/// weave is still waiting for.
pub const DEFAULT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// How long a host waits before it calls `step` again after its store
/// failed, in milliseconds.
pub const RETRY_MS: u64 = 1_000;

/// A leaf: what a host binds to a name a state's command line may be. It
/// is a command, and how long the command may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// The command line, run with `sh -c`. None when the threading
    /// names none: the file in the leaves folder, or the line itself, is
    /// the command then ([`Leaves::for_line`]).
    pub command: Option<String>,
    /// How long the command may run before it is killed.
    pub limit: Duration,
}

impl Leaf {
    /// The leaf that runs `command`, for no longer than [`DEFAULT_LIMIT`].
    #[must_use]
    pub fn command(command: impl Into<String>) -> Self {
        Self {
            command: Some(command.into()),
            limit: DEFAULT_LIMIT,
        }
    }

    /// The leaf that names no command, for no longer than
    /// [`DEFAULT_LIMIT`]: its command is the file in the leaves folder, or
    /// the line itself.
    #[must_use]
    pub const fn unnamed() -> Self {
        Self {
            command: None,
            limit: DEFAULT_LIMIT,
        }
    }

    /// The same leaf, its command run for no longer than `limit`.
    #[must_use]
    pub const fn limited(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }
}

/// Read a length of time written as a weave writes one, when it is
/// there.
fn deserialize_duration<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Duration>, D::Error> {
    let text = String::deserialize(deserializer)?;
    read_duration(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// The units a size is written in, as a threading writes one, and each
/// one's length in bytes.
const SIZE_UNITS: [(&str, usize); 3] = [("b", 1), ("kb", 1024), ("mb", 1024 * 1024)];

/// Read a size as a threading writes one: a whole number and a unit, `b`,
/// `kb` or `mb`, as in `"8kb"`. A kilobyte is 1024 bytes.
fn read_size(text: &str) -> Result<usize, String> {
    let expected =
        || format!("a size is a whole number and b, kb or mb, as in \"8kb\", not {text:?}");
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let (number, unit) = text.split_at(digits);
    let number: usize = number.parse().map_err(|_| expected())?;
    let (_, length) = SIZE_UNITS
        .iter()
        .find(|(name, _)| *name == unit)
        .ok_or_else(expected)?;
    Ok(number.saturating_mul(*length))
}

/// Read a size written as a threading writes one, when it is there.
fn deserialize_size<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<usize>, D::Error> {
    let text = String::deserialize(deserializer)?;
    read_size(&text).map(Some).map_err(serde::de::Error::custom)
}

/// Read the value under `$schema` as a string, and set it aside.
fn deserialize_schema<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Infallible>, D::Error> {
    String::deserialize(deserializer).map(|_| None)
}

/// Whether `name` is a variable's name: a letter or `_`, then letters,
/// digits and `_`.
fn is_variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Read the names of variables, refusing the first that is not one.
fn deserialize_variables<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    let names = Vec::<String>::deserialize(deserializer)?;
    match names.iter().find(|name| !is_variable(name)) {
        Some(name) => Err(serde::de::Error::custom(format!(
            "{name:?} is not a variable's name: a letter or `_`, then letters, digits and `_`"
        ))),
        None => Ok(names),
    }
}

/// A leaf as it is written: a command, and its time limit when it says
/// one.
///
/// A key it does not know is an error, and the error lists the keys it
/// has: a leaf that still says `done`, `failed` or `results` is told
/// `command` and `limit`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrittenLeaf {
    /// The command line, when the leaf names one. With none, the command
    /// is the file `leaves/<line>`, or the line itself (decision 0017).
    #[serde(default)]
    pub command: Option<String>,
    /// How long the command may run, when the leaf says.
    #[serde(default, deserialize_with = "deserialize_duration")]
    pub limit: Option<Duration>,
}

impl WrittenLeaf {
    /// The leaf this writes: [`DEFAULT_LIMIT`] when it says no limit.
    #[must_use]
    pub fn leaf(self) -> Leaf {
        Leaf {
            command: self.command,
            limit: self.limit.unwrap_or(DEFAULT_LIMIT),
        }
    }
}

/// The leaf for each name a state's command line may be: what a host is
/// told of its commands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Leaves(BTreeMap<String, Leaf>);

impl Leaves {
    /// No leaf: every line is run as the file or the line itself.
    #[must_use]
    pub const fn none() -> Self {
        Self(BTreeMap::new())
    }

    /// The same leaves, and `command` for the name `name`, with
    /// [`DEFAULT_LIMIT`]. The first leaf given for a name is the one used.
    #[must_use]
    pub fn with(self, name: impl Into<String>, command: impl Into<String>) -> Self {
        self.bound(name, Leaf::command(command))
    }

    /// The same leaves, and `leaf` for the name `name`. The first leaf
    /// given for a name is the one used.
    #[must_use]
    pub fn bound(mut self, name: impl Into<String>, leaf: Leaf) -> Self {
        self.0.entry(name.into()).or_insert(leaf);
        self
    }

    /// Each name a leaf is given for, in name order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// The leaf given for the name `name`, when one was.
    #[must_use]
    pub fn of(&self, name: &str) -> Option<&Leaf> {
        self.0.get(name)
    }

    /// **`STOL-command`.** The leaf that runs a state's command, `line`
    /// (R8, decision 0017): the first of
    ///
    /// 1. the leaf these give for `line` as a name, when it names a
    ///    command, as the threading or `--run` wrote it;
    /// 2. what `file` gives for `line`, when `line` is a name: the host's
    ///    own way to run the file `leaves/<line>` beside the weave;
    /// 3. `line` itself, as a command line.
    ///
    /// A line is a name when it is not empty, holds no `/` and no white
    /// space, and is not `.` or `..`: `./check` is a command line, and is
    /// never looked up in the leaves folder. Its limit is the limit of the
    /// leaf these give for `line`, [`DEFAULT_LIMIT`] when they give none,
    /// whichever of the three the command is.
    #[must_use]
    pub fn for_line(&self, line: &str, file: impl Fn(&str) -> Option<String>) -> Leaf {
        let given = self.of(line);
        let limit = given.map_or(DEFAULT_LIMIT, |leaf| leaf.limit);
        let command = given
            .and_then(|leaf| leaf.command.clone())
            .or_else(|| is_name(line).then(|| file(line)).flatten())
            .unwrap_or_else(|| line.to_string());
        Leaf::command(command).limited(limit)
    }

    /// **`STOL-command`.** The state's command `line` as it is run, and
    /// its limit, `file` the host's own way to find the file
    /// `leaves/<name>` beside the weave, as [`Leaves::for_line`] takes it.
    ///
    /// - A string is found as [`Leaves::for_line`] finds it, and run with
    ///   `sh -c`: a file `file` gives is quoted as one word.
    /// - A list is the program and each argument, and is never handed to
    ///   `sh -c` as it is. Its first item is looked up as a string is:
    ///   when these give a command for it, the list is `sh`, `-c`, that
    ///   command followed by `"$@"`, the first item, and then the rest, so
    ///   the rest are that command's arguments, split and quoted by
    ///   nothing; else the file `file` gives, the rest its arguments; else
    ///   the list as it is.
    ///
    /// The limit is that of the leaf for the line, or the first item,
    /// whichever the command is.
    #[must_use]
    pub fn found(&self, line: Line, file: impl Fn(&str) -> Option<String>) -> (Line, Duration) {
        match line {
            Line::String(line) => {
                let leaf = self.for_line(&line, |name| {
                    file(name).map(|path| format!("'{}'", path.replace('\'', "'\\''")))
                });
                (Line::String(leaf.command.unwrap_or(line)), leaf.limit)
            }
            Line::List(list) => {
                let Some((first, arguments)) = list.split_first() else {
                    return (Line::List(list), DEFAULT_LIMIT);
                };
                let leaf = self.for_line(first, file);
                let given = self.of(first).and_then(|given| given.command.as_ref());
                let mut run = match (given, leaf.command) {
                    (Some(command), _) => vec![
                        "sh".to_string(),
                        "-c".to_string(),
                        format!("{command} \"$@\""),
                        first.clone(),
                    ],
                    (None, program) => vec![program.unwrap_or_else(|| first.clone())],
                };
                run.extend(arguments.iter().cloned());
                (Line::List(run), leaf.limit)
            }
        }
    }
}

/// **`STOL-worker-requests`** (decision 0045). Why a place that makes
/// requests and runs no command, a Worker, does not start a weave: each
/// state of `commands`, the weave's commands, whose leaf is a command, by
/// the state, its verb and its command's name, in order. `None` when there
/// is none.
///
/// A state's leaf is a command or a request (decision 0036, point 8). No
/// leaf is a request until plan item 29.1 is built, so today every state
/// with a command is listed, and such a place runs only a weave with no
/// command.
#[must_use]
pub fn commands_refused(commands: &[stol_engine::Command]) -> Option<String> {
    let mut states: Vec<String> = commands
        .iter()
        .map(|command| {
            let verb = match command.verb {
                stol_engine::Verb::Run => "run",
                stol_engine::Verb::Take => "take",
                stol_engine::Verb::Query => "query",
            };
            let name = match &command.line {
                Line::String(line) => line.as_str(),
                Line::List(list) => list.first().map_or("", String::as_str),
            };
            let name = serde_json::to_string(name).unwrap_or_default();
            format!("{}: {verb} {name}", command.state)
        })
        .collect();
    if states.is_empty() {
        return None;
    }
    states.sort();
    Some(format!(
        "a Worker makes requests and runs no command, and these calls of the weave are commands: {}. \
         Deploy this weave to a place that runs commands: a container or a laptop",
        states.join(", ")
    ))
}

/// Whether `line` is a name a command may be looked up by: not empty, no
/// `/` and no white space in it, and not `.` or `..`.
fn is_name(line: &str) -> bool {
    !line.is_empty()
        && line != "."
        && line != ".."
        && !line.contains(|c: char| c == '/' || c.is_whitespace())
}

impl FromIterator<(String, Leaf)> for Leaves {
    /// The leaves `pairs` give; the first leaf given for a name is the
    /// one used.
    fn from_iter<I: IntoIterator<Item = (String, Leaf)>>(pairs: I) -> Self {
        pairs
            .into_iter()
            .fold(Self::none(), |leaves, (name, leaf)| {
                leaves.bound(name, leaf)
            })
    }
}

/// What a host is told, as it was written: each thing is there or is not.
///
/// A document read from a file and the flags of a command line are both
/// one of these, so the two are laid one over the other before anything is
/// decided ([`over`](Self::over)), and what neither says is filled in last,
/// by the host that reads it.
///
/// **`STOL-host`.** A key it does not have, at the top, in a leaf or in
/// the token, is a read error on both hosts, which both read it here: the
/// error names the key and lists every key that is read there. A key
/// added here is added to that list by itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Threading {
    /// The weave: the path of a weave's document. Written in a
    /// document's file, a relative path is read from that file's folder;
    /// given by `--weave`, from the directory the host is started in. A
    /// document built by [`Threading::from_json`] keeps it as written.
    #[serde(default)]
    pub weave: Option<String>,
    /// The port to serve on.
    #[serde(default)]
    pub port: Option<u16>,
    /// The address to listen on; left out, loopback.
    #[serde(default)]
    pub listen: Option<String>,
    /// The file the stol's records are kept in.
    #[serde(default)]
    pub data: Option<PathBuf>,
    /// The leaf for each name a state's command line may be.
    #[serde(default)]
    pub leaves: BTreeMap<String, WrittenLeaf>,
    /// The environment variable that holds the token every request must
    /// carry (decision 0025, point 9); left out, the host is open.
    #[serde(default)]
    pub token: Option<FromEnv>,
    /// Who is told each event the host says (decision 0025, point 2): none
    /// when it lists none.
    #[serde(default)]
    pub adapters: Vec<Adapter>,
    /// How much of the end of one command's stderr is kept, in bytes, in
    /// the record's log and in the events (decision 0025, point 5): a size
    /// such as `"8kb"`. None when it says nothing: [`LOG_KEEP`], as
    /// [`Threading::log_keep`] says.
    #[serde(default, deserialize_with = "deserialize_size")]
    pub log_keep: Option<usize>,
    /// The image every command of the weave is run in, an image reference
    /// as `docker run` takes it (decision 0029, points 1 and 2): on the
    /// laptop host each command is run in a new container of it. None when
    /// it says nothing: the commands run on the machine itself. The Worker
    /// reads it and does nothing with it: it runs no command (decision
    /// 0045).
    #[serde(default)]
    pub image: Option<String>,
    /// The environment variables a command's container is handed, by name
    /// (decision 0031, point 4): with `image`, on the laptop host, each one
    /// that is set in the host's environment is passed to `docker run` as
    /// `-e NAME`, so its value is never on a command line. Without `image`
    /// it changes nothing: a command is the host's child and has its whole
    /// environment. Each is a variable's name, a letter or `_` and then
    /// letters, digits and `_`; anything else is a read error that says
    /// which. The Worker reads it and does nothing with it: it runs no
    /// command (decision 0045).
    #[serde(default, deserialize_with = "deserialize_variables")]
    pub variables: Vec<String>,
    /// The key the weave was named under before the sweep of names
    /// (decision 0025, point 13): known, so that it is refused in words.
    /// A document that is read never holds it.
    #[serde(default, rename = "loom", deserialize_with = "no_loom")]
    pub old_loom: Option<Infallible>,
    /// The key the weave was named under from the sweep of names to the
    /// last sweep (decision 0030): known, so that it is refused in words.
    /// A document that is read never holds it.
    #[serde(default, rename = "draft", deserialize_with = "no_draft")]
    pub old_draft: Option<Infallible>,
    /// Where an editor finds the threading's JSON Schema, by the key JSON
    /// Schema names for it (decision 0032): a string, read and set aside,
    /// so a document that is read never holds it. Any other value, `null`
    /// too, is a read error at its place.
    #[serde(default, rename = "$schema", deserialize_with = "deserialize_schema")]
    pub schema: Option<Infallible>,
    /// The directory the document is read from: the directory of its
    /// file, or, for a document not read from a file, the working
    /// directory, an empty path. None when there is no document, only the
    /// flags.
    #[serde(skip)]
    pub folder: Option<PathBuf>,
}

impl Threading {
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

    /// This document laid over `under`: what this one says stands, and what
    /// it does not say is `under`'s. A document that lists adapters, or
    /// variables, stands over one that lists none or others.
    ///
    /// The leaves are said name by name: a leaf here stands
    /// over `under`'s leaf for the same name, and keeps that leaf's command
    /// and limit when it says none of its own.
    #[must_use]
    pub fn over(self, under: Self) -> Self {
        let mut leaves = under.leaves;
        for (name, mut leaf) in self.leaves {
            if let Some(under) = leaves.remove(&name) {
                leaf.command = leaf.command.or(under.command);
                leaf.limit = leaf.limit.or(under.limit);
            }
            leaves.insert(name, leaf);
        }
        Self {
            weave: self.weave.or(under.weave),
            port: self.port.or(under.port),
            listen: self.listen.or(under.listen),
            data: self.data.or(under.data),
            leaves,
            token: self.token.or(under.token),
            adapters: if self.adapters.is_empty() {
                under.adapters
            } else {
                self.adapters
            },
            log_keep: self.log_keep.or(under.log_keep),
            image: self.image.or(under.image),
            variables: if self.variables.is_empty() {
                under.variables
            } else {
                self.variables
            },
            old_loom: None,
            old_draft: None,
            schema: None,
            folder: self.folder.or(under.folder),
        }
    }

    /// How much of the end of one command's stderr is kept, in bytes: what
    /// the document says, [`LOG_KEEP`] when it says nothing.
    #[must_use]
    pub fn log_keep(&self) -> usize {
        self.log_keep.unwrap_or(LOG_KEEP)
    }
}

/// The value under `loom`, refused: the key is `weave` now.
fn no_loom<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Infallible>, D::Error> {
    refused("loom", deserializer)
}

/// The value under `draft`, refused: the key is `weave` now.
fn no_draft<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Infallible>, D::Error> {
    refused("draft", deserializer)
}

/// The value under `key`, an old name of `weave`, refused in words that
/// say what to write.
fn refused<'de, D: Deserializer<'de>>(
    key: &str,
    deserializer: D,
) -> Result<Option<Infallible>, D::Error> {
    let written = serde_json::Value::deserialize(deserializer)?;
    let weave = written.as_str().unwrap_or("<weave>.json");
    Err(serde::de::Error::custom(format!(
        "`{key}` is not read: a threading names its weave with `weave`, as in \"weave\": {weave:?}"
    )))
}

/// A secret, named where a threading needs one: the environment variable
/// that holds it, `{ "env": "NAME" }`. A secret is never written in a
/// threading itself (decision 0025).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FromEnv {
    /// The name of the environment variable.
    pub env: String,
}

impl FromEnv {
    /// The secret, as `lookup` reads the variable.
    ///
    /// # Errors
    ///
    /// The variable is not set, or is set to nothing: a secret named and
    /// not there is never read as no secret.
    pub fn read(&self, lookup: impl Fn(&str) -> Option<String>) -> Result<Token, String> {
        self.value(lookup, "the token").map(Token)
    }

    /// The secret, as `lookup` reads the variable, for `what` to be read
    /// from.
    ///
    /// # Errors
    ///
    /// The variable is not set, or is set to nothing, said with `what`.
    pub fn value(
        &self,
        lookup: impl Fn(&str) -> Option<String>,
        what: &str,
    ) -> Result<String, String> {
        match lookup(&self.env) {
            Some(value) if !value.is_empty() => Ok(value),
            _ => Err(format!(
                "the environment variable {} is not set, and {what} is read from it",
                self.env
            )),
        }
    }
}

/// **Decision 0025, point 2, and `STOL-hears`.** One adapter a threading
/// lists, and what it hears (decision 0046): it is told only those events.
///
/// ```json
/// { "command": "adapters/append-to-file", "hears": ["trace"] }
/// { "url": "https://…", "headers": { "X-Key": { "env": "KEY" } },
///   "hears": ["stol.record.moved", "answered"] }
/// { "url": { "env": "CLICKHOUSE_URL" }, "hears": ["trace"] }
/// ```
///
/// An adapter is a `command` or a `url`, never both and never neither; only
/// a `url` has `headers`; `hears` is required and not empty, each name in
/// it `trace`, one of the six types, or a name the weave says ([`Heard`]).
/// `events`, which said the types before decision 0046, is refused.
/// A `url` is the address, or the variable that holds it (decision 0031,
/// point 2): an address read from a variable is never said, its variable's
/// name is ([`Adapter::label`]).
/// Anything else is an error in words when the threading is read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "WrittenAdapter")]
pub struct Adapter {
    /// Where the event goes.
    pub to: AdapterTo,
    /// What it hears, in the order written: never empty.
    pub hears: Vec<Heard>,
}

/// **`STOL-hears`.** One name an adapter hears (decision 0046, points 6, 7
/// and 12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// `trace`: the six events the stol itself says of a record.
    Trace,
    /// One of the six, by its type, as `stol.record.moved`.
    Kind(Kind),
    /// A name a way out of the weave says.
    Say(String),
}

impl Heard {
    /// The name as the threading writes it.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Trace => TRACE,
            Self::Kind(kind) => kind.type_name(),
            Self::Say(name) => name,
        }
    }

    /// Whether `event` is one this name hears.
    #[must_use]
    pub fn hears(&self, event: &Event) -> bool {
        match self {
            Self::Trace => event.kind != Kind::Said,
            Self::Kind(kind) => event.kind == *kind,
            Self::Say(name) => {
                event.kind == Kind::Said && event.data.say.as_deref() == Some(name.as_str())
            }
        }
    }
}

/// The name the six are heard by.
const TRACE: &str = stol_engine::define::TRACE;

/// Where an adapter's events go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterTo {
    /// A command line, run with `sh -c`, handed each event on its stdin.
    Command(String),
    /// An address each event is posted to, with these headers.
    Url {
        /// The address, or the variable that holds it.
        url: UrlValue,
        /// Each header's name, and its value or the variable that holds it.
        headers: BTreeMap<String, HeaderValue>,
    },
}

/// A header's value as a threading writes it: the value, or the
/// environment variable that holds it, `{ "env": "NAME" }`, for a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderValue {
    /// The value, written in the threading.
    Text(String),
    /// The variable that holds the value.
    Env(FromEnv),
}

/// An adapter's address as a threading writes it: the address, or the
/// environment variable that holds it, `{ "env": "NAME" }` (decision 0031,
/// point 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlValue {
    /// The address, written in the threading.
    Text(String),
    /// The variable that holds the address.
    Env(FromEnv),
}

impl Adapter {
    /// What a host calls the adapter when it says one: its command line;
    /// an address written out, up to its query, which may be long or hold
    /// a key; an address read from a variable, the variable's name, as
    /// `$NAME`, and never the address (decision 0031, point 2).
    #[must_use]
    pub fn label(&self) -> String {
        match &self.to {
            AdapterTo::Command(line) => line.clone(),
            AdapterTo::Url {
                url: UrlValue::Text(url),
                ..
            } => event::label(url),
            AdapterTo::Url {
                url: UrlValue::Env(env),
                ..
            } => format!("${}", env.env),
        }
    }

    /// The adapter as a host sends to it: its address and each header's
    /// value read, a variable by `lookup` (finding 122).
    ///
    /// # Errors
    ///
    /// The address or a header names a variable `lookup` finds no value
    /// in, said with the adapter it is in: `adapter <label>: <why>`.
    pub fn settle(self, lookup: impl Fn(&str) -> Option<String>) -> Result<Settled, String> {
        let said = |error: String| format!("adapter {}: {error}", self.label());
        let url = self.url(&lookup).map_err(said)?;
        let headers = self.headers(&lookup).map_err(said)?;
        Ok(Settled {
            written: self,
            url,
            headers,
        })
    }

    /// Whether the address is read from a variable, and so is never said.
    #[must_use]
    pub const fn hides_its_address(&self) -> bool {
        matches!(
            self.to,
            AdapterTo::Url {
                url: UrlValue::Env(_),
                ..
            }
        )
    }

    /// The address events are posted to, a variable read by `lookup`, as
    /// a header's is; none for a command.
    ///
    /// # Errors
    ///
    /// The address names a variable `lookup` finds no value in, or one
    /// set to nothing: an address named and not there is never posted to.
    pub fn url(&self, lookup: impl Fn(&str) -> Option<String>) -> Result<Option<String>, String> {
        match &self.to {
            AdapterTo::Command(_) => Ok(None),
            AdapterTo::Url {
                url: UrlValue::Text(url),
                ..
            } => Ok(Some(url.clone())),
            AdapterTo::Url {
                url: UrlValue::Env(env),
                ..
            } => env.value(lookup, "the address").map(Some),
        }
    }

    /// **`STOL-hears`.** Whether the adapter hears `event`: whether a name
    /// it hears hears it.
    #[must_use]
    pub fn hears(&self, event: &Event) -> bool {
        self.hears.iter().any(|heard| heard.hears(event))
    }

    /// Each header an address is posted with, its value read, a variable
    /// by `lookup`; none for a command.
    ///
    /// # Errors
    ///
    /// A header names a variable that `lookup` finds no value in: a secret
    /// named and not there is never sent as nothing.
    pub fn headers(
        &self,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Vec<(String, String)>, String> {
        let AdapterTo::Url { headers, .. } = &self.to else {
            return Ok(Vec::new());
        };
        headers
            .iter()
            .map(|(name, value)| match value {
                HeaderValue::Text(text) => Ok((name.clone(), text.clone())),
                HeaderValue::Env(env) => env
                    .value(&lookup, &format!("the header {name}"))
                    .map(|value| (name.clone(), value)),
            })
            .collect()
    }
}

/// **Decision 0025, point 2.** An adapter as a host sends to it
/// ([`Adapter::settle`]): as the threading wrote it, with its address and
/// each header's value read. Its `Debug` names no header's value, as one
/// may be a secret, and no address read from a variable (decision 0031,
/// point 2).
#[derive(Clone, PartialEq, Eq)]
pub struct Settled {
    written: Adapter,
    url: Option<String>,
    headers: Vec<(String, String)>,
}

impl Settled {
    /// The adapter as the threading wrote it: what the host is told.
    #[must_use]
    pub const fn written(&self) -> &Adapter {
        &self.written
    }

    /// The address events are posted to, read; none for a command.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// Each header an address is posted with, its value read.
    #[must_use]
    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    /// The variable the address was read from, when it was: the address is
    /// never said then, `$NAME` is.
    #[must_use]
    pub fn read_from(&self) -> Option<&str> {
        match &self.written.to {
            AdapterTo::Url {
                url: UrlValue::Env(env),
                ..
            } => Some(&env.env),
            _ => None,
        }
    }
}

impl std::fmt::Debug for Settled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        formatter
            .debug_struct("Adapter")
            .field("to", &self.written.label())
            .field("hears", &self.written.hears)
            .field("headers", &names)
            .finish()
    }
}

/// An adapter as it is written, before it is read as one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenAdapter {
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    url: Option<serde_json::Value>,
    #[serde(default)]
    headers: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(default)]
    hears: Option<Vec<String>>,
    /// The key the kinds an adapter took were written under before
    /// decision 0046: known, so that it is refused in words.
    #[serde(default)]
    events: Option<serde_json::Value>,
}

impl TryFrom<WrittenAdapter> for Adapter {
    type Error = String;

    fn try_from(written: WrittenAdapter) -> Result<Self, String> {
        let to = match (written.command, written.url) {
            (Some(_), Some(_)) => {
                return Err("an adapter is a \"command\" or a \"url\", not both".to_string());
            }
            (None, None) => {
                return Err("an adapter names a \"command\" or a \"url\"".to_string());
            }
            (Some(_), None) if written.headers.is_some() => {
                return Err(
                    "only an adapter with a \"url\" has \"headers\": a command is not posted to"
                        .to_string(),
                );
            }
            (Some(command), None) => AdapterTo::Command(command),
            (None, Some(url)) => AdapterTo::Url {
                url: address(url)?,
                headers: written
                    .headers
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(name, value)| header(&name, value).map(|value| (name, value)))
                    .collect::<Result<_, _>>()?,
            },
        };
        if written.events.is_some() {
            return Err(
                "\"events\" is not read: an adapter says what it hears, as in \"hears\": [\"trace\"] for the six events the stol says of a record, or [\"stol.record.moved\"] for one of them"
                    .to_string(),
            );
        }
        let hears = written.hears.unwrap_or_default();
        if hears.is_empty() {
            return Err(
                "an adapter says what it hears, and is told only that: write \"hears\", as in \"hears\": [\"trace\"] for the six events the stol says of a record"
                    .to_string(),
            );
        }
        let hears = hears
            .iter()
            .map(|name| heard(name))
            .collect::<Result<_, _>>()?;
        Ok(Self { to, hears })
    }
}

/// What the name `name` hears, or why it hears nothing: `trace`, a type of
/// the six, or any other name with no `.` in it, which a way out may say.
fn heard(name: &str) -> Result<Heard, String> {
    if name == TRACE {
        return Ok(Heard::Trace);
    }
    if let Some(kind) = Kind::of_type(name) {
        return Ok(Heard::Kind(kind));
    }
    if name.is_empty() || name.contains('.') {
        let types: Vec<&str> = Kind::ALL.iter().map(|kind| kind.type_name()).collect();
        return Err(format!(
            "an adapter hears {name:?}, which is not one: it hears \"trace\", one of the types {}, or a name a way out of the weave says",
            types.join(", ")
        ));
    }
    Ok(Heard::Say(name.to_string()))
}

/// **`STOL-hears`.** Each name the adapters hear that the stol never says,
/// with the adapter that hears it, in the words a host refuses to start
/// with: a name no way out of the weave says, given in `said`, is never
/// heard (decision 0046, point 12). None when each is said.
#[must_use]
pub fn unheard(adapters: &[Adapter], said: &[&str]) -> Vec<String> {
    adapters
        .iter()
        .flat_map(|adapter| {
            adapter.hears.iter().filter_map(move |heard| match heard {
                Heard::Say(name) if !said.contains(&name.as_str()) => Some(format!(
                    "adapter {}: it hears {name:?}, which no way out of the weave says; an adapter hears \"trace\", one of the six types, or a name a way out says",
                    adapter.label()
                )),
                _ => None,
            })
        })
        .collect()
}

/// Each name a way out says, of those in `said`, that no adapter of
/// `adapters` hears: said, and told no one (decision 0046, point 12).
#[must_use]
pub fn unhearing<'a>(adapters: &[Adapter], said: &[&'a str]) -> Vec<&'a str> {
    said.iter()
        .copied()
        .filter(|name| {
            !adapters
                .iter()
                .flat_map(|adapter| &adapter.hears)
                .any(|heard| matches!(heard, Heard::Say(heard) if heard == name))
        })
        .collect()
}

/// An adapter's `url` as it is written: a string, or `{ "env": "NAME" }`.
fn address(value: serde_json::Value) -> Result<UrlValue, String> {
    if let serde_json::Value::String(text) = value {
        return Ok(UrlValue::Text(text));
    }
    serde_json::from_value(value)
        .map(UrlValue::Env)
        .map_err(|_| {
            "an adapter's \"url\" is a string, or { \"env\": \"NAME\" } for an address held as a secret is"
                .to_string()
        })
}

/// The header `name`'s value as it is written: a string, or
/// `{ "env": "NAME" }`.
fn header(name: &str, value: serde_json::Value) -> Result<HeaderValue, String> {
    if let serde_json::Value::String(text) = value {
        return Ok(HeaderValue::Text(text));
    }
    serde_json::from_value(value)
        .map(HeaderValue::Env)
        .map_err(|_| {
            format!("the header {name} is a string, or {{ \"env\": \"NAME\" }} for a secret")
        })
}

/// The token every request but `GET /health` must carry. It is never
/// written out: its `Debug` says only that there is one.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// The token `secret` is; none when it is empty, as a host with an
    /// empty token would be open while it seemed guarded.
    #[must_use]
    pub fn new(secret: impl Into<String>) -> Option<Self> {
        let secret = secret.into();
        (!secret.is_empty()).then_some(Self(secret))
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Token(..)")
    }
}

/// The path served to anyone, token or none: `GET /health`, the path the
/// engine says a stol answers its health at.
pub const OPEN_PATH: &str = crate::serve::HEALTH_PATH;

/// The header a request refused for want of the token is answered with,
/// and its value: `WWW-Authenticate: Bearer`.
pub const CHALLENGE: (&str, &str) = ("www-authenticate", "Bearer");

/// **Decision 0025, point 9.** Whether a request may be served: a host
/// with no `token` serves every request; one with a token serves a `GET`
/// (or `HEAD`) of [`OPEN_PATH`], and any other request only when its
/// `authorization` header is `Bearer <token>`. The scheme is read in any
/// case, as RFC 7235 says; the token is compared in constant time.
#[must_use]
pub fn allows(
    token: Option<&Token>,
    method: &str,
    path: &str,
    authorization: Option<&str>,
) -> bool {
    let Some(token) = token else {
        return true;
    };
    if path == OPEN_PATH && matches!(method, "GET" | "HEAD") {
        return true;
    }
    let sent = authorization.and_then(|value| {
        let (scheme, sent) = value.trim().split_once(' ')?;
        scheme.eq_ignore_ascii_case("bearer").then(|| sent.trim())
    });
    sent.is_some_and(|sent| same(sent.as_bytes(), token.0.as_bytes()))
}

/// Whether `sent` and `token` are the same bytes, in a time that does not
/// depend on where they first differ.
fn same(sent: &[u8], token: &[u8]) -> bool {
    let mut differ = u8::from(sent.len() != token.len());
    for (at, byte) in token.iter().enumerate() {
        differ |= byte ^ sent.get(at).copied().unwrap_or(!byte);
    }
    std::hint::black_box(differ) == 0
}
