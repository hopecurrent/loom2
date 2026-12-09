//! The host's one leaf, on a Worker: an effect carried out by running a
//! command, in a container.
//!
//! **`LOOM-effects`** / **`LOOM-host`.** A leaf is what it is on the native
//! host, written the same way and under the same contract
//! (`loom-server`'s `command`): a command line, a time limit, and the entry
//! state of each of its results.
//!
//! ```json
//! { "work": { "command": "scripts/work", "limit": "10m",
//!             "results": { "worked": "reported", "work-failed": "failed" } } }
//! ```
//!
//! The command for an effect is found as on the native host (decision
//! 0017): the one the host document names; else the `sh` the run carries
//! in the definition; else `leaves/<effect>`, a path in the working
//! directory of the container's image ([`Leaves::completed`]). A Worker
//! has no files to look at, so it cannot refuse to start for want of one:
//! a container whose image has no such file fails the effect, and the
//! reason says so.
//!
//! The command is handed the effect envelope on stdin and prints one JSON
//! object on stdout; a status other than 0, or anything else printed, is a
//! failure, and the end of stderr says why. What differs is only where the
//! command runs. The native host runs it in a shell of its own. A Worker
//! has none, so it runs each command in a container that exists only while
//! the command runs: one for each effect envelope, behind a Durable Object
//! of its own named by the envelope's ID. Which image that is belongs to
//! the deployment, not to the leaf.
//!
//! The contract with a container object, which is all this host knows of
//! one:
//!
//! - **It is told to start once**, with [`Start::body`]: the command line,
//!   the effect envelope, and the limit in milliseconds. The object is the
//!   one named by the effect envelope's ID ([`Start::name`]), of the class
//!   bound as [`CONTAINERS`].
//! - **It says how the command ended once**, to the host's own object at
//!   [`RESULTS_PATH`], as an [`Finished`]: the effect envelope it was
//!   given, and one [`Ended`]. Keeping the time is the container object's
//!   part: when the limit passes it destroys the container and says
//!   [`Ended::Limit`].
//!
//! What the host makes of an [`Ended`] is [`Leaf::outcome`], which is the
//! native leaf's reading of a command, shared with it
//! ([`loom_engine::serve::command_outcome`]). The arrival is built as the
//! native leaf builds it ([`loom_engine::serve::leaf_result`]), against the
//! results the run of the effect declares: its type is the result the
//! command named with a top-level `"result"`, the one declared when it
//! printed an object naming none and its run declares one, or the one its
//! exit status picks when it printed nothing; and `<effect>-failed`, which
//! only the host makes, when the command broke, gave a result its run does
//! not declare, printed a record naming none when its run declares more
//! than one, or exited with a status that picks none. The status is passed through the
//! container unchanged. Its ID is `<effect envelope id>::result`, so however many times a
//! container object says how a command ended, and whatever it says the
//! second time, the first result is the one kept (`LOOM-arrival`).
//!
//! **`LOOM-entry`.** A leaf is a source like any other: its `results` bind
//! a result that has a way of its own to an entry state of the definition
//! ([`Leaves::bindings`]). A result bound to nothing, the failure
//! included, is still accepted: it is the input to the record that ran the
//! effect, and is not kept, as on the native host.
//!
//! A host that is dropped between a step and telling the container object
//! has lost that start, as a native host that stops has lost its command:
//! the definition's timeout is the record's way out.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::construct::{Binding, Run};
use loom_engine::define::read_duration;
use loom_engine::serve::{Exit, Said, command_not_started, command_out_of_time, command_outcome};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

/// Where a container object says how its command ended: a path of the
/// host's own Durable Object. The Worker's fetch handler replies to it with 404
/// from outside, so only a binding of the same Worker reaches it.
pub const RESULTS_PATH: &str = "/results";

/// The binding of the Durable Object class whose containers run commands.
/// Which image those containers are is the deployment's to say.
pub const CONTAINERS: &str = "COMMAND_OBJECT";

/// How long a command may run when its leaf writes no limit: thirty
/// minutes, as on the native host.
pub const DEFAULT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// Read a length of time written as a definition writes one.
fn deserialize_duration<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    let text = String::deserialize(deserializer)?;
    read_duration(&text).map_err(serde::de::Error::custom)
}

/// The limit of a leaf that writes none.
const fn default_limit() -> Duration {
    DEFAULT_LIMIT
}

/// A leaf: the command a host binds to one effect, how long it may run,
/// and the entry state of each of its results that has a way of its own.
/// The keys are a native host document's, and a key it does not know is an
/// error that lists them: a leaf that still says `done` or `failed` is told
/// `results`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaf {
    /// The command line, run with `sh -c`, when the leaf names one. With
    /// none, it is the run's `sh` or `leaves/<effect>`.
    #[serde(default)]
    pub command: Option<String>,
    /// How long the command may run before its container is destroyed.
    #[serde(default = "default_limit", deserialize_with = "deserialize_duration")]
    pub limit: Duration,
    /// The entry state of each result bound to one, by its record type. An
    /// result bound to none is the input, and is not kept.
    #[serde(default)]
    pub results: BTreeMap<String, String>,
}

impl Leaf {
    /// What `ended` comes to: the record the command printed, or why the
    /// effect was not carried out, in the native leaf's words.
    ///
    /// # Errors
    ///
    /// The reason the effect was not carried out.
    pub fn outcome(&self, ended: Ended) -> Result<Said, String> {
        match ended {
            Ended::Ran {
                status,
                stdout,
                stderr,
            } => command_outcome(Exit::Status(status), stdout.as_bytes(), stderr.as_bytes()),
            Ended::Limit => Err(command_out_of_time(self.limit)),
            Ended::Lost(Some(status)) => Err(format!(
                "the command could not be waited for: its container ended with status {status} and said nothing of it"
            )),
            Ended::Lost(None) => Err(
                "the command could not be waited for: its container ended and said nothing of it"
                    .to_string(),
            ),
            Ended::NotStarted(reason) => Err(command_not_started(&reason)),
        }
    }
}

/// Which leaf carries out which effect: what a host is told, and all it
/// knows about an effect.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(transparent)]
pub struct Leaves(BTreeMap<String, Leaf>);

impl Leaves {
    /// The leaf that carries out `effect`, when one was given.
    #[must_use]
    pub fn of(&self, effect: &str) -> Option<&Leaf> {
        self.0.get(effect)
    }

    /// These leaves, with a command for every effect `runs` run and every
    /// effect a leaf is given for: the one the leaf here names; else the
    /// `sh` a run of it carries; else `leaves/<effect>`, run in the working
    /// directory of the container's image. No rule depends on where the
    /// definition came from. A leaf found so has [`DEFAULT_LIMIT`] and
    /// binds no result, unless the host document gave one for the effect
    /// that names no command.
    #[must_use]
    pub fn completed(mut self, runs: &[Run]) -> Self {
        for run in runs {
            self.0.entry(run.effect.clone()).or_insert_with(|| Leaf {
                command: None,
                limit: DEFAULT_LIMIT,
                results: BTreeMap::new(),
            });
        }
        for (effect, leaf) in &mut self.0 {
            if leaf.command.is_none() {
                let carried = runs
                    .iter()
                    .filter(|run| &run.effect == effect)
                    .find_map(|run| run.sh.clone());
                leaf.command = Some(carried.unwrap_or_else(|| format!("leaves/{effect}")));
            }
        }
        self
    }

    /// **`LOOM-entry`.** Where each leaf's results are placed: a binding
    /// for each result a leaf binds, with the leaf's effect as the source.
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
}

/// One command to run: what a step produced that a leaf carries out.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The command line.
    pub command: String,
    /// The effect envelope, which the command is handed on stdin.
    pub effect: Envelope,
    /// How long the command may run.
    pub limit: Duration,
}

impl Start {
    /// The name of the container object: the effect envelope's ID, so one
    /// effect envelope is one object however often it is told to start.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.effect.id
    }

    /// What the container object is told, as JSON: the command line as
    /// `command`, the effect envelope as `effect`, and the limit in
    /// milliseconds as `limit_ms`.
    #[must_use]
    pub fn body(&self) -> String {
        let limit = u64::try_from(self.limit.as_millis()).unwrap_or(u64::MAX);
        json!({ "command": self.command, "effect": self.effect, "limit_ms": limit }).to_string()
    }
}

/// How a command ended, as its container's object says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// The command ran to its end:
    /// `{"ran": {"status": 0, "stdout": "…", "stderr": "…"}}`.
    Ran {
        /// Its exit status.
        status: i32,
        /// What it printed on stdout.
        stdout: String,
        /// The end of what it printed on stderr.
        stderr: String,
    },
    /// The limit passed first, and the container was destroyed: `"limit"`.
    Limit,
    /// The container ended, with this status when it is known, and nothing
    /// was heard of the command: `{"lost": 137}`.
    Lost(Option<i32>),
    /// The container was never started, and this is why:
    /// `{"not_started": "…"}`.
    NotStarted(String),
}

/// What a container object says to the host at [`RESULTS_PATH`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finished {
    /// The effect envelope the object was told to start with.
    pub effect: Envelope,
    /// How its command ended.
    pub ended: Ended,
}

/// A way to tell a container object to start: the Worker's bindings, or a
/// test's stand-in.
pub trait Containers {
    /// Tell the object `start` names to start, with [`Start::body`].
    ///
    /// # Errors
    ///
    /// Why it was not told: no such binding, no result, or a result that
    /// is not a success.
    fn start(&self, start: &Start) -> impl Future<Output = Result<(), String>>;
}

/// Tell the container object of each of `starts` to start, and return, for
/// each that could not be told: an [`Finished`] saying it was never
/// started, for the host to take as it takes any other.
pub async fn start(containers: &impl Containers, starts: Vec<Start>) -> Vec<Finished> {
    let mut lost = Vec::new();
    for start in starts {
        if let Err(reason) = containers.start(&start).await {
            lost.push(Finished {
                effect: start.effect,
                ended: Ended::NotStarted(reason),
            });
        }
    }
    lost
}
