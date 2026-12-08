//! The host carries out an effect by running the command it was given for
//! it, for any definition.
//!
//! **`LOOM-effects`** / **`LOOM-host`.** The loom here is written in this
//! file, and the host is told one thing about it: the command for the effect
//! called `ask`. A step returns the effect as a produced envelope; the host
//! runs the command with that envelope on its stdin and steps the loom with
//! what the command printed. Nothing here is the runner's.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use loom_core::{Envelope, Stateful};
use loom_engine::MemoryStore;
use loom_server::command::{Leaf, Leaves};
use loom_server::construct::{Loom, LoomParts};
use loom_server::define::{Definition, minutes};
use loom_server::http::RECORDS_PATH;
use loom_server::weave::{self, HostConfig, RunningLoom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 2_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A question: a state, its text, and what came back when it was asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Question {
    state: String,
    #[serde(default)]
    text: String,
    /// What the command printed as `reply`.
    #[serde(default)]
    reply: Option<String>,
    /// What the command printed as `record`: `cat` prints the envelope it
    /// was handed, whose `record` is the question as it stood.
    #[serde(default)]
    record: Option<Value>,
    #[serde(default)]
    failure_reason: Option<String>,
}

impl Stateful for Question {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

/// A question is asked at once, by the effect `ask`, and waits. What the
/// host's command answers places it in `answered`, from where it is closed,
/// which produces an `answer`; or in `unanswered`.
#[rustfmt::skip]
fn desk() -> Definition {
    Loom::define("desk")
        .enters_at("new")
        .state("new")
            .go("asked").effects(["ask"])
        .state("asked")
            .after(minutes(1)).go("unanswered")
        .state("answered")
            .go("closed")
        .enters_as("host", "ask-done", "answered")
        .enters_as("host", "ask-failed", "unanswered")
        .consumes("question")
        .consumes("ask-done")
        .consumes("ask-failed")
        .produces("answer").on_entering("closed")
}

/// The desk loom on a random localhost port, its host given `leaves`.
async fn serve(leaves: Leaves) -> Result<RunningLoom, Failure> {
    let parts: LoomParts<Question> = desk().parts().map_err(|errors| format!("{errors:?}"))?;
    let config = HostConfig {
        leaves,
        ..HostConfig::default()
    };
    Ok(weave::start_at(("127.0.0.1", 0), parts, MemoryStore::new(), &[], config).await?)
}

fn question(id: &str, produced_at: u64) -> Envelope {
    Envelope {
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

/// The one question the loom at `base` holds, as it stands.
async fn the_question(client: &reqwest::Client, base: &str) -> Result<Question, Failure> {
    let held = poll(client, base, "question").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    Ok(serde_json::from_value(held[0].record.clone())?)
}

/// Poll until the one question the loom at `base` holds is in `state`.
async fn wait_for_state(
    client: &reqwest::Client,
    base: &str,
    state: &str,
) -> Result<Question, Failure> {
    for _ in 0..TRIES {
        let question = the_question(client, base).await?;
        if question.state == state {
            return Ok(question);
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err(format!("the question never was {state}").into())
}

/// **`LOOM-effects`** / **`LOOM-host`.** A loom defined in this file names
/// an effect; its host, told only `ask` is `cat`, runs `cat` with the effect
/// envelope on stdin and steps the loom with what `cat` printed. The
/// question is placed by that arrival and the loom carries on: it produces
/// its `answer`. Nothing was posted but the question.
#[tokio::test]
async fn looms_effects_host_runs_the_command_and_the_answer_arrives() -> TestResult {
    let loom = serve(Leaves::none().with("ask", "cat")).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-1", 1_000)).await?;
    let closed = wait_for_state(&client, loom.base_url(), "closed").await?;

    // `cat` was handed the envelope: its `record` is the question as it
    // stood when the effect was produced.
    let handed = closed.record.ok_or("the command printed no record")?;
    assert_eq!(handed["text"], "is it open?");
    assert_eq!(handed["state"], "asked");

    let answers = poll(&client, loom.base_url(), "answer").await?;
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(answers[0].id, "q-1::answer");
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-http-poll`.** An effect envelope is an
/// instruction to the host, not a record for a loom downstream: it is not
/// served, and the manifest does not say the loom produces it.
#[tokio::test]
async fn looms_effects_effect_envelope_is_not_served() -> TestResult {
    let loom = serve(Leaves::none().with("ask", "cat")).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-private", 1_000)).await?;
    wait_for_state(&client, loom.base_url(), "closed").await?;

    assert!(poll(&client, loom.base_url(), "ask").await?.is_empty());
    assert_eq!(loom.manifest().produces, ["answer"]);
    Ok(())
}

/// **`LOOM-effects`.** A command that ends with a status other than 0 is an
/// arrival that says so: the loom places the question where its definition
/// puts a failure, and the record carries the end of the command's stderr.
#[tokio::test]
async fn looms_effects_failed_command_arrives_with_its_reason() -> TestResult {
    let commands = Leaves::none().with("ask", "echo the desk is closed >&2; exit 2");
    let loom = serve(commands).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-2", 1_000)).await?;
    let unanswered = wait_for_state(&client, loom.base_url(), "unanswered").await?;

    let reason = unanswered.failure_reason.unwrap_or_default();
    assert!(reason.contains("the desk is closed"), "{reason}");
    assert!(poll(&client, loom.base_url(), "answer").await?.is_empty());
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
/// the effect is answered, and the loom is polled, while the command is
/// still running. And one command runs for an effect envelope at a time:
/// the question arriving again while it runs produces the same effect
/// envelope again and starts no second command.
#[tokio::test]
async fn looms_host_command_blocks_nothing_and_is_not_started_twice() -> TestResult {
    let runs = Scratch::new("runs");
    // Each run adds a line to the file, then waits to be let go.
    let go = Scratch::new("go");
    let command = format!(
        "cat >/dev/null; echo run >>'{runs}'; while [ ! -e '{go}' ]; do sleep 0.02; done; \
         echo '{{\"reply\": \"yes\"}}'",
        runs = runs.0.display(),
        go = go.0.display(),
    );
    let loom = serve(Leaves::none().with("ask", command)).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-3", 1_000)).await?;
    assert_eq!(the_question(&client, loom.base_url()).await?.state, "asked");
    // The same question, sent again later, is placed again and asked again.
    post(&client, loom.base_url(), &question("q-3", 2_000)).await?;
    assert_eq!(the_question(&client, loom.base_url()).await?.state, "asked");

    // Long enough for a second command to have started, had one been.
    for _ in 0..TRIES {
        if runs.0.exists() {
            break;
        }
        tokio::time::sleep(PAUSE).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::write(&go.0, b"")?;

    let closed = wait_for_state(&client, loom.base_url(), "closed").await?;
    assert_eq!(closed.reply.as_deref(), Some("yes"));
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
    let loom = serve(Leaves::none().with("ask", "sleep 30")).await?;
    let client = reqwest::Client::new();
    post(&client, loom.base_url(), &question("q-4", 1_000)).await?;

    tokio::time::timeout(Duration::from_secs(5), loom.shutdown()).await?;
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-host`.** A leaf's time limit is the host's
/// to keep: a command that sleeps past it is killed, and the loom is stepped
/// with an arrival that says the effect failed. The question is placed
/// where the definition puts a failure, long before the definition's own
/// minute, and its reason says the command ran out of time.
#[tokio::test]
async fn looms_effects_command_past_its_limit_arrives_as_a_failure() -> TestResult {
    let slow = Leaf::command("sleep 30").limited(Duration::from_millis(150));
    let loom = serve(Leaves::none().bound("ask", slow)).await?;
    let client = reqwest::Client::new();

    post(&client, loom.base_url(), &question("q-5", 1_000)).await?;
    assert_eq!(the_question(&client, loom.base_url()).await?.state, "asked");
    let unanswered = wait_for_state(&client, loom.base_url(), "unanswered").await?;

    let reason = unanswered.failure_reason.unwrap_or_default();
    assert!(reason.contains("ran out of time"), "{reason}");
    assert!(reason.contains("150ms"), "{reason}");
    assert!(poll(&client, loom.base_url(), "answer").await?.is_empty());
    Ok(())
}
