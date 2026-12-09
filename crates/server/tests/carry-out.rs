//! `carry_out`: the host runs the command for an effect, within its limit,
//! and what the command gave is an arrival.

use std::time::Duration;

use loom_core::Envelope;
use loom_engine::serve::{Exit, command_outcome};
use loom_server::command::{DEFAULT_LIMIT, Leaf, Leaves, SENDER, carry_out, parse};
use nix::sys::signal::Signal;
use nix::unistd::Pid;
use serde_json::json;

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
    assert_eq!(leaves.effects().collect::<Vec<_>>(), ["ask", "tell"]);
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
