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
//! What the host makes of an [`Ended`] is [`outcome`], which is the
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
//!
//! **A state's command** (`LOOM-verb`, `LOOM-command`). A step also returns
//! a command for each record that entered a state with one, with its
//! number. Each is a [`CommandStart`], run in a container as an effect's
//! command is, behind a container object of its own named by the number
//! ([`CommandStart::name`]), so one number is one container however often
//! it is told to start. It is told the command, the record as JSON for its
//! standard input, and the limit ([`CommandStart::body`]). Which command
//! (R8) is found as on the native host ([`Leaves::for_line`]), but for the
//! file: a Worker has no files to look at, so the host document's leaf for
//! the line is looked for here, and the file `leaves/<line>` by the
//! container, which runs it in place of the line when its image has it.

use std::cell::RefCell;
use std::future::Future;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::serve::{Exit, Said, command_not_started, command_out_of_time, command_outcome};
use loom_engine::{Line, Started};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Where a container object says how its command ended: a path of the
/// host's own Durable Object. The Worker's fetch handler replies to it with 404
/// from outside, so only a binding of the same Worker reaches it.
pub const RESULTS_PATH: &str = "/results";

/// The binding of the Durable Object class whose containers run commands.
/// Which image those containers are is the deployment's to say.
pub const CONTAINERS: &str = "COMMAND_OBJECT";

pub use loom_engine::host::{DEFAULT_LIMIT, Leaf, Leaves};

/// What `ended` comes to, for the effect `leaf` carries out: the record the
/// command printed, or why the effect was not carried out, in the native
/// leaf's words.
///
/// # Errors
///
/// The reason the effect was not carried out.
pub fn outcome(leaf: &Leaf, ended: Ended) -> Result<Said, String> {
    match ended {
        Ended::Ran {
            status,
            stdout,
            stderr,
        } => command_outcome(Exit::Status(status), stdout.as_bytes(), stderr.as_bytes()),
        Ended::Limit => Err(command_out_of_time(leaf.limit)),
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

/// **`LOOM-verb`.** A state's command to run in a container: one for each
/// [`Started`] a step returns.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandStart {
    /// The command's number, which the host passes back with how it ended.
    pub number: u64,
    /// The command, a string or a list ([`CommandStart::of`] says which).
    pub command: Line,
    /// The file the container runs in place of the command's line, or of
    /// its list's first item, when its image has it, executable:
    /// `leaves/<name>`, when that line or item is a name and the host
    /// document names no command for it. `None` otherwise.
    pub file: Option<String>,
    /// The record, as JSON, which the command is handed on its standard
    /// input.
    pub record: Value,
    /// How long the command may run: the limit of the host document's leaf
    /// for the line, [`DEFAULT_LIMIT`] when it gives none.
    pub limit: Duration,
}

impl CommandStart {
    /// **`LOOM-command`.** The command `started` names, as `leaves` find it
    /// (R8, [`Leaves::for_line`]), and as the native host runs it:
    ///
    /// - A string is looked up as a name: the command the host document's
    ///   leaf for it names, run with `sh -c`; else the file `leaves/<line>`
    ///   when the line is a name, which only the container can look for;
    ///   else the line itself, run with `sh -c`.
    /// - A list is the program and each argument, and is never handed to
    ///   `sh -c`. Its first item is looked up as a string is: when the host
    ///   document names a command for it, the list is `sh`, `-c`, that
    ///   command followed by `"$@"`, the first item, and then the rest, so
    ///   the rest are that command's arguments, split and quoted by
    ///   nothing; else the file `leaves/<first>`, the rest its arguments;
    ///   else the list as it is.
    ///
    /// The limit is that of the host document's leaf for the line, or the
    /// first item, whichever the command is.
    #[must_use]
    pub fn of(started: Started, leaves: &Leaves) -> Self {
        let file = RefCell::new(None);
        let look = |name: &str| {
            *file.borrow_mut() = Some(format!("leaves/{name}"));
            // The container looks for the file: until it has, the line
            // stands.
            None
        };
        let (command, limit) = match started.line {
            Line::String(line) => {
                let leaf = leaves.for_line(&line, look);
                (Line::String(leaf.command.unwrap_or(line)), leaf.limit)
            }
            Line::List(list) => {
                let first = list.first().map_or("", String::as_str);
                let leaf = leaves.for_line(first, look);
                let given = leaves.of(first).and_then(|given| given.command.as_ref());
                let list = match given {
                    Some(command) => {
                        let mut run = vec![
                            "sh".to_string(),
                            "-c".to_string(),
                            format!("{command} \"$@\""),
                        ];
                        run.extend(list);
                        run
                    }
                    None => list,
                };
                (Line::List(list), leaf.limit)
            }
        };
        Self {
            number: started.number,
            command,
            file: file.into_inner(),
            record: started.record,
            limit,
        }
    }

    /// The name of the container object: the command's number, so one
    /// number is one object however often it is told to start.
    #[must_use]
    pub fn name(&self) -> String {
        self.number.to_string()
    }

    /// What the container object is told, as JSON: the command as
    /// `command`, the file to run in its place when the image has it as
    /// `file` (`null` when there is none), the record as `record`, and the
    /// limit in milliseconds as `limit_ms`.
    #[must_use]
    pub fn body(&self) -> String {
        let limit = u64::try_from(self.limit.as_millis()).unwrap_or(u64::MAX);
        json!({
            "command": self.command,
            "file": self.file,
            "record": self.record,
            "limit_ms": limit,
        })
        .to_string()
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
