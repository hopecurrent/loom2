//! The host's one leaf: an effect carried out by running a command.
//!
//! **`LOOM-effects`** / **`LOOM-host`.** The engine performs nothing: an
//! effect a way out names comes back from `step` as a produced envelope
//! whose type is the effect's name (decision 0013). A host is told, by
//! configuration, which command carries out which effect, and knows nothing
//! else about it: no table, no state, no record type.
//!
//! The contract with a command:
//!
//! - It is run as `sh -c <command>`, in the host's working directory, with
//!   the host's environment.
//! - **Where it comes from**, for each effect a way out runs: the command
//!   the host document names for the effect; else the `sh` the run carries
//!   in the definition; else the file `leaves/<effect>` in the leaves
//!   folder, run by its path ([`Leaves::completed`]). The `PATH` is never
//!   searched for an effect's name. A host with no command for an effect
//!   from any of the three does not start (decision 0017).
//! - **stdin** is the effect envelope, as JSON: its `record` is the record
//!   that moved, as it stood, unless the loom gives the effect a payload.
//!   When the way out that runs the effect was opened by a result that
//!   arrived, the envelope's top-level `input` holds that result's fields:
//!   a command reads `.record.x` and `.input.y`.
//! - **What it gives** is one of the results the run of the effect
//!   declares, read as [`loom_engine::serve::result_of`] says. It prints
//!   one JSON object, and nothing else, and exits with status 0: the
//!   object names its result with a top-level `"result": "<name>"`, which
//!   it may leave out only when the run declares one result. Or it prints nothing,
//!   and its **exit status** picks the result: 0 the first, 1 the second,
//!   and so on (decision 0017).
//! - A command that printed something and exited with another status, or
//!   a status that picks no result, has failed, and the end of **stderr**
//!   says why.
//! - It has a **time limit**, the leaf's `limit`, [`DEFAULT_LIMIT`] when
//!   none is written. A command still running when its limit passes is
//!   killed, and so is everything it started: it is run in a process group
//!   of its own, and the whole group is sent `SIGKILL`, with no warning. The
//!   effect has then failed, and the reason says it ran out of time. The
//!   limit counts until the command's stdout and stderr are closed, so a
//!   command that ends and leaves something holding them is still running.
//! - A command still running when its host stops is killed the same way.
//!   One that ends in time leaves what it started in the background alone.
//!
//! What the command gave as its result comes back to the loom as an arrival, built by
//! [`carry_out`] as every kind of leaf's is ([`leaf_result`]):
//!
//! | field | value |
//! |---|---|
//! | `id` | `<effect envelope id>::result` |
//! | `type` | the result the command gave; or `<effect>-failed` |
//! | `producedBy` | [`SENDER`] |
//! | `producedAt` | the effect envelope's `producedAt` |
//! | `dependsOn` | the effect envelope's ID |
//! | `record` | the object the command printed, less its `result`; `{}` when its status gave the result. failed: `{"failure_reason": …}` |
//!
//! `<effect>-failed` is the host's to make: a command that names it, or any
//! result whose name ends in `-failed`, or a result the run does not
//! declare, or names its result with something that is not a name, has
//! failed, and the reason says so. An effect whose run declares no result
//! is not waited for: a command for it that ends well gives nothing.
//!
//! Every field of its identity is the effect envelope's, so the same effect
//! envelope carried out twice gives the same arrival twice, and the second
//! changes nothing (`LOOM-arrival`).
//!
//! **`LOOM-entry`.** A leaf is a source like any other. Its `results` bind
//! a result to an entry state of the definition where the result has a way
//! of its own to go: `{"worked": "reported"}`. A result bound to no
//! state, the failure included, is still accepted: it is the input to the
//! record that ran the effect, and it is not kept. A declared result is received whether
//! or not the definition consumes it.
//!
//! **`LOOM-input`.** The arrival is held as a record of its own, bound or
//! not. It names the effect envelope, and so the record that produced the
//! effect: that record hears of it when a way out of its state listens,
//! `.when(arrived("<result>"))`. Nothing the command printed is copied
//! onto the record that asked.

use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use loom_core::{Envelope, Exited};
use loom_engine::serve::{
    self, Exit, LEAF_SENDER, STDERR_TAIL, Said, command_not_started, command_out_of_time,
    command_outcome, leaf_result,
};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// The `producedBy` of what a command gave as its result.
pub const SENDER: &str = LEAF_SENDER;

pub use loom_engine::host::{DEFAULT_LIMIT, Leaf, Leaves, Results};

/// The command for `effect` when neither the host document nor a run of it
/// names one: the file `leaves/<effect>` in `folder`, as a quoted path.
///
/// # Errors
///
/// There is no such file: the error names the effect and the three places
/// looked.
pub(crate) fn leaf_file(effect: &str, folder: &Path) -> Result<String, String> {
    let file = folder.join("leaves").join(effect);
    if file.is_file() {
        let path = file.to_string_lossy().replace('\'', "'\\''");
        return Ok(format!("'{path}'"));
    }
    Err(format!(
        "effect {effect:?} has no command: the host document names none for it, no run of it in the definition carries \"sh\", and there is no file {}",
        file.display()
    ))
}

/// **`LOOM-command`.** The leaf that runs the state's command `line`, as
/// [`Leaves::for_line`] finds it: the host's leaf named `line`, else the
/// file `leaves/<line>` in `folder` ([`leaf_file`]), else `line` itself.
pub(crate) fn for_line(leaves: &Leaves, line: &str, folder: &Path) -> Leaf {
    leaves.for_line(line, |name| leaf_file(name, folder).ok())
}

/// **`LOOM-command`.** The state's command `list`, the program and each
/// argument, as it is run, and its limit. Its first item is looked up as a
/// line is ([`for_line`]): when the host names a command for it, that
/// command is run with `sh -c`, the rest of the list its arguments; else
/// the file `leaves/<name>` in `folder` is the program, run by its path;
/// else the first item is. The rest of the list is never handed to a
/// shell: nothing in it is split or quoted.
pub(crate) fn for_list(leaves: &Leaves, list: &[String], folder: &Path) -> (Vec<String>, Duration) {
    let Some((first, arguments)) = list.split_first() else {
        return (Vec::new(), DEFAULT_LIMIT);
    };
    let leaf = leaves.for_line(first, |name| {
        let file = folder.join("leaves").join(name);
        file.is_file().then(|| file.to_string_lossy().into_owned())
    });
    // `for_line` always gives a leaf with a command.
    let program = leaf.command.unwrap_or_else(|| first.clone());
    let hosts = leaves
        .of(first)
        .is_some_and(|given| given.command.is_some());
    let mut run = if hosts {
        let line = format!("{program} \"$@\"");
        vec!["sh".to_string(), "-c".to_string(), line, first.clone()]
    } else {
        vec![program]
    };
    run.extend(arguments.iter().cloned());
    (run, leaf.limit)
}

/// Read one `<effect>=<command>`, as the `--run` flag gives it: the effect's
/// name is everything before the first `=`, the command line everything
/// after.
///
/// # Errors
///
/// What was expected, when either side is empty or there is no `=`.
pub fn parse(pair: &str) -> Result<(String, String), String> {
    match pair.split_once('=') {
        Some((effect, command)) if !effect.trim().is_empty() && !command.trim().is_empty() => {
            Ok((effect.trim().to_string(), command.to_string()))
        }
        _ => Err(format!("expected <effect>=<command>, got {pair:?}")),
    }
}

/// Carry out `effect` by running `leaf`'s command, and reply with the
/// arrival that says how it went: see the module for its fields.
///
/// This never fails: a command that could not be started, that ended with a
/// status other than 0, that printed something other than one JSON object,
/// that named its result as only the host may, or that was still running
/// when its limit passed and was killed, is an arrival of type
/// `<effect>-failed` whose record gives the reason as `failure_reason`.
pub async fn carry_out(leaf: &Leaf, results: &[String], effect: &Envelope) -> Option<Envelope> {
    leaf_result(effect, results, run(leaf, effect).await)
}

/// The process group a command was started in, killed when this is dropped
/// unless the command is [`done`](Group::done).
///
/// A command run by `sh -c` starts processes of its own, and killing the
/// shell alone leaves them running. They are all in the shell's group, so
/// the group is what is killed.
struct Group(Option<Pid>);

impl Group {
    /// The group led by the process `id`. A process that has been waited
    /// for has no ID, and then there is no group to kill.
    fn led_by(id: Option<u32>) -> Self {
        // A process ID past `i32::MAX` is none this system hands out.
        Self(id.and_then(|id| i32::try_from(id).ok()).map(Pid::from_raw))
    }

    /// The command ended by itself: its group is left alone.
    fn done(mut self) {
        self.0 = None;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            // A group with nothing left in it is already gone.
            let _ = killpg(group, Signal::SIGKILL);
        }
    }
}

/// How a command run by [`run_line`] came to its end, and what it printed.
#[derive(Debug)]
pub struct Ran {
    /// How it ended: its exit status, or, for a command that could not be
    /// started, could not be waited for, or was still running at its time
    /// limit and was killed, why not. [`Ran::exited`] reads it as
    /// [`serve::exited`] does, where such a command has no exit.
    pub exit: Result<ExitStatus, String>,
    /// What it printed on its standard output: empty when it has no exit.
    pub stdout: Vec<u8>,
    /// What it printed on its standard error: empty when it has no exit.
    pub stderr: Vec<u8>,
}

impl Ran {
    /// **`LOOM-exit`.** How the command ended, as a way out reads it:
    /// passed on status 0, failed on any other end, and failed when it was
    /// not started or was killed at its limit.
    #[must_use]
    pub fn exited(&self) -> Exited {
        let Ok(status) = &self.exit else {
            return serve::exited(None);
        };
        let words = status.to_string();
        serve::exited(Some(exit_of(*status, &words)))
    }

    /// **`LOOM-host`.** What the host writes of the command to its own
    /// standard error: the end of what the command wrote there,
    /// [`STDERR_TAIL`] bytes at most, trimmed; or why it has no exit.
    #[must_use]
    pub fn said(&self) -> String {
        match &self.exit {
            Ok(_) => {
                let from = self.stderr.len().saturating_sub(STDERR_TAIL);
                let tail = self.stderr.get(from..).unwrap_or_default();
                String::from_utf8_lossy(tail).trim().to_string()
            }
            Err(why) => why.clone(),
        }
    }

    /// A command with no exit, for the reason `why`, that printed nothing.
    const fn none(why: String) -> Self {
        Self {
            exit: Err(why),
            stdout: Vec::new(),
            stderr: Vec::new(),
        }
    }
}

/// `status` as an [`Exit`]: its code, or `words` for a command that ended
/// some other way, as by a signal.
fn exit_of(status: ExitStatus, words: &str) -> Exit<'_> {
    status.code().map_or(Exit::Otherwise(words), Exit::Status)
}

/// Run `line` with `sh -c`, `stdin` on its standard input, for no longer
/// than `limit`, and say how it ended.
///
/// The command leads a process group of its own. When `limit` passes
/// before the command is done, or this future is dropped, as it is when the
/// host stops, the whole group is killed. This never fails: a command that
/// could not be started or was killed is a [`Ran`] with no exit.
pub async fn run_line(line: &str, limit: Duration, stdin: Vec<u8>) -> Ran {
    let mut command = Command::new("sh");
    command.arg("-c").arg(line);
    run_command(command, limit, stdin).await
}

/// Run the program `list` names first, each item after it one argument,
/// `stdin` on its standard input, for no longer than `limit`, and say how
/// it ended, as [`run_line`] does. No shell is started: nothing in `list`
/// is split or quoted. An empty list is a command that could not be
/// started.
pub async fn run_list(list: &[String], limit: Duration, stdin: Vec<u8>) -> Ran {
    let Some((program, arguments)) = list.split_first() else {
        return Ran::none(command_not_started("the list names no program"));
    };
    let mut command = Command::new(program);
    command.args(arguments);
    run_command(command, limit, stdin).await
}

/// Run `command`, `input` on its standard input, for no longer than
/// `limit`: the body of [`run_line`] and [`run_list`].
async fn run_command(mut command: Command, limit: Duration, input: Vec<u8>) -> Ran {
    let spawned = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => return Ran::none(command_not_started(&error.to_string())),
    };
    let id = child.id();

    // Written while the output is read, so neither side waits on a full
    // pipe. A command that does not read its stdin is not failed for that:
    // its exit status says how it went.
    let stdin = child.stdin.take();
    let fed = async move {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(&input).await;
        }
    };
    let ended = async { tokio::join!(child.wait_with_output(), fed).0 };
    tokio::pin!(ended);
    // Declared after the command, so dropped before it: the group is killed
    // while its leader's ID is still the leader's.
    let group = Group::led_by(id);

    let Ok(output) = tokio::time::timeout(limit, &mut ended).await else {
        drop(group);
        return Ran::none(command_out_of_time(limit));
    };
    group.done();
    match output {
        Ok(output) => Ran {
            exit: Ok(output.status),
            stdout: output.stdout,
            stderr: output.stderr,
        },
        Err(error) => Ran::none(format!("the command could not be waited for: {error}")),
    }
}

/// Run `leaf`'s command with `effect` on its stdin, and read the object it
/// printed.
///
/// The command leads a process group of its own. When `leaf`'s limit passes
/// before the command is done, or this future is dropped, as it is when the
/// host stops, the whole group is killed.
async fn run(leaf: &Leaf, effect: &Envelope) -> Result<Said, String> {
    // An envelope that was read from JSON is written as JSON.
    let input = serde_json::to_vec(effect).unwrap_or_default();
    let Some(command) = &leaf.command else {
        return Err(command_not_started("the leaf names no command"));
    };
    let ran = run_line(command, leaf.limit, input).await;
    let status = ran.exit?;
    let words = status.to_string();
    command_outcome(exit_of(status, &words), &ran.stdout, &ran.stderr)
}
