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
//!
//! What the command answered comes back to the loom as an arrival, built by
//! [`carry_out`]:
//!
//! | field | value |
//! |---|---|
//! | `id` | `<effect envelope id>::result` |
//! | `type` | `<effect>-done`, or `<effect>-failed` |
//! | `producedBy` | [`SENDER`], which is also the upstream it arrives from |
//! | `producedAt` | the effect envelope's `producedAt` |
//! | `dependsOn` | the effect envelope's ID |
//! | `record` | done: the object the command printed. failed: `{"failure_reason": …}` |
//!
//! Every field of its identity is the effect envelope's, so the same effect
//! envelope carried out twice gives the same arrival twice, and the second
//! changes nothing (`LOOM-arrival`). A definition places the arrival as it
//! places any other: `.enters_as("host", "<effect>-done", <state>)`, and it
//! consumes both types.

use std::process::Stdio;

use loom_core::Envelope;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// The `producedBy` of what a command answered, and the name of the upstream
/// it arrives from.
pub const SENDER: &str = "host";

/// How much of the end of a failed command's stderr is kept as the reason,
/// in bytes.
const TAIL: usize = 2_000;

/// Which command carries out which effect: what a host is told, and all it
/// knows about an effect.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Commands(Vec<(String, String)>);

impl Commands {
    /// No command: the host carries out no effect.
    #[must_use]
    pub const fn none() -> Self {
        Self(Vec::new())
    }

    /// The same commands, and `command` for the effect called `effect`. The
    /// first command given for an effect is the one run.
    #[must_use]
    pub fn with(mut self, effect: impl Into<String>, command: impl Into<String>) -> Self {
        self.0.push((effect.into(), command.into()));
        self
    }

    /// The name of each effect a command is given for.
    pub fn effects(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(effect, _)| effect.as_str())
    }

    /// The command that carries out `effect`, when one was given.
    #[must_use]
    pub fn of(&self, effect: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(name, _)| name == effect)
            .map(|(_, command)| command.as_str())
    }
}

impl FromIterator<(String, String)> for Commands {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(pairs: I) -> Self {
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

/// Carry out `effect` by running `command`, and answer with the arrival that
/// says how it went: see the module for its fields.
///
/// This never fails: a command that could not be started, that ended with a
/// status other than 0, or that printed something other than one JSON
/// object, is an arrival of type `<effect>-failed` whose record gives the
/// reason as `failure_reason`.
pub async fn carry_out(command: &str, effect: &Envelope) -> Envelope {
    let (outcome, record) = match run(command, effect).await {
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

/// Run `command` with `effect` on its stdin, and read the object it printed.
///
/// A command stopped with its host is killed, not left running.
async fn run(command: &str, effect: &Envelope) -> Result<Value, String> {
    // An envelope that was read from JSON is written as JSON.
    let input = serde_json::to_vec(effect).unwrap_or_default();
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("the command could not be started: {error}"))?;

    // Written while the output is read, so neither side waits on a full
    // pipe. A command that does not read its stdin is not failed for that:
    // its exit status says how it went.
    let stdin = child.stdin.take();
    let fed = async move {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(&input).await;
        }
    };
    let (output, ()) = tokio::join!(child.wait_with_output(), fed);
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

    /// **`LOOM-host`.** The first command given for an effect is the one
    /// run, and an effect no command was given for has none.
    #[test]
    fn looms_host_commands_are_found_by_effect_name() {
        let commands = Commands::none().with("ask", "cat").with("ask", "false");

        assert_eq!(commands.of("ask"), Some("cat"));
        assert_eq!(commands.of("tell"), None);
        assert_eq!(commands.effects().collect::<Vec<_>>(), ["ask", "ask"]);
        assert_eq!(Commands::default(), Commands::none());
    }

    /// **`LOOM-effects`** / **`LOOM-arrival`.** The command is handed the
    /// effect envelope on stdin, and what it prints comes back as an
    /// arrival whose identity is the effect envelope's: carried out twice,
    /// it is the same arrival twice.
    #[tokio::test]
    async fn looms_effects_command_answer_is_an_arrival_named_for_the_effect() {
        let effect = effect();

        let arrival = carry_out("cat", &effect).await;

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
        assert_eq!(carry_out("cat", &effect).await, arrival);
    }

    /// **`LOOM-effects`.** A command that ends with a status other than 0
    /// is an arrival that says it failed, with the end of its stderr as the
    /// reason. So is one that prints something other than one JSON object,
    /// and one that does not read its stdin is judged by its status alone.
    #[tokio::test]
    async fn looms_effects_command_that_fails_is_an_arrival_that_says_why() {
        let failed = carry_out("echo no such branch >&2; exit 3", &effect()).await;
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
            let failed = carry_out(command, &effect()).await;
            assert_eq!(failed.envelope_type, "ask-failed", "{command}");
            let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
            assert!(reason.contains(says), "{command}: {reason}");
        }

        let done = carry_out("echo '{\"reply\": 1}'", &effect()).await;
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
