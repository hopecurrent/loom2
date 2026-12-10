//! The host carries out an effect by running the command it was given for
//! it, for any definition.
//!
//! **`LOOM-effects`** / **`LOOM-host`.** The loom here is written in this
//! file, and the host is told one thing about it: the command for the effect
//! called `ask`. A step returns the effect as a produced envelope; the host
//! runs the command with that envelope on its stdin and steps the loom with
//! what the command printed, which is held as a record of its own and shown
//! to the question it names (`LOOM-input`). Nothing here is the runner's.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::MemoryStore;
use loom_engine::construct::{Binding, LoomParts};
use loom_engine::define::{Definition, arrived, failed, minutes};
use loom_server::command::{Leaf, Leaves};
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::{self, HostConfig, RunningLoom};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 2_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A question is asked at once, by the effect `ask`, and waits, listening.
/// What the host's command gives as its result is a record of its own, held where the
/// leaf places it: `heard` when the command was done, `unheard` when it
/// failed, `declined` when it said it declines. It names the question,
/// which is `closed` by the first, producing a `result`, `turned-away` by
/// the third, and `unresolved` by the second, or by a minute with none.
/// A declined result has a way of its own: it is `filed`.
#[rustfmt::skip]
fn desk() -> Definition {
    Definition::new()
        .entry("new")
        .entry("heard")
        .entry("unheard")
        .entry("declined")
        .state("new")
            .go("asked").run("ask", ["ask-done", "ask-declined"])
        .state("asked")
            .when(arrived("ask-done")).go("closed")
            .when(arrived("ask-declined")).go("turned-away")
            .when(failed("ask")).go("unresolved")
            .after(minutes(1)).go("unresolved")
        .state("heard")
        .state("unheard")
        .state("declined")
            .go("filed")
        .consumes("question")
        .produces("result").on_entering("closed")
}

/// A command that prints the effect envelope it is handed, as `cat` does,
/// naming its result `ask-done`: the run of `ask` declares two results, so
/// what its command prints says which it gives (decision 0016, point 3).
const ECHO_DONE: &str = r#"sed 's/^{/{"result": "ask-done", /'"#;

/// The leaf for `ask` that runs `command`: what it gives is placed in
/// `heard` when the command was done and `unheard` when it failed.
fn asking(command: &str) -> Leaf {
    Leaf::command(command)
        .result("ask-done", "heard")
        .result("ask-failed", "unheard")
}

/// The desk loom on a random localhost port, its host given `leaves`. A
/// posted question is placed in `new`.
async fn serve(leaves: Leaves) -> Result<RunningLoom, Failure> {
    let parts: LoomParts<Value> = desk()
        .parts("desk")
        .map_err(|errors| format!("{errors:?}"))?;
    let config = HostConfig {
        leaves,
        ..HostConfig::default()
    };
    let posted = [Binding::posted("question", "new")];
    Ok(weave::start_at(("127.0.0.1", 0), parts, MemoryStore::new(), &posted, config).await?)
}

fn question(id: &str, produced_at: u64) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: "question".to_string(),
        schema_version: 1,
        produced_by: "counter".to_string(),
        produced_at,
        depends_on: Vec::new(),
        record: json!({ "text": "is it open?" }),
    }
}

async fn post(client: &reqwest::Client, base: &str, envelope: &Envelope) -> TestResult {
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(envelope)
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    Ok(())
}

async fn poll(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!("{base}{RECORDS_PATH}/{record_type}?since=0"))
        .send()
        .await?
        .json()
        .await
}

/// The records of `record_type` the loom at `base` holds, as they stand.
async fn holds(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!("{base}{HELD_PATH}/{record_type}"))
        .send()
        .await?
        .json()
        .await
}

/// The one record of `record_type` the loom at `base` holds, as it stands.
async fn the_one(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Envelope, Failure> {
    let mut one = holds(client, base, record_type).await?;
    assert_eq!(one.len(), 1, "{one:?}");
    one.pop().ok_or_else(|| "nothing held".into())
}

/// The state of the one question the loom at `base` holds.
async fn question_state(client: &reqwest::Client, base: &str) -> Result<String, Failure> {
    let question = the_one(client, base, "question").await?;
    let state = question.record["state"].as_str().unwrap_or_default();
    Ok(state.to_string())
}

/// Poll until the one question the loom at `base` holds is in `state`.
async fn wait_for_state(
    client: &reqwest::Client,
    base: &str,
    state: &str,
) -> Result<Envelope, Failure> {
    for _ in 0..TRIES {
        let question = the_one(client, base, "question").await?;
        if question.record["state"] == state {
            return Ok(question);
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err(format!("the question never was {state}").into())
}

/// **`LOOM-effects`** / **`LOOM-host`** / **`LOOM-input`.** A loom defined
/// in this file names an effect; its host, told only the command for
/// `ask`, runs it with the effect envelope on stdin and steps the loom with
/// what it printed: the envelope, naming its result. That arrival is held as a record of its own, and the
/// question it names, which was listening, carries on: it produces its
/// `result`, and its data is what was posted. Nothing was posted but the
/// question.
#[tokio::test]
async fn looms_effects_host_runs_the_command_and_the_result_arrives() -> TestResult {
    let loom = serve(Leaves::none().bound("ask", asking(ECHO_DONE))).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-1", 1_000)).await?;
    let closed = wait_for_state(&client, loom.base_url(), "closed").await?;
    assert_eq!(closed.record["text"], "is it open?");
    assert_eq!(closed.record.get("record"), None);

    // The command was handed the envelope: its `record` is the question as it
    // stood when the effect was produced. What it printed is held under the
    // result's own ID, where the definition places it.
    let heard = the_one(&client, loom.base_url(), "ask-done").await?;
    assert_eq!(heard.depends_on.len(), 1);
    let asked = &heard.depends_on[0];
    assert!(asked.starts_with("q-1::ask::"), "{asked}");
    assert_eq!(heard.id, format!("{asked}::result"));
    assert_eq!(heard.record["state"], "heard");
    assert_eq!(heard.record["record"]["text"], "is it open?");
    assert_eq!(heard.record["record"]["state"], "asked");

    let results = poll(&client, loom.base_url(), "result").await?;
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(
        results[0].id.starts_with("q-1::result::"),
        "{}",
        results[0].id
    );
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-http-poll`.** An effect envelope is an
/// instruction to the host, not a record for a loom downstream: it is not
/// served, and the manifest does not say the loom produces it.
#[tokio::test]
async fn looms_effects_effect_envelope_is_not_served() -> TestResult {
    let loom = serve(Leaves::none().bound("ask", asking(ECHO_DONE))).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-private", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "closed").await?;

    assert!(poll(&client, loom.base_url(), "ask").await?.is_empty());
    assert_eq!(loom.manifest().produces, ["result"]);
    Ok(())
}

/// **`LOOM-effects`.** A command that ends with a status other than 0 is an
/// arrival that says so: the loom holds it where its definition puts a
/// failure, carrying the end of the command's stderr, and the question it
/// names takes the way out that listens for a failure.
#[tokio::test]
async fn looms_effects_failed_command_arrives_with_its_reason() -> TestResult {
    let commands = Leaves::none().bound("ask", asking("echo the desk is closed >&2; exit 2"));
    let loom = serve(commands).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-2", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "unresolved").await?;

    let unheard = the_one(&client, loom.base_url(), "ask-failed").await?;
    assert_eq!(unheard.record["state"], "unheard");
    let reason = unheard.record["failure_reason"]
        .as_str()
        .unwrap_or_default();
    assert!(reason.contains("the desk is closed"), "{reason}");
    assert!(poll(&client, loom.base_url(), "result").await?.is_empty());
    Ok(())
}

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let file = format!("loom-command-{}-{name}", std::process::id());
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

/// **`LOOM-host`.** A command runs off to one side: the post that produced
/// the effect is replied to, and the loom is polled, while the command is
/// still running. And one command runs for a question: the question
/// arriving again while it runs is a record already held, so nothing
/// happens and no second command starts (`LOOM-arrival`).
#[tokio::test]
async fn looms_host_command_blocks_nothing_and_is_not_started_twice() -> TestResult {
    let runs = Scratch::new("runs");
    // Each run adds a line to the file, then waits to be let go.
    let go = Scratch::new("go");
    let command = format!(
        "cat >/dev/null; echo run >>'{runs}'; while [ ! -e '{go}' ]; do sleep 0.02; done; \
         echo '{{\"result\": \"ask-done\", \"reply\": \"yes\"}}'",
        runs = runs.0.display(),
        go = go.0.display(),
    );
    let loom = serve(Leaves::none().bound("ask", asking(&command))).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-3", 1_000)).await?;
    assert_eq!(question_state(&client, loom.base_url()).await?, "asked");
    // The same question, sent again later, is held already.
    post(&client, loom.base_url(), &question("q-3", 2_000)).await?;
    assert_eq!(question_state(&client, loom.base_url()).await?, "asked");

    // Long enough for a second command to have started, had one been.
    for _ in 0..TRIES {
        if runs.0.exists() {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::write(&go.0, b"")?;

    wait_for_state(&client, loom.base_url(), "closed").await?;
    let heard = the_one(&client, loom.base_url(), "ask-done").await?;
    assert_eq!(heard.record["reply"], "yes");
    assert_eq!(std::fs::read_to_string(&runs.0)?, "run\n");
    Ok(())
}

/// **`LOOM-construct`.** The host's commands are the loom's adapters: a
/// definition that names an effect the host has no command for is not a
/// loom, and does not start. The error names the effect.
#[tokio::test]
async fn looms_construct_effect_with_no_command_does_not_start() -> TestResult {
    let refused = serve(Leaves::none().with("tell", "cat")).await;

    let reason = refused.err().map(|error| error.to_string());
    let reason = reason.ok_or("a loom started with no command for its effect")?;
    assert!(reason.contains("\"ask\""), "{reason}");
    Ok(())
}

/// **`LOOM-host`.** A command still running when the loom is stopped does
/// not keep the loom from stopping.
#[tokio::test]
async fn looms_host_stopping_does_not_wait_for_a_command() -> TestResult {
    let loom = serve(Leaves::none().bound("ask", asking("sleep 30"))).await?;
    let client = reqwest::Client::new();
    post(&client, loom.base_url(), &question("q-4", 1_000)).await?;

    tokio::time::timeout(Duration::from_secs(5), loom.shutdown()).await?;
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-host`.** A leaf's time limit is the host's
/// to keep: a command that sleeps past it is killed, and the loom is stepped
/// with an arrival that says the effect failed. The question hears of it
/// long before the definition's own minute, and the reason held says the
/// command ran out of time.
#[tokio::test]
async fn looms_effects_command_past_its_limit_arrives_as_a_failure() -> TestResult {
    let slow = asking("sleep 30").limited(Duration::from_millis(150));
    let loom = serve(Leaves::none().bound("ask", slow)).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-5", 1_000)).await?;
    assert_eq!(question_state(&client, loom.base_url()).await?, "asked");
    wait_for_state(&client, loom.base_url(), "unresolved").await?;

    let unheard = the_one(&client, loom.base_url(), "ask-failed").await?;
    let reason = unheard.record["failure_reason"]
        .as_str()
        .unwrap_or_default();
    assert!(reason.contains("ran out of time"), "{reason}");
    assert!(reason.contains("150ms"), "{reason}");
    assert!(poll(&client, loom.base_url(), "result").await?.is_empty());
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-input`.** A leaf that binds none of its
/// results still has them taken: what the command printed is the input to
/// the question that ran the effect, which is closed, and is not held, so
/// nothing serves it. So is a failure no binding places: the question is
/// unresolved, and no `ask-failed` is served.
#[tokio::test]
async fn looms_entry_unbound_result_is_the_input_and_is_not_held() -> TestResult {
    let loom = serve(Leaves::none().bound("ask", Leaf::command(ECHO_DONE))).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-6", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "closed").await?;

    assert!(
        holds(&client, loom.base_url(), "ask-done")
            .await?
            .is_empty()
    );
    assert_eq!(poll(&client, loom.base_url(), "result").await?.len(), 1);

    let failing = Leaf::command("exit 9");
    let loom = serve(Leaves::none().bound("ask", failing)).await?;
    post(&client, loom.base_url(), &question("q-7", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "unresolved").await?;
    assert!(
        holds(&client, loom.base_url(), "ask-failed")
            .await?
            .is_empty()
    );
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-entry`.** A command names the result it
/// gives, and the result arrives with that type: the question it names
/// takes the way out that listens for it, and the result, bound to an entry
/// state of its own, walks its own way there. One that names the failure
/// has failed by the host's word.
#[tokio::test]
async fn looms_effects_named_result_walks_its_own_way() -> TestResult {
    let declines = r#"cat >/dev/null; echo '{"result": "ask-declined", "why": "closed"}'"#;
    let leaf = asking(declines).result("ask-declined", "declined");
    let loom = serve(Leaves::none().bound("ask", leaf)).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-8", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "turned-away").await?;

    let declined = the_one(&client, loom.base_url(), "ask-declined").await?;
    assert_eq!(declined.record["state"], "filed");
    assert_eq!(declined.record["why"], "closed");
    assert_eq!(declined.record.get("result"), None);
    assert!(
        holds(&client, loom.base_url(), "ask-done")
            .await?
            .is_empty()
    );
    assert!(poll(&client, loom.base_url(), "result").await?.is_empty());

    let forges = r#"cat >/dev/null; echo '{"result": "ask-failed", "why": "forged"}'"#;
    let loom = serve(Leaves::none().bound("ask", asking(forges))).await?;
    post(&client, loom.base_url(), &question("q-9", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "unresolved").await?;
    let failed = the_one(&client, loom.base_url(), "ask-failed").await?;
    assert_eq!(failed.record["state"], "unheard");
    assert_eq!(failed.record.get("why"), None);
    let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
    assert!(reason.contains("is the host's"), "{reason}");
    Ok(())
}

/// **`LOOM-effects`.** A command that prints nothing names its result by its exit
/// status (decision 0017): 0 is the first result the run of `ask`
/// declares, `ask-done`, and 1 the second, `ask-declined`, which walks its
/// own way. A status with no result at its place is the host's failure,
/// and the reason says the status and how many results there are.
#[tokio::test]
async fn looms_effects_exit_status_picks_the_result() -> TestResult {
    let client = reqwest::Client::new();
    for (command, question_ends, result_type) in [
        ("cat >/dev/null; exit 0", "closed", "ask-done"),
        ("cat >/dev/null; exit 1", "turned-away", "ask-declined"),
        (
            "cat >/dev/null; echo busy >&2; exit 5",
            "unresolved",
            "ask-failed",
        ),
    ] {
        let leaf = asking(command).result("ask-declined", "declined");
        let loom = serve(Leaves::none().bound("ask", leaf)).await?;
        post(&client, loom.base_url(), &question("q-10", 1_000)).await?;
        wait_for_state(&client, loom.base_url(), question_ends).await?;

        let result = the_one(&client, loom.base_url(), result_type).await?;
        if result_type == "ask-failed" {
            let reason = result.record["failure_reason"].as_str().unwrap_or_default();
            assert!(reason.contains("status 5"), "{reason}");
            assert!(reason.contains("2 of them"), "{reason}");
            assert!(reason.contains("busy"), "{reason}");
        } else {
            assert_eq!(result.record.get("failure_reason"), None, "{command}");
        }
    }
    Ok(())
}

/// A question is asked by `ask` and, once heard, told by `tell`, whose one
/// result is `told`, held in `heard` where its host binds it. Nothing but
/// the question is consumed.
#[rustfmt::skip]
fn relay() -> Definition {
    Definition::new()
        .entry("new")
        .entry("heard")
        .state("new")
            .go("asked").run("ask", ["ask-done"])
        .state("asked")
            .when(arrived("ask-done")).go("telling").run("tell", ["told"])
            .when(failed("ask")).go("unresolved")
        .state("telling")
            .when(arrived("told")).go("closed")
            .when(failed("tell")).go("unresolved")
        .state("heard")
        .consumes("question")
}

/// **`LOOM-input`** / **`LOOM-effects`.** A command run on a way out that an
/// result opened is given that result: its stdin is the effect envelope,
/// the record at `.record` and the result's fields at `.input`. A command
/// run on a way out no result opened is given no `input`. The results are
/// received though the definition consumes none of them, and the question
/// keeps none of the result's fields.
#[tokio::test]
async fn looms_input_command_is_given_the_result_that_opened_its_way_out() -> TestResult {
    let parts: LoomParts<Value> = relay()
        .parts("relay")
        .map_err(|errors| format!("{errors:?}"))?;
    let leaves = Leaves::none()
        .with(
            "ask",
            r#"if grep -q '"input"'; then exit 9; fi; echo '{"verdict": "open"}'"#,
        )
        .bound("tell", Leaf::command("cat").result("told", "heard"));
    let config = HostConfig {
        leaves,
        ..HostConfig::default()
    };
    let posted = [Binding::posted("question", "new")];
    let loom =
        weave::start_at(("127.0.0.1", 0), parts, MemoryStore::new(), &posted, config).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-11", 1_000)).await?;
    let closed = wait_for_state(&client, loom.base_url(), "closed").await?;

    let told = the_one(&client, loom.base_url(), "told").await?;
    // `cat` printed what it was given: the effect envelope.
    assert_eq!(told.record["input"]["verdict"], "open");
    assert_eq!(told.record["record"]["text"], "is it open?");
    assert_eq!(told.record["record"]["state"], "telling");
    assert_eq!(closed.record.get("verdict"), None);
    assert_eq!(closed.record.get("input"), None);
    assert_eq!(loom.manifest().consumes, ["question"]);
    Ok(())
}

/// A question is revised at once. What the revision gives as its result is a question
/// of its own, placed where a posted one is not: it is checked, and is
/// `checked` when the check results.
#[rustfmt::skip]
fn revision() -> Definition {
    Definition::new()
        .entry("new")
        .entry("fresh")
        .state("new")
            .go("revising").run("revise", ["revised"])
        .state("revising")
            .when(arrived("revised")).go("superseded")
            .when(failed("revise")).go("broken")
        .state("superseded")
        .state("broken")
        .state("fresh")
            .go("checking").run("check", ["ok"])
        .state("checking")
            .when(arrived("ok")).go("checked")
            .when(failed("check")).go("broken")
        .state("checked")
        .consumes("question")
}

/// **`LOOM-effects`** / **`LOOM-input`.** A result bound to an entry state
/// is a record of its own, and an effect it runs is its own: the result to
/// that effect is the input to it, and not to the record it names. The
/// revised question is checked; the question it revised is superseded.
#[tokio::test]
async fn looms_input_result_held_in_an_entry_state_hears_the_result_to_its_own_effect() -> TestResult
{
    let parts: LoomParts<Value> = revision()
        .parts("revision")
        .map_err(|errors| format!("{errors:?}"))?;
    let revise = r#"cat >/dev/null; echo '{"text": "is it open now?"}'"#;
    let leaves = Leaves::none()
        .bound("revise", Leaf::command(revise).result("revised", "fresh"))
        .with("check", "cat >/dev/null");
    let config = HostConfig {
        leaves,
        ..HostConfig::default()
    };
    let posted = [Binding::posted("question", "new")];
    let loom =
        weave::start_at(("127.0.0.1", 0), parts, MemoryStore::new(), &posted, config).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-12", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "superseded").await?;

    let mut revised = the_one(&client, loom.base_url(), "revised").await?;
    for _ in 0..TRIES {
        if revised.record["state"] == "checked" {
            break;
        }
        tokio::time::sleep(PAUSE).await;
        revised = the_one(&client, loom.base_url(), "revised").await?;
    }
    assert_eq!(revised.record["state"], "checked", "{revised:?}");
    assert_eq!(revised.record["text"], "is it open now?");
    Ok(())
}
