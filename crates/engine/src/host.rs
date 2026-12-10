//! What every host is told, whichever host it is.
//!
//! **`LOOM-host`.** A native host and a Worker run one engine, and each is
//! told the same things, in the same host document ([`HostDocument`]):
//! which leaf carries out which effect, how long a command may run, how
//! often upstreams are polled, how long to wait before a store is tried
//! again. They are written here once. What a host does
//! with them, a process group or a container, a listener or an alarm, is
//! the host's own.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Deserializer};

use crate::construct::{Binding, Run};
use crate::define::read_duration;
use crate::serve::Poll;

/// How long a command may run when its leaf writes no limit: thirty minutes.
///
/// It is as long as the runner example waits for its work before it gives
/// the lease up, so a host that is told no limit kills no command a
/// definition is still waiting for.
pub const DEFAULT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// How often a host polls its loom's upstreams unless it is told otherwise.
pub const DEFAULT_POLL: Duration = Duration::from_secs(1);

/// How long a host waits before it calls `step` again after its store
/// failed, in milliseconds.
pub const RETRY_MS: u64 = 1_000;

/// The state each of a leaf's results that has a way of its own is placed
/// in, by the result's record type.
pub type Results = BTreeMap<String, String>;

/// A leaf: what a host binds to one effect. Today it is a command, how
/// long the command may run, and the state each of its results that has a
/// way of its own is placed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// The command line, run with `sh -c`. None when the host document
    /// names none: the run's `sh`, or the file in the leaves folder, is the
    /// command then ([`Leaves::completed`]).
    pub command: Option<String>,
    /// How long the command may run before it is killed.
    pub limit: Duration,
    /// **`LOOM-entry`.** The state each result bound to one is placed in,
    /// by its record type: `<effect>-failed` among them when the failure has a
    /// way of its own. A result bound to none is the input to the record
    /// that ran the effect, and is not kept.
    pub results: Results,
}

impl Leaf {
    /// The leaf that runs `command`, for no longer than [`DEFAULT_LIMIT`],
    /// with no result bound to a state.
    #[must_use]
    pub fn command(command: impl Into<String>) -> Self {
        Self {
            command: Some(command.into()),
            limit: DEFAULT_LIMIT,
            results: Results::new(),
        }
    }

    /// The leaf that names no command, for no longer than
    /// [`DEFAULT_LIMIT`], with no result bound: its command is the one the
    /// definition's run carries, or the file in the leaves folder.
    #[must_use]
    pub const fn unnamed() -> Self {
        Self {
            command: None,
            limit: DEFAULT_LIMIT,
            results: Results::new(),
        }
    }

    /// The same leaf, its result of record type `result` placed in `state`.
    #[must_use]
    pub fn result(mut self, result: impl Into<String>, state: impl Into<String>) -> Self {
        self.results.insert(result.into(), state.into());
        self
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
    /// The state each result that has a way of its own is placed in, by
    /// the result's record type, when the leaf says.
    #[serde(default)]
    pub results: Option<Results>,
}

impl WrittenLeaf {
    /// The leaf this writes: [`DEFAULT_LIMIT`] when it says no limit, and
    /// no result bound when it says none.
    #[must_use]
    pub fn leaf(self) -> Leaf {
        Leaf {
            command: self.command,
            limit: self.limit.unwrap_or(DEFAULT_LIMIT),
            results: self.results.unwrap_or_default(),
        }
    }
}

/// Which leaf carries out which effect: what a host is told, and all it
/// knows about an effect.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Leaves(BTreeMap<String, Leaf>);

impl Leaves {
    /// No leaf: the host carries out no effect.
    #[must_use]
    pub const fn none() -> Self {
        Self(BTreeMap::new())
    }

    /// The same leaves, and `command` for the effect called `effect`, with
    /// [`DEFAULT_LIMIT`]. The first leaf given for an effect is the one
    /// used.
    #[must_use]
    pub fn with(self, effect: impl Into<String>, command: impl Into<String>) -> Self {
        self.bound(effect, Leaf::command(command))
    }

    /// The same leaves, and `leaf` for the effect called `effect`. The first
    /// leaf given for an effect is the one used.
    #[must_use]
    pub fn bound(mut self, effect: impl Into<String>, leaf: Leaf) -> Self {
        self.0.entry(effect.into()).or_insert(leaf);
        self
    }

    /// The name of each effect a leaf is given for, in name order.
    pub fn effects(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// **`LOOM-entry`.** Where each leaf's results are placed: a binding for
    /// each result a leaf binds, with the leaf's effect as the source.
    #[must_use]
    pub fn bindings(&self) -> Vec<Binding> {
        self.0
            .iter()
            .flat_map(|(effect, leaf)| {
                leaf.results
                    .iter()
                    .map(move |(result, state)| Binding::leaf(effect, result, state))
            })
            .collect()
    }

    /// The leaf that carries out `effect`, when one was given.
    #[must_use]
    pub fn of(&self, effect: &str) -> Option<&Leaf> {
        self.0.get(effect)
    }

    /// These leaves, with a command for every effect `runs` run and every
    /// effect a leaf is given for (decision 0017). The command for an
    /// effect is the first of:
    ///
    /// 1. the one its leaf here names, as the host document wrote it;
    /// 2. the `sh` a run of it carries, as the definition wrote it;
    /// 3. what `file` gives for the effect: the host's own way to run the
    ///    file `leaves/<effect>`.
    ///
    /// No rule depends on where the definition came from. A leaf found so
    /// has [`DEFAULT_LIMIT`] and binds no result, unless the host document
    /// gave a leaf for the effect that names no command: its limit and
    /// results stand.
    ///
    /// # Errors
    ///
    /// The first error `file` gives: an effect with no command from any of
    /// the three.
    pub fn completed(
        mut self,
        runs: &[Run],
        file: impl Fn(&str) -> Result<String, String>,
    ) -> Result<Self, String> {
        for run in runs {
            self.0
                .entry(run.effect.clone())
                .or_insert_with(Leaf::unnamed);
        }
        for (effect, leaf) in &mut self.0 {
            if leaf.command.is_none() {
                let carried = runs
                    .iter()
                    .filter(|run| &run.effect == effect)
                    .find_map(|run| run.sh.clone());
                leaf.command = Some(match carried {
                    Some(sh) => sh,
                    None => file(effect)?,
                });
            }
        }
        Ok(self)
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
    /// whichever of the three the command is. No result is bound.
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
    /// The leaves `pairs` give; the first leaf given for an effect is the
    /// one used.
    fn from_iter<I: IntoIterator<Item = (String, Leaf)>>(pairs: I) -> Self {
        pairs
            .into_iter()
            .fold(Self::none(), |leaves, (effect, leaf)| {
                leaves.bound(effect, leaf)
            })
    }
}

/// Read how often upstreams are polled, when it is there: a length of time,
/// or `"off"`.
fn deserialize_poll<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Poll>, D::Error> {
    let text = String::deserialize(deserializer)?;
    Poll::read(&text)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// A state for each record type, by the type's name: where a record of the
/// type is placed. A type bound to none, posted or polled, is placed at the
/// start.
pub type Bound = BTreeMap<String, String>;

/// What a host is told, as it was written: each thing is there or is not.
///
/// A document read from a file and the flags of a command line are both
/// one of these, so the two are laid one over the other before anything is
/// decided ([`over`](Self::over)), and what neither says is filled in last,
/// by the host that reads it.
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
    /// The state each record type that may be posted is placed in.
    #[serde(default)]
    pub posted: Option<Bound>,
    /// For each upstream, by its address, the state each record type it is
    /// asked for is placed in.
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
}
