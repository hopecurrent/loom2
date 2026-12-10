//! What every host is told, whichever host it is.
//!
//! **`LOOM-host`.** A native host and a Worker run one engine, and each is
//! told the same things, in the same host document ([`HostDocument`]):
//! which command a state's line names, how long a command may run, how
//! long to wait before a store is tried again. They are written here once. What a host does
//! with them, a process group or a container, a listener or an alarm, is
//! the host's own.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Deserializer};

use crate::define::read_duration;

/// How long a command may run when its leaf writes no limit: thirty minutes.
///
/// It is as long as the runner example waits for its work before it gives
/// the lease up, so a host that is told no limit kills no command a
/// definition is still waiting for.
pub const DEFAULT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// How long a host waits before it calls `step` again after its store
/// failed, in milliseconds.
pub const RETRY_MS: u64 = 1_000;

/// A leaf: what a host binds to a name a state's command line may be. It
/// is a command, and how long the command may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// The command line, run with `sh -c`. None when the host document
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

/// Read a length of time written as a definition writes one, when it is
/// there.
fn deserialize_duration<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Duration>, D::Error> {
    let text = String::deserialize(deserializer)?;
    read_duration(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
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

    /// **`LOOM-command`.** The leaf that runs a state's command, `line`
    /// (R8, decision 0017): the first of
    ///
    /// 1. the leaf these give for `line` as a name, when it names a
    ///    command, as the host document or `--run` wrote it;
    /// 2. what `file` gives for `line`, when `line` is a name: the host's
    ///    own way to run the file `leaves/<line>` beside the definition;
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
/// **`LOOM-host`.** A key it does not have, at the top, in a leaf or in
/// the token, is a read error on both hosts, which both read it here: the
/// error names the key and lists every key that is read there. A key
/// added here is added to that list by itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDocument {
    /// The definition: the path of a definition's document.
    #[serde(default)]
    pub loom: Option<String>,
    /// The port to serve on.
    #[serde(default)]
    pub port: Option<u16>,
    /// The address to listen on; left out, loopback.
    #[serde(default)]
    pub listen: Option<String>,
    /// The file the loom's records are kept in.
    #[serde(default)]
    pub data: Option<PathBuf>,
    /// The leaf for each name a state's command line may be.
    #[serde(default)]
    pub leaves: BTreeMap<String, WrittenLeaf>,
    /// The environment variable that holds the token every request must
    /// carry (decision 0025, point 9); left out, the host is open.
    #[serde(default)]
    pub token: Option<FromEnv>,
    /// The directory the document is read from: the directory of its
    /// file, or, for a document not read from a file, the working
    /// directory, an empty path. None when there is no document, only the
    /// flags.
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

    /// This document laid over `under`: what this one says stands, and what
    /// it does not say is `under`'s.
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
            loom: self.loom.or(under.loom),
            port: self.port.or(under.port),
            listen: self.listen.or(under.listen),
            data: self.data.or(under.data),
            leaves,
            token: self.token.or(under.token),
            folder: self.folder.or(under.folder),
        }
    }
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
        match lookup(&self.env) {
            Some(value) if !value.is_empty() => Ok(Token(value)),
            _ => Err(format!(
                "the environment variable {} is not set, and the token is read from it",
                self.env
            )),
        }
    }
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

/// The path served to anyone, token or none: `GET /health`.
pub const OPEN_PATH: &str = "/health";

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
