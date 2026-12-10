//! The issues draft, `examples/issues`, on the laptop host.
//!
//! **`LOOM-take`** / **`LOOM-exit`** / **`LOOM-timeout`** /
//! **`LOOM-http-submit`** / **`LOOM-http-held`.** Decision 0025, point 10:
//! an issue is posted, waits to be taken, and is completed or failed. The
//! loom is started from the example's own `threading.json` and
//! `issues.json`, but on a random port. Its `work` is the threading's: it
//! hands back an issue as it came, and fails one that says
//! `"wontfix":true`.

use std::error::Error;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use loom_engine::AsItStands;
use loom_server::command::Leaves;
use loom_server::host;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::RunningLoom;
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 4_000;
const PAUSE: Duration = Duration::from_millis(5);

/// The example's folder.
fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/issues")
}

/// The example's threading, settled, serving the definition at `loom` on a
/// random localhost port.
fn threading(loom: PathBuf) -> Result<host::Host, Failure> {
    let mut settled = host::settle(host::read(&example().join("threading.json"))?)?;
    assert_eq!(settled.loom, "examples/issues/issues.json");
    settled.loom = loom.display().to_string();
    settled.port = 0;
    Ok(settled)
}

/// An issue, posted: an envelope of type `issue` holding `record`.
fn issue(id: &str, record: Value) -> Value {
    json!({
        "id": id,
        "type": "issue",
        "schemaVersion": 1,
        "producedBy": "owner",
        "producedAt": 1,
        "dependsOn": [],
        "record": record,
    })
}

/// Post `issue` to the loom at `base`: the ID the loom gave it.
async fn post(client: &reqwest::Client, base: &str, issue: &Value) -> Result<String, Failure> {
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(issue)
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    let reply: Value = posted.json().await?;
    Ok(reply["id"]
        .as_str()
        .ok_or("no id in the reply")?
        .to_string())
}

/// The records the loom at `base` holds, with their IDs.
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

/// The state of the record `id` in `held`.
fn state_of<'a>(held: &'a [AsItStands], id: &str) -> Option<&'a str> {
    held.iter()
        .find(|envelope| envelope.id == id)
        .and_then(|envelope| envelope.record["state"].as_str())
}

/// Wait until the loom at `base` holds the record `id` in `state`.
async fn wait_for_state(
    client: &reqwest::Client,
    base: &str,
    id: &str,
    state: &str,
) -> Result<Vec<AsItStands>, Failure> {
    wait_until(
        || held(client, base),
        |held| state_of(held, id) == Some(state),
    )
    .await
}

/// **`LOOM-take`** / **`LOOM-exit`** / **`LOOM-http-held`.** Decision
/// 0025, point 10. Under the example's threading, an issue posted is held;
/// it is taken, and one the taker hands back is `done`, the record as the
/// taker printed it, while one it fails is `failed`, as it was posted.
#[tokio::test]
async fn looms_take_issues_an_issue_is_held_taken_and_ended_both_ways() -> TestResult {
    let loom: RunningLoom = threading(example().join("issues.json"))?.start().await?;
    let client = reqwest::Client::new();
    let base = loom.base_url().to_string();

    let slow = post(
        &client,
        &base,
        &issue("issue-1", json!({ "title": "The login page is slow" })),
    )
    .await?;
    let purple = post(
        &client,
        &base,
        &issue(
            "issue-2",
            json!({ "title": "Make it purple", "wontfix": true }),
        ),
    )
    .await?;

    let done = wait_for_state(&client, &base, &slow, "done").await?;
    let failed = wait_for_state(&client, &base, &purple, "failed").await?;
    loom.shutdown().await;

    let slow = done
        .iter()
        .find(|envelope| envelope.id == slow)
        .ok_or("the slow issue is not held")?;
    assert_eq!(slow.record["title"], "The login page is slow");
    let purple = failed
        .iter()
        .find(|envelope| envelope.id == purple)
        .ok_or("the purple issue is not held")?;
    assert_eq!(purple.record["wontfix"], true);
    Ok(())
}

/// **`LOOM-timeout`.** Decision 0025, point 10. An issue not taken in time
/// is `stale`: here the draft's `after` is shortened from seven days, and
/// the taker never ends, so the issue waits in `open` until the `after`
/// moves it.
#[tokio::test]
async fn looms_timeout_issues_an_issue_not_taken_in_time_is_stale() -> TestResult {
    let json = std::fs::read_to_string(example().join("issues.json"))?;
    let mut draft: Value = serde_json::from_str(&json)?;
    let after = &mut draft["state"]["open"]["move"][2]["after"];
    assert_eq!(*after, json!("7d"), "an open issue goes stale after a week");
    *after = json!("200ms");
    let scratch = std::env::temp_dir().join(format!("loom-issues-{}.json", std::process::id()));
    std::fs::write(&scratch, serde_json::to_string(&draft)?)?;

    let mut settled = threading(scratch.clone())?;
    settled.leaves = Leaves::none().with("work", "cat > /dev/null; sleep 30");
    let loom = settled.start().await?;
    let client = reqwest::Client::new();
    let base = loom.base_url().to_string();

    let id = post(&client, &base, &issue("issue-3", json!({ "title": "Old" }))).await?;
    let open = held(&client, &base).await?;
    assert_eq!(state_of(&open, &id), Some("open"));
    let stale = wait_for_state(&client, &base, &id, "stale").await;
    loom.shutdown().await;
    let _ = std::fs::remove_file(&scratch);
    stale?;
    Ok(())
}
