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
//! - **stdin** is the effect envelope, as JSON: its `record` is the record
//!   that moved, as it stood, unless the loom gives the effect a payload.
//! - **stdout** is one JSON object, and nothing else.
//! - **Exit status 0** says the effect was carried out. Anything else says
//!   it was not, and the end of **stderr** says why.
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
//! What the command answered comes back to the loom as an arrival, built by
//! [`carry_out`]:
//!
//! | field | value |
//! |---|---|
//! | `id` | `<effect envelope id>::result` |
//! | `type` | `<effect>-done`, or `<effect>-failed` |
//! | `producedBy` | [`SENDER`] |
//! | `producedAt` | the effect envelope's `producedAt` |
//! | `dependsOn` | the effect envelope's ID |
//! | `record` | done: the object the command printed. failed: `{"failure_reason": …}` |
//!
//! Every field of its identity is the effect envelope's, so the same effect
//! envelope carried out twice gives the same arrival twice, and the second
//! changes nothing (`LOOM-arrival`).
//!
//! **`LOOM-entry`.** A leaf is a source like any other, and the host binds
//! what it answers to entry states of the definition: the leaf's `done` is
//! the entry state of `<effect>-done`, and its `failed` that of
//! `<effect>-failed`. The definition names those states as entries and
//! consumes both types. An answer the leaf binds to no state is refused,
//! and the record that asked waits for its timeout.
//!
//! **`LOOM-input`.** The arrival is held as a record of its own. It names
//! the effect envelope, and so the record that produced the effect: that
//! record hears of it when a way out of its state listens,
//! `.when(arrived("<effect>-done"))`. Nothing the command printed is copied
//! onto the record that asked.

use std::process::Stdio;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::construct::Binding;
use loom_engine::define::write_duration;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// The `producedBy` of what a command answered.
pub const SENDER: &str = "host";

/// How much of the end of a failed command's stderr is kept as the reason,
/// in bytes.
const TAIL: usize = 2_000;

/// How long a command may run when its leaf writes no limit: thirty minutes.
///
/// It is as long as the built-in runner waits for its work before it gives
/// the lease up, so a host that is told no limit kills no command a
/// definition is still waiting for.
pub const DEFAULT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// A leaf: what a host binds to one effect. Today it is a command, how
/// long the command may run, and the entry state of each of its answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// The command line, run with `sh -c`.
    pub command: String,
    /// How long the command may run before it is killed.
    pub limit: Duration,
    /// The entry state of the answer that says the effect was carried out,
    /// `<effect>-done`. With none, that answer is refused.
    pub done: Option<String>,
    /// The entry state of the answer that says it was not,
    /// `<effect>-failed`. With none, that answer is refused.
    pub failed: Option<String>,
}

impl Leaf {
    /// The leaf that runs `command`, for no longer than [`DEFAULT_LIMIT`].
    #[must_use]
    pub fn command(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            limit: DEFAULT_LIMIT,
            done: None,
            failed: None,
        }
    }

    /// The same leaf, its `<effect>-done` answer placed in `state`.
    #[must_use]
    pub fn done(mut self, state: impl Into<String>) -> Self {
        self.done = Some(state.into());
        self
    }

    /// The same leaf, its `<effect>-failed` answer placed in `state`.
    #[must_use]
    pub fn failed(mut self, state: impl Into<String>) -> Self {
        self.failed = Some(state.into());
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

    /// **`LOOM-entry`.** Where each leaf's answers are placed: a binding for
    /// each `done` and `failed` a leaf says, with the leaf's effect as the
    /// source.
    #[must_use]
    pub fn bindings(&self) -> Vec<Binding> {
        let mut bindings = Vec::new();
        for (effect, leaf) in &self.0 {
            let answers = [("done", &leaf.done), ("failed", &leaf.failed)];
            for (outcome, state) in answers {
                if let Some(state) = state {
                    bindings.push(Binding::leaf(effect, format!("{effect}-{outcome}"), state));
                }
            }
        }
        bindings
    }

    /// The leaf that carries out `effect`, when one was given.
    #[must_use]
    pub fn of(&self, effect: &str) -> Option<&Leaf> {
        self.0
            .iter()
            .find(|(name, _)| name == effect)
            .map(|(_, leaf)| leaf)
    }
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

/// Carry out `effect` by running `leaf`'s command, and answer with the
/// arrival that says how it went: see the module for its fields.
///
/// This never fails: a command that could not be started, that ended with a
/// status other than 0, that printed something other than one JSON object,
/// or that was still running when its limit passed and was killed, is an
/// arrival of type `<effect>-failed` whose record gives the reason as
/// `failure_reason`.
pub async fn carry_out(leaf: &Leaf, effect: &Envelope) -> Envelope {
    let (outcome, record) = match run(leaf, effect).await {
        Ok(record) => ("done", record),
        Err(reason) => ("failed", json!({ "failure_reason": reason })),
    };
    Envelope {
        id: format!("{}::result", effect.id),
        envelope_type: format!("{}-{outcome}", effect.envelope_type),
        schema_version: effect.schema_version,
        produced_by: SENDER.to_string(),
        produced_at: effect.produced_at,
        depends_on: vec![effect.id.clone()],
        record,
    }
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
async fn run(leaf: &Leaf, effect: &Envelope) -> Result<Value, String> {
    // An envelope that was read from JSON is written as JSON.
    let input = serde_json::to_vec(effect).unwrap_or_default();
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(&leaf.command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("the command could not be started: {error}"))?;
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
        return Err(format!(
            "the command ran out of time: it was still running after its limit of {}, and was killed",
            write_duration(leaf.limit)
        ));
    };
    group.done();
    let output = output.map_err(|error| format!("the command could not be waited for: {error}"))?;

    if !output.status.success() {
        return Err(format!(
            "the command ended with {}: {}",
            output.status,
            tail(&output.stderr)
        ));
    }
    match serde_json::from_slice(&output.stdout) {
        Ok(record @ Value::Object(_)) => Ok(record),
        Ok(_) => Err("the command printed JSON that is not an object".to_string()),
        Err(error) => Err(format!("the command printed no JSON record: {error}")),
    }
}

/// The end of `stderr`, as words: its last [`TAIL`] bytes, trimmed.
fn tail(stderr: &[u8]) -> String {
    let from = stderr.len().saturating_sub(TAIL);
    String::from_utf8_lossy(stderr.get(from..).unwrap_or_default())
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect() -> Envelope {
        Envelope {
            id: "r1::ask".to_string(),
            envelope_type: "ask".to_string(),
            schema_version: 1,
            produced_by: "loom::test".to_string(),
            produced_at: 4_200,
            depends_on: vec!["r1".to_string()],
            record: json!({ "text": "hello" }),
        }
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

        let failed = carry_out(&leaf, &effect()).await;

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

        let running = tokio::spawn(async move { carry_out(&leaf, &effect()).await });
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

        let running = tokio::spawn(async move { carry_out(&leaf, &effect()).await });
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
            "sleep 30 >/dev/null 2>&1 & echo $! >>{ids}; echo '{{}}'",
            ids = ids.0.display()
        );
        let leaf = Leaf::command(command).limited(Duration::from_secs(20));

        let done = carry_out(&leaf, &effect()).await;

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
    async fn looms_effects_command_answer_is_an_arrival_named_for_the_effect() {
        let effect = effect();

        let arrival = carry_out(&Leaf::command("cat"), &effect).await;

        assert_eq!(arrival.id, "r1::ask::result");
        assert_eq!(arrival.envelope_type, "ask-done");
        assert_eq!(arrival.produced_by, SENDER);
        assert_eq!(arrival.produced_at, 4_200);
        assert_eq!(arrival.depends_on, ["r1::ask"]);
        // `cat` printed what it was handed: the effect envelope.
        assert_eq!(
            serde_json::to_value(&effect).ok(),
            Some(arrival.record.clone())
        );
        assert_eq!(carry_out(&Leaf::command("cat"), &effect).await, arrival);
    }

    /// **`LOOM-effects`.** A command that ends with a status other than 0
    /// is an arrival that says it failed, with the end of its stderr as the
    /// reason. So is one that prints something other than one JSON object,
    /// and one that does not read its stdin is judged by its status alone.
    #[tokio::test]
    async fn looms_effects_command_that_fails_is_an_arrival_that_says_why() {
        let failed = carry_out(&Leaf::command("echo no such branch >&2; exit 3"), &effect()).await;
        assert_eq!(failed.id, "r1::ask::result");
        assert_eq!(failed.envelope_type, "ask-failed");
        let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
        assert!(reason.contains("no such branch"), "{reason}");
        assert!(reason.contains('3'), "{reason}");

        for (command, says) in [
            ("echo done", "no JSON record"),
            ("echo '[1, 2]'", "not an object"),
            ("true", "no JSON record"),
        ] {
            let failed = carry_out(&Leaf::command(command), &effect()).await;
            assert_eq!(failed.envelope_type, "ask-failed", "{command}");
            let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
            assert!(reason.contains(says), "{command}: {reason}");
        }

        let done = carry_out(&Leaf::command("echo '{\"reply\": 1}'"), &effect()).await;
        assert_eq!(done.envelope_type, "ask-done");
        assert_eq!(done.record, json!({ "reply": 1 }));
    }

    /// Only the end of a long stderr is kept.
    #[test]
    fn tail_keeps_the_end() {
        let long = format!("{}\nthe reason\n", "x".repeat(TAIL * 2));
        let kept = tail(long.as_bytes());

        assert!(kept.ends_with("the reason"));
        assert!(kept.len() <= TAIL);
    }
}
