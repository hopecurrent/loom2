//! The host's commands, on a Worker: a state's command, run in a
//! container.
//!
//! **`STOE-host`.** A leaf is what it is on the native host, written the
//! same way (`stoe-server`'s `command`): a command line and a time limit.
//!
//! ```json
//! { "check": { "command": "scripts/check", "limit": "10m" } }
//! ```
//!
//! What differs is only where the command runs. The native host runs it in
//! a shell of its own. A Worker has none, so it runs each command in a
//! container that exists only while the command runs, behind a Durable
//! Object of its own. Which image that is belongs to the deployment, not to
//! the leaf.
//!
//! The contract with a container object, which is all this host knows of
//! one:
//!
//! - **It is told to start once**, with [`CommandStart::body`]. The object
//!   is the one named by the command's number ([`CommandStart::name`]), of
//!   the class bound as [`CONTAINERS`].
//! - **It says how the command ended once**, to the host's own object at
//!   [`RESULTS_PATH`], as a [`Finished`]: the number it was told, and one
//!   [`Ended`]. Keeping the time is the container object's part: when the
//!   limit passes it destroys the container and says [`Ended::Limit`].
//!
//! A host that is dropped between a step and telling the container object
//! has lost that start, as a native host that stops has lost its command:
//! the state's `after` is the record's way out.
//!
//! **A state's command** (`STOE-verb`, `STOE-command`). A step also returns
//! a command for each record that entered a state with one, with its
//! number. Each is a [`CommandStart`], run in a container, behind a
//! container object of its own named by the number
//! ([`CommandStart::name`]), so one number is one container however often
//! it is told to start. It is told the command, the record as JSON for its
//! standard input, and the limit ([`CommandStart::body`]). Which command
//! (R8) is found as on the native host ([`Leaves::for_line`]), but for the
//! file: a Worker has no files to look at, so the threading's leaf for
//! the line is looked for here, and the file `leaves/<line>` by the
//! container, which runs it in place of the line when its image has it.
//!
//! Its container object says how it ended at [`RESULTS_PATH`] (R10), as a
//! [`Finished`]: the number it was told, and one [`Ended`], never a
//! record. The host calls `step` with no arrival and how command N
//! ended ([`Ended::exited`], `STOE-exit`), and writes the end of its
//! standard error to the Worker's log with its number ([`Ended::said`],
//! R11). Said twice, the second changes nothing: the number is no longer
//! the record's. The container of a command whose record has left its
//! state runs to its end, and that ending is shown to nothing (R4).

use std::cell::RefCell;
use std::future::Future;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use stoe_core::Exited;
use stoe_engine::{Line, Started};
use stoe_host::host::{End, Ran};
use stoe_host::serve::{self, Exit, STDERR_TAIL, command_not_started};

/// Where a container object says how its command ended: a path of the
/// host's own Durable Object. The Worker's fetch handler replies to it with 404
/// from outside, so only a binding of the same Worker reaches it.
pub const RESULTS_PATH: &str = "/results";

/// The binding of the Durable Object class whose containers run commands.
/// Which image those containers are is the deployment's to say.
pub const CONTAINERS: &str = "COMMAND_OBJECT";

pub use stoe_host::threading::{DEFAULT_LIMIT, Leaf, Leaves};

/// **`STOE-verb`.** A state's command to run in a container: one for each
/// [`Started`] a step returns.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandStart {
    /// The command's number, which the host passes back with how it ended.
    pub number: u64,
    /// The command, a string or a list ([`CommandStart::of`] says which).
    pub command: Line,
    /// The file the container runs in place of the command's line, or of
    /// its list's first item, when its image has it, executable:
    /// `leaves/<name>`, when that line or item is a name and the
    /// threading names no command for it. `None` otherwise.
    pub file: Option<String>,
    /// The record, as JSON, which the command is handed on its standard
    /// input.
    pub record: Value,
    /// How long the command may run: the limit of the threading's leaf
    /// for the line, [`DEFAULT_LIMIT`] when it gives none.
    pub limit: Duration,
}

impl CommandStart {
    /// **`STOE-command`.** The command `started` names, as `leaves` find it
    /// (R8, [`Leaves::for_line`]), and as the native host runs it:
    ///
    /// - A string is looked up as a name: the command the threading's
    ///   leaf for it names, run with `sh -c`; else the file `leaves/<line>`
    ///   when the line is a name, which only the container can look for;
    ///   else the line itself, run with `sh -c`.
    /// - A list is the program and each argument, and is never handed to
    ///   `sh -c`. Its first item is looked up as a string is: when the
    ///   threading names a command for it, the list is `sh`, `-c`, that
    ///   command followed by `"$@"`, the first item, and then the rest, so
    ///   the rest are that command's arguments, split and quoted by
    ///   nothing; else the file `leaves/<first>`, the rest its arguments;
    ///   else the list as it is.
    ///
    /// The limit is that of the threading's leaf for the line, or the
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

    /// What the container object is told, as JSON: the number as `number`,
    /// which it says back with how the command ended; the command as
    /// `command`, a string or a list; the file to run in its place when the
    /// image has it as `file` (`null` when there is none); the record as
    /// `record`; and the limit in milliseconds as `limit_ms`.
    #[must_use]
    pub fn body(&self) -> String {
        let limit = u64::try_from(self.limit.as_millis()).unwrap_or(u64::MAX);
        json!({
            "number": self.number,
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

impl Ended {
    /// **`STOE-exit`.** How a state's command ended, as a way out reads it
    /// ([`serve::exited`]): completed on status 0, failed on any other status,
    /// and failed when it has none, as when its limit passed, its container
    /// was lost, or it was never started.
    #[must_use]
    pub fn exited(&self) -> Exited {
        match self {
            Self::Ran { status, .. } => serve::exited(Some(Exit::Status(*status))),
            Self::Limit | Self::Lost(_) | Self::NotStarted(_) => serve::exited(None),
        }
    }

    /// **`STOE-host`.** What the host writes of the command to its log
    /// (R11): the end of what it wrote on stderr, [`STDERR_TAIL`] bytes at
    /// most, trimmed; or why it has no exit status. Empty when it ran and
    /// wrote nothing there.
    #[must_use]
    pub fn said(&self) -> String {
        match self {
            Self::Ran { stderr, .. } => {
                let from = stderr.len().saturating_sub(STDERR_TAIL);
                let tail = stderr.as_bytes().get(from..).unwrap_or_default();
                String::from_utf8_lossy(tail).trim().to_string()
            }
            Self::Limit => "the command ran out of time: it was still running after its limit, \
                            and its container was destroyed"
                .to_string(),
            Self::Lost(_) | Self::NotStarted(_) => lost_or_not_started(self).unwrap_or_default(),
        }
    }

    /// How the command ended, as the host is handed it: its exit status
    /// and what it printed when it ran to its end; else why it has no exit,
    /// in the words [`Ended::said`] gives, and whether its limit passed.
    #[must_use]
    pub fn ran(self) -> Ran {
        let unwaited = |ended: &Self| Ran {
            end: End::Unwaited(ended.said()),
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: matches!(ended, Self::Limit),
        };
        match self {
            Self::Ran {
                status,
                stdout,
                stderr,
            } => Ran {
                end: End::Status(status),
                stdout: stdout.into_bytes(),
                stderr: stderr.into_bytes(),
                timed_out: false,
            },
            Self::Limit | Self::Lost(_) | Self::NotStarted(_) => unwaited(&self),
        }
    }

    /// What the command printed on its standard output: nothing, when it
    /// has no exit status.
    #[must_use]
    pub fn printed(self) -> Vec<u8> {
        match self {
            Self::Ran { stdout, .. } => stdout.into_bytes(),
            Self::Limit | Self::Lost(_) | Self::NotStarted(_) => Vec::new(),
        }
    }
}

/// Why a command whose container was lost, or never started, has no exit
/// status, in the native leaf's words. `None` for any other ending.
fn lost_or_not_started(ended: &Ended) -> Option<String> {
    match ended {
        Ended::Lost(Some(status)) => Some(format!(
            "the command could not be waited for: its container ended with status {status} and said nothing of it"
        )),
        Ended::Lost(None) => Some(
            "the command could not be waited for: its container ended and said nothing of it"
                .to_string(),
        ),
        Ended::NotStarted(reason) => Some(command_not_started(reason)),
        Ended::Ran { .. } | Ended::Limit => None,
    }
}

/// **`STOE-exit`.** What a container object says to the host at
/// [`RESULTS_PATH`] for a state's command (R10): `{"number": 7, "ended":
/// …}`. It carries the number and how the command ended, never a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finished {
    /// The command's number, as the object was told it.
    pub number: u64,
    /// How the command ended.
    pub ended: Ended,
}

/// A way to tell a container object to start: the Worker's bindings, or a
/// test's stand-in.
pub trait Containers {
    /// Tell the object named `name` to start, with `body`.
    ///
    /// # Errors
    ///
    /// Why it was not told: no such binding, no result, or a result that
    /// is not a success.
    fn start(&self, name: &str, body: &str) -> impl Future<Output = Result<(), String>>;
}

/// Tell the container object of each of `starts` to start, and return, for
/// each that could not be told: a [`Finished`] saying it was never
/// started, for the host to take as it takes any other.
pub async fn start(containers: &impl Containers, starts: Vec<CommandStart>) -> Vec<Finished> {
    let mut lost = Vec::new();
    for start in starts {
        if let Err(reason) = containers.start(&start.name(), &start.body()).await {
            lost.push(Finished {
                number: start.number,
                ended: Ended::NotStarted(reason),
            });
        }
    }
    lost
}
