//! The dev example: `examples/definitions/dev.json`, under its host
//! document, `examples/dev.json`.
//!
//! **`LOOM-take`** / **`LOOM-exit`** / **`LOOM-stdin`.** `dev` is one loom.
//! A piece of work is posted to its start, `queued`, whose `take` is
//! `work`: the command is handed the record and prints the whole record
//! back, which takes the record's place. Then `checking` runs `check`,
//! which is handed the record as `work` left it. Here a stub stands in for
//! each of `scripts/work` and `scripts/check`, so that each test says only
//! how its commands end.

mod example;

use std::error::Error;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::AsItStands;
use loom_engine::MemoryStore;
use loom_engine::define::Definition;
use loom_server::command::Leaves;
use loom_server::host;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::{self, HostConfig, RunningLoom};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 4_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A `work` that reads the record and prints it back whole, with what a
/// green run adds: its branch and its green tests.
const GREEN_WORK: &str =
    r#"record=$(cat); printf '%s,"branch":"work/w-1","green_tests":["login"]}' "${record%?}""#;

/// A `check` that passes only when the record it is handed is the one
/// [`GREEN_WORK`] printed.
const CHECK_SEES_THE_WORK: &str = r#"grep -q '"branch":"work/w-1"'"#;

/// The path of the example host document.
fn host_document() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/dev.json")
}

/// The dev example, as `definition` writes it, served on a random
/// localhost port under the example host document, with `work` and
/// `check` as the commands for its two states.
async fn serve(definition: Definition, work: &str, check: &str) -> Result<RunningLoom, Failure> {
    // The example host document still reads, and says nothing of where a
    // record is placed.
    host::settle(host::read(&host_document())?)?;
    let parts = definition
        .parts("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    let config = HostConfig {
        leaves: Leaves::none().with("work", work).with("check", check),
        ..HostConfig::default()
    };
    Ok(weave::start_at(("127.0.0.1", 0), parts, MemoryStore::<Value>::new(), config).await?)
}

/// A piece of work of ID `id`, posted: its one red test is `login`, and
/// it may change what is under `src/`.
fn work_item(id: &str) -> Envelope {
    let mut record = example::work_item(id, "fix", &["login"], &["src/"]);
    if let Some(fields) = record.as_object_mut() {
        fields.remove("state");
    }
    Envelope {
        id: id.to_string(),
        envelope_type: "work-item".to_string(),
        schema_version: 1,
        produced_by: "owner".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record,
    }
}

/// The records the loom at `base` holds, each with its state beside it.
async fn held(client: &reqwest::Client, base: &str) -> Result<Vec<AsItStands>, Failure> {
    Ok(client
        .get(format!("{base}{HELD_PATH}"))
        .send()
        .await?
        .json()
        .await?)
}

/// Ask until `done` holds of what `ask` gives.
async fn wait_until<T, F>(
    mut ask: impl FnMut() -> F,
    done: impl Fn(&T) -> bool,
) -> Result<T, Failure>
where
    F: Future<Output = Result<T, Failure>>,
{
    for _ in 0..TRIES {
        let asked = ask().await?;
        if done(&asked) {
            return Ok(asked);
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err("it never came to pass".into())
}

/// Post one piece of work to the dev example as `definition` writes it,
/// with `work` and `check` as its commands, and wait for it to come to
/// rest in a state with no command: the state it is in then, and the
/// record as it stands.
async fn ended(
    definition: Definition,
    work: &str,
    check: &str,
) -> Result<(String, Value), Failure> {
    let loom = serve(definition, work, check).await?;
    let client = reqwest::Client::new();
    let base = loom.base_url().to_string();
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(&work_item("w-1"))
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);

    let held = wait_until(
        || held(&client, &base),
        |held| held.len() == 1 && !matches!(held[0].state.as_str(), "queued" | "checking"),
    )
    .await?;
    loom.shutdown().await;
    let first = held.into_iter().next().ok_or("nothing held")?;
    Ok((first.state, first.record))
}

/// [`ended`], for the dev example as its file writes it.
async fn ended_in_dev(work: &str, check: &str) -> Result<(String, Value), Failure> {
    ended(example::definition("dev")?, work, check).await
}

/// **`LOOM-take`** / **`LOOM-stdin`** / **`LOOM-exit`.** A `work` that
/// prints a green record and a `check` that exits 0 take the piece of work
/// to `done`. `work` was handed the record, and what it printed is the
/// record now: the fields that came in and the ones the work added. `check`
/// was handed the record `work` printed.
#[tokio::test]
async fn looms_take_dev_green_work_that_checks_out_is_done() -> TestResult {
    let (state, record) = ended_in_dev(GREEN_WORK, CHECK_SEES_THE_WORK).await?;
    assert_eq!(state, "done");
    assert_eq!(record["id"], "w-1");
    assert_eq!(record["red_tests"], json!(["login"]));
    assert_eq!(record["branch"], "work/w-1");
    assert_eq!(record["green_tests"], json!(["login"]));
    Ok(())
}

/// **`LOOM-exit`** / **`LOOM-take`.** A `work` that exits 1 takes the
/// piece of work to `failed`, as it was: nothing it printed is read, and
/// `check` is never run.
#[tokio::test]
async fn looms_exit_dev_work_that_exits_1_has_failed() -> TestResult {
    let work = r#"cat >/dev/null; echo '{"branch":"work/w-1"}'; echo still red >&2; exit 1"#;
    let (state, record) = ended_in_dev(work, "exit 0").await?;
    assert_eq!(state, "failed");
    assert_eq!(record["id"], "w-1");
    assert_eq!(record.get("branch"), None);
    Ok(())
}

/// **`LOOM-exit`.** Green work that `check` exits 1 for is `rejected`, as
/// `work` left it.
#[tokio::test]
async fn looms_exit_dev_work_that_does_not_check_out_is_rejected() -> TestResult {
    let check = "cat >/dev/null; echo changed files outside allowed paths >&2; exit 1";
    let (state, record) = ended_in_dev(GREEN_WORK, check).await?;
    assert_eq!(state, "rejected");
    assert_eq!(record["branch"], "work/w-1");
    Ok(())
}

/// **`LOOM-take`.** A `work` that exits 0 having printed nothing that
/// reads as one JSON object did not do what `take` says: the piece of
/// work is `failed`, as it was.
#[tokio::test]
async fn looms_take_dev_work_that_prints_nothing_readable_has_failed() -> TestResult {
    for printed in ["", "not a record", "[1, 2]", r#"{"a": 1} {"b": 2}"#] {
        let work = format!("cat >/dev/null; printf '%s' '{printed}'");
        let (state, record) = ended_in_dev(&work, "exit 0").await?;
        assert_eq!(state, "failed", "printed {printed:?}");
        assert_eq!(record["id"], "w-1", "printed {printed:?}");
    }
    Ok(())
}

/// **`LOOM-timeout`** / **`LOOM-exit`.** Work still running when the time
/// `queued` writes passes is `abandoned`, and its ending, had it come, is
/// shown to nothing.
#[tokio::test]
async fn looms_timeout_dev_work_that_runs_too_long_is_abandoned() -> TestResult {
    let definition = example::definition_with("dev", Duration::from_millis(50))?;
    let (state, _) = ended(definition, "cat >/dev/null; sleep 600", "exit 0").await?;
    assert_eq!(state, "abandoned");
    Ok(())
}
