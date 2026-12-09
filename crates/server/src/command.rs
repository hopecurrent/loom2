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

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::construct::{Binding, Run};
use loom_engine::serve::{
    Exit, LEAF_SENDER, Said, command_not_started, command_out_of_time, command_outcome, leaf_result,
};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// The `producedBy` of what a command gave as its result.
pub const SENDER: &str = LEAF_SENDER;

/// How long a command may run when its leaf writes no limit: thirty minutes.
///
/// It is as long as the built-in runner waits for its work before it gives
/// the lease up, so a host that is told no limit kills no command a
/// definition is still waiting for.
pub const DEFAULT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// The entry state of each of a leaf's results that has a way of its own,
/// by the result's record type.
pub type Results = BTreeMap<String, String>;

/// A leaf: what a host binds to one effect. Today it is a command, how
/// long the command may run, and the entry state of each of its results
/// that has a way of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// The command line, run with `sh -c`. None when the host document
    /// names none: the run's `sh`, or the file in the leaves folder, is the
    /// command then ([`Leaves::completed`]).
    pub command: Option<String>,
    /// How long the command may run before it is killed.
    pub limit: Duration,
    /// **`LOOM-entry`.** The entry state of each result bound to one, by
    /// its record type: `<effect>-failed` among them when the failure has a
    /// way of its own. A result bound to none is the input to the record
    /// that ran the effect, and is not kept.
    pub results: Results,
}

impl Leaf {
    /// The leaf that runs `command`, for no longer than [`DEFAULT_LIMIT`],
    /// with no result bound to an entry state.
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

/// Which leaf carries out which effect: what a host is told, and all it
/// knows about an effect.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Leaves(Vec<(String, Leaf)>);

impl Leaves {
    /// No leaf: the host carries out no effect.
    #[must_use]
    pub const fn none() -> Self {
        Self(Vec::new())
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
        self.0.push((effect.into(), leaf));
        self
    }

    /// The name of each effect a leaf is given for.
    pub fn effects(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(effect, _)| effect.as_str())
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
        self.0
            .iter()
            .find(|(name, _)| name == effect)
            .map(|(_, leaf)| leaf)
    }

    /// These leaves, with a command for every effect `runs` run and every
    /// effect a leaf is given for (decision 0017). The command for an
    /// effect is the first of:
    ///
    /// 1. the one its leaf here names, as the host document wrote it;
    /// 2. the `sh` a run of it carries, as the definition wrote it;
    /// 3. the file `leaves/<effect>` in `folder`, run by its path.
    ///
    /// No rule depends on where the definition came from. A leaf found so
    /// has [`DEFAULT_LIMIT`] and binds no result, unless the host document
    /// gave a leaf for the effect that names no command: its limit and
    /// results stand.
    ///
    /// # Errors
    ///
    /// The first effect with no command from any of the three, naming the
    /// effect and the three places looked.
    pub fn completed(self, runs: &[Run], folder: &Path) -> Result<Self, String> {
        let mut effects: Vec<String> = self.0.iter().map(|(effect, _)| effect.clone()).collect();
        for run in runs {
            if !effects.contains(&run.effect) {
                effects.push(run.effect.clone());
            }
        }
        effects
            .into_iter()
            .map(|effect| {
                let mut leaf = self.of(&effect).cloned().unwrap_or_else(Leaf::unnamed);
                if leaf.command.is_none() {
                    leaf.command = Some(find_command(&effect, runs, folder)?);
                }
                Ok((effect, leaf))
            })
            .collect()
    }
}

/// The command for `effect` when the host document names none: the `sh`
/// a run of it carries, else the file `leaves/<effect>` in `folder`, as a
/// quoted path.
fn find_command(effect: &str, runs: &[Run], folder: &Path) -> Result<String, String> {
    let carried = runs
        .iter()
        .filter(|run| run.effect == effect)
        .find_map(|run| run.sh.clone());
    if let Some(sh) = carried {
        return Ok(sh);
    }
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

impl FromIterator<(String, Leaf)> for Leaves {
    fn from_iter<I: IntoIterator<Item = (String, Leaf)>>(pairs: I) -> Self {
        Self(pairs.into_iter().collect())
    }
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
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| command_not_started(&error.to_string()))?;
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

    let Ok(output) = tokio::time::timeout(leaf.limit, &mut ended).await else {
        drop(group);
        return Err(command_out_of_time(leaf.limit));
    };
    group.done();
    let output = output.map_err(|error| format!("the command could not be waited for: {error}"))?;

    let words = output.status.to_string();
    let exit = output
        .status
        .code()
        .map_or(Exit::Otherwise(&words), Exit::Status);
    command_outcome(exit, &output.stdout, &output.stderr)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn effect() -> Envelope {
        Envelope {
            input: None,
            id: "r1::ask".to_string(),
            envelope_type: "ask".to_string(),
            schema_version: 1,
            produced_by: "loom::test".to_string(),
            produced_at: 4_200,
            depends_on: vec!["r1".to_string()],
            record: json!({ "text": "hello" }),
        }
    }

    /// A command that prints the effect envelope it is handed, as `cat`
    /// does, naming its result `ask-done`.
    const ECHO_DONE: &str = r#"sed 's/^{/{"result": "ask-done", /'"#;

    /// The results the run of `ask` declares in these tests.
    fn results() -> Vec<String> {
        vec!["ask-done".to_string(), "ask-declined".to_string()]
    }

    /// What `leaf` gave for `effect`, the run of `ask` declaring
    /// [`results`]. Every run declares results, so something arrives.
    async fn carried(leaf: &Leaf, effect: &Envelope) -> Envelope {
        let result = carry_out(leaf, &results(), effect).await;
        result.unwrap_or_else(|| effect.clone())
    }

    /// **`LOOM-host`.** `--run` reads `<effect>=<command>`: the first `=`
    /// divides them, so a command line may have its own, and neither side
    /// may be empty.
    #[test]
    fn looms_host_run_flag_reads_an_effect_and_its_command() {
        assert_eq!(
            parse("work=A=1 scripts/work --fast"),
            Ok(("work".to_string(), "A=1 scripts/work --fast".to_string()))
        );
        for wrong in ["work", "=cat", "work=", "work=  ", ""] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
    }

    /// **`LOOM-host`.** The first leaf given for an effect is the one used,
    /// and an effect no leaf was given for has none. A leaf that writes no
    /// limit has [`DEFAULT_LIMIT`].
    #[test]
    fn looms_host_leaves_are_found_by_effect_name() {
        let quick = Leaf::command("true").limited(Duration::from_secs(5));
        let leaves = Leaves::none()
            .with("ask", "cat")
            .with("ask", "false")
            .bound("tell", quick.clone());

        assert_eq!(leaves.of("ask"), Some(&Leaf::command("cat")));
        assert_eq!(leaves.of("ask").map(|leaf| leaf.limit), Some(DEFAULT_LIMIT));
        assert_eq!(leaves.of("tell"), Some(&quick));
        assert_eq!(leaves.of("shout"), None);
        assert_eq!(leaves.effects().collect::<Vec<_>>(), ["ask", "ask", "tell"]);
        assert_eq!(Leaves::default(), Leaves::none());
        assert_eq!(
            Leaves::from_iter([("tell".to_string(), quick.clone())]).of("tell"),
            Some(&quick)
        );
    }

    /// Whether the process `id` is still there. Signal 0 asks without
    /// sending anything.
    fn alive(id: &str) -> bool {
        id.trim()
            .parse()
            .is_ok_and(|id| nix::sys::signal::kill(Pid::from_raw(id), None).is_ok())
    }

    /// Wait, for a bounded time, until `file` holds something, and read it.
    async fn written(file: &std::path::Path) -> String {
        for _ in 0..2_000 {
            match std::fs::read_to_string(file) {
                Ok(text) if text.ends_with('\n') => return text,
                _ => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
        String::new()
    }

    /// Wait, for a bounded time, until the process `id` is gone.
    async fn gone(id: &str) -> bool {
        for _ in 0..2_000 {
            if !alive(id) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        false
    }

    /// A file in the temporary directory for this test, removed when
    /// dropped.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let file = format!("loom-leaf-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(file);
            let _ = std::fs::remove_file(&path);
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// **`LOOM-effects`.** A command still running when its limit passes is
    /// killed, and the effect has failed: the arrival is `<effect>-failed`
    /// and its reason says the command ran out of time, and what its limit
    /// was. The host waited the limit, not the half minute the command
    /// would have slept.
    #[tokio::test]
    async fn looms_effects_command_past_its_limit_is_killed_and_has_failed() {
        let leaf = Leaf::command("sleep 30").limited(Duration::from_millis(200));
        let started = std::time::Instant::now();

        let failed = carried(&leaf, &effect()).await;

        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(failed.id, "r1::ask::result");
        assert_eq!(failed.envelope_type, "ask-failed");
        let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
        assert!(reason.contains("ran out of time"), "{reason}");
        assert!(reason.contains("200ms"), "{reason}");
    }

    /// **`LOOM-effects`.** The limit kills the whole process group, not only
    /// the shell: a process the command started, and one that process
    /// started, are gone too. The command here ends at once and leaves a
    /// grandchild holding its stdout, so it is the grandchild the host is
    /// waiting for when the limit passes.
    #[tokio::test]
    async fn looms_effects_limit_kills_what_the_command_started() {
        let ids = Scratch::new("ids");
        // The shell starts a second shell in the background, which starts a
        // sleep and waits for it. Each writes its process ID.
        let command = format!(
            "sh -c 'echo $$ >>{ids}; sleep 30 & echo $! >>{ids}; wait' & echo $$ >>{ids}",
            ids = ids.0.display()
        );
        let leaf = Leaf::command(command).limited(Duration::from_millis(400));

        let running = tokio::spawn(async move { carried(&leaf, &effect()).await });
        let mut started = String::new();
        for _ in 0..2_000 {
            started = written(&ids.0).await;
            if started.lines().count() == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let started: Vec<&str> = started.lines().collect();
        assert_eq!(started.len(), 3, "{started:?}");
        // The child and the grandchild are running before the limit passes.
        assert!(started.iter().filter(|id| alive(id)).count() >= 2);

        let failed = running.await.ok();

        let reason = failed
            .as_ref()
            .and_then(|failed| failed.record["failure_reason"].as_str())
            .unwrap_or_default();
        assert!(reason.contains("ran out of time"), "{reason}");
        for id in started {
            assert!(gone(id).await, "process {id} outlived the limit");
        }
    }

    /// **`LOOM-host`.** A command dropped before it is done, as it is when
    /// its host stops, is killed with everything it started.
    #[tokio::test]
    async fn looms_host_command_dropped_is_killed_with_what_it_started() {
        let ids = Scratch::new("dropped");
        let command = format!("sleep 30 & echo $! >>{ids}; wait", ids = ids.0.display());
        let leaf = Leaf::command(command);

        let running = tokio::spawn(async move { carried(&leaf, &effect()).await });
        let started = written(&ids.0).await;
        assert!(alive(&started), "{started:?}");
        running.abort();

        assert!(gone(&started).await, "process {started} outlived its host");
    }

    /// **`LOOM-effects`.** A command that ends within its limit is not
    /// killed, and neither is what it left running in the background.
    #[tokio::test]
    async fn looms_effects_command_done_in_time_leaves_its_background_alone() {
        let ids = Scratch::new("background");
        let command = format!(
            "sleep 30 >/dev/null 2>&1 & echo $! >>{ids}; echo '{{\"result\": \"ask-done\"}}'",
            ids = ids.0.display()
        );
        let leaf = Leaf::command(command).limited(Duration::from_secs(20));

        let done = carried(&leaf, &effect()).await;

        assert_eq!(done.envelope_type, "ask-done");
        let started = written(&ids.0).await;
        assert!(alive(&started), "{started:?}");
        if let Ok(id) = started.trim().parse() {
            let _ = nix::sys::signal::kill(Pid::from_raw(id), Signal::SIGKILL);
        }
    }

    /// **`LOOM-effects`** / **`LOOM-arrival`.** The command is handed the
    /// effect envelope on stdin, and what it prints comes back as an
    /// arrival whose identity is the effect envelope's: carried out twice,
    /// it is the same arrival twice.
    #[tokio::test]
    async fn looms_effects_command_result_is_an_arrival_named_for_the_effect() {
        let effect = effect();

        let arrival = carried(&Leaf::command(ECHO_DONE), &effect).await;

        assert_eq!(arrival.id, "r1::ask::result");
        assert_eq!(arrival.envelope_type, "ask-done");
        assert_eq!(arrival.produced_by, SENDER);
        assert_eq!(arrival.produced_at, 4_200);
        assert_eq!(arrival.depends_on, ["r1::ask"]);
        // It printed what it was handed, the effect envelope, naming its
        // result: the name is not kept.
        assert_eq!(
            serde_json::to_value(&effect).ok(),
            Some(arrival.record.clone())
        );
        assert_eq!(carried(&Leaf::command(ECHO_DONE), &effect).await, arrival);
    }

    /// **`LOOM-effects`.** A command that ends with a status other than 0
    /// is an arrival that says it failed, with the end of its stderr as the
    /// reason. So is one that prints something other than one JSON object,
    /// and one that does not read its stdin is judged by its status alone.
    #[tokio::test]
    async fn looms_effects_command_that_fails_is_an_arrival_that_says_why() {
        let failed = carried(&Leaf::command("echo no such branch >&2; exit 3"), &effect()).await;
        assert_eq!(failed.id, "r1::ask::result");
        assert_eq!(failed.envelope_type, "ask-failed");
        let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
        assert!(reason.contains("no such branch"), "{reason}");
        assert!(reason.contains('3'), "{reason}");

        for (command, says) in [
            ("echo done", "no JSON record"),
            ("echo '[1, 2]'", "not an object"),
        ] {
            let failed = carried(&Leaf::command(command), &effect()).await;
            assert_eq!(failed.envelope_type, "ask-failed", "{command}");
            let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
            assert!(reason.contains(says), "{command}: {reason}");
        }

        let done = r#"echo '{"result": "ask-done", "reply": 1}'"#;
        let done = carried(&Leaf::command(done), &effect()).await;
        assert_eq!(done.envelope_type, "ask-done");
        assert_eq!(done.record, json!({ "reply": 1 }));
    }

    /// **`LOOM-result`.** A command says which result it gives with a
    /// top-level `result`: the arrival has that type, under the same
    /// identity, and the key is not kept on the record. A command that
    /// prints a record naming none, when its run declares more than one
    /// result, has failed, and the reason lists the results declared; when
    /// its run declares one, it gives that one.
    #[tokio::test]
    async fn looms_effects_command_names_its_result() {
        let declined = r#"echo '{"result": "ask-declined", "why": "closed"}'"#;
        let arrival = carried(&Leaf::command(declined), &effect()).await;

        assert_eq!(arrival.id, "r1::ask::result");
        assert_eq!(arrival.envelope_type, "ask-declined");
        assert_eq!(arrival.depends_on, ["r1::ask"]);
        assert_eq!(arrival.record, json!({ "why": "closed" }));

        let plain = Leaf::command(r#"echo '{"why": "open"}'"#);
        let unnamed = carried(&plain, &effect()).await;
        assert_eq!(unnamed.envelope_type, "ask-failed");
        let reason = unnamed.record["failure_reason"]
            .as_str()
            .unwrap_or_default();
        assert!(reason.contains("does not name its result"), "{reason}");
        assert!(
            reason.contains(r#"["ask-done", "ask-declined"]"#),
            "{reason}"
        );
        let one = ["ask-done".to_string()];
        let only = carry_out(&plain, &one, &effect()).await;
        let only = only.unwrap_or_else(effect);
        assert_eq!(only.envelope_type, "ask-done");
        assert_eq!(only.record, json!({ "why": "open" }));
        let named_done = r#"echo '{"result": "ask-done"}'"#;
        let named_done = carried(&Leaf::command(named_done), &effect()).await;
        assert_eq!(named_done.envelope_type, "ask-done");
        assert_eq!(named_done.record, json!({}));
    }

    /// **`LOOM-effects`.** A command cannot give the failure: one that names
    /// `<effect>-failed`, or any result ending in `-failed`, or names its
    /// reply with what is not a name, has failed. The arrival is the host's
    /// `<effect>-failed`, its reason says why, and nothing the command
    /// printed is kept.
    #[tokio::test]
    async fn looms_effects_command_cannot_forge_the_failure() {
        for (printed, says) in [
            (r#"{"result": "ask-failed", "x": 1}"#, "\"ask-failed\""),
            (r#"{"result": "tell-failed"}"#, "\"tell-failed\""),
            (r#"{"result": ""}"#, "no name"),
            (r#"{"result": "  "}"#, "no name"),
            (r#"{"result": 7}"#, "not a name"),
            (r#"{"result": null}"#, "not a name"),
        ] {
            let command = format!("echo '{printed}'");
            let failed = carried(&Leaf::command(command), &effect()).await;

            assert_eq!(failed.id, "r1::ask::result", "{printed}");
            assert_eq!(failed.envelope_type, "ask-failed", "{printed}");
            let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
            assert!(reason.contains(says), "{printed}: {reason}");
            assert_eq!(failed.record.get("x"), None, "{printed}");
        }
    }

    /// Only the end of a long stderr is kept.
    #[test]
    fn tail_keeps_the_end() {
        use loom_engine::serve::STDERR_TAIL;

        let long = format!("{}\nthe reason\n", "x".repeat(STDERR_TAIL * 2));
        let reason = command_outcome(Exit::Otherwise("signal: 9"), b"", long.as_bytes());
        let reason = reason.err().unwrap_or_default();

        assert!(reason.ends_with("the reason"), "{reason}");
        assert!(reason.len() <= STDERR_TAIL + 60);
    }
}
