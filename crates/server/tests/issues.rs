//! The issues draft, `examples/issues`, on the laptop host.
//!
//! **`LOOM-verb`** / **`LOOM-exit`** / **`LOOM-command`** /
//! **`LOOM-stdin`** / **`LOOM-http-submit`** / **`LOOM-http-held`.**
//! Decision 0025, point 10: the first draft deployed holds issues. An issue
//! is posted to `posted`, whose command `validate` is run on it: it is
//! `accepted` when the issue follows the format and `rejected` when it does
//! not. The loom is started from the example's own `threading.json` and
//! `issues.json`, but on a random port; `validate` is the file in the
//! example's `leaves/` folder, and it checks the issue with `jq`. Each test
//! here is skipped, and says so, when `jq` is not on the machine.

use std::error::Error;
use std::future::Future;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use loom_engine::AsItStands;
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

/// Whether `jq` can be run here. When it cannot, the test that asks says
/// on stderr that it is skipped.
fn jq_is_here(test: &str) -> bool {
    let here = Command::new("jq")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !here {
        eprintln!(
            "{test}: skipped, because jq is not installed and the example's validate needs it"
        );
    }
    here
}

/// The example's threading, settled, serving its own draft on a random
/// localhost port.
fn threading() -> Result<host::Host, Failure> {
    let mut settled = host::settle(host::read(&example().join("threading.json"))?)?;
    assert_eq!(settled.loom, "examples/issues/issues.json");
    assert!(
        settled.leaves.of("validate").is_none(),
        "validate is found in the leaves folder, not named in the threading"
    );
    settled.loom = example().join("issues.json").display().to_string();
    settled.port = 0;
    Ok(settled)
}

/// Post `record` to the loom at `base`, with `key` as its
/// `Idempotency-Key`: the ID the loom gave it.
async fn post(
    client: &reqwest::Client,
    base: &str,
    key: &str,
    record: &Value,
) -> Result<String, Failure> {
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .header("Idempotency-Key", format!("\"{key}\""))
        .json(record)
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

/// The record `id` in `held`.
fn find<'a>(held: &'a [AsItStands], id: &str) -> Option<&'a AsItStands> {
    held.iter().find(|one| one.id == id)
}

/// Wait until the loom at `base` holds each of `ids` in a state other than
/// `posted`: what it holds then.
async fn wait_until_checked(
    client: &reqwest::Client,
    base: &str,
    ids: &[String],
) -> Result<Vec<AsItStands>, Failure> {
    wait_until(
        || held(client, base),
        |held| {
            ids.iter()
                .all(|id| find(held, id).is_some_and(|one| one.state != "posted"))
        },
    )
    .await
}

/// Issues that each break the format, and the rule each breaks.
fn broken() -> Vec<(&'static str, Value)> {
    let long = "a".repeat(121);
    vec![
        ("title: missing", json!({ "body": "It is slow." })),
        (
            "title: not a string",
            json!({ "title": 7, "body": "It is slow." }),
        ),
        (
            "title: empty",
            json!({ "title": "", "body": "It is slow." }),
        ),
        (
            "title: longer than 120 characters",
            json!({ "title": long, "body": "It is slow." }),
        ),
        ("body: missing", json!({ "title": "Slow login" })),
        (
            "body: not a string",
            json!({ "title": "Slow login", "body": ["It is slow."] }),
        ),
        ("body: empty", json!({ "title": "Slow login", "body": "" })),
        (
            "labels: not an array",
            json!({ "title": "Slow login", "body": "It is slow.", "labels": "bug" }),
        ),
        (
            "labels: not all strings",
            json!({ "title": "Slow login", "body": "It is slow.", "labels": ["bug", 2] }),
        ),
    ]
}

/// **`LOOM-verb`** / **`LOOM-exit`** / **`LOOM-http-held`.** Decision
/// 0025, point 10. An issue that follows the format, labels and all, and
/// one without labels with a title of exactly 120 characters, are held in
/// `accepted`, each as it was posted: `validate` is a `run`, and a `run`
/// leaves the record untouched.
#[tokio::test]
async fn looms_verb_issues_an_issue_that_follows_the_format_is_accepted_as_posted() -> TestResult {
    if !jq_is_here("an issue that follows the format is accepted") {
        return Ok(());
    }
    let loom: RunningLoom = threading()?.start().await?;
    let client = reqwest::Client::new();
    let base = loom.base_url().to_string();

    let slow = json!({
        "title": "The login page is slow",
        "body": "It takes ten seconds to load.",
        "labels": ["bug", "login"],
    });
    let longest = json!({ "title": "a".repeat(120), "body": "b" });
    let ids = vec![
        post(&client, &base, "issue-1", &slow).await?,
        post(&client, &base, "issue-2", &longest).await?,
    ];
    let checked = wait_until_checked(&client, &base, &ids).await;
    loom.shutdown().await;
    let checked = checked?;

    for (id, posted) in ids.iter().zip([slow, longest]) {
        let one = find(&checked, id).ok_or("an issue is not held")?;
        assert_eq!(one.state, "accepted", "{posted}");
        assert_eq!(one.record, posted);
    }
    Ok(())
}

/// **`LOOM-exit`** / **`LOOM-http-held`.** Decision 0025, point 10. An
/// issue that breaks any one rule of the format is held in `rejected`, as
/// it was posted.
#[tokio::test]
async fn looms_exit_issues_an_issue_that_breaks_a_rule_is_rejected() -> TestResult {
    if !jq_is_here("an issue that breaks a rule is rejected") {
        return Ok(());
    }
    let loom: RunningLoom = threading()?.start().await?;
    let client = reqwest::Client::new();
    let base = loom.base_url().to_string();

    let issues = broken();
    let mut ids = Vec::new();
    for (n, (_, issue)) in issues.iter().enumerate() {
        ids.push(post(&client, &base, &format!("broken-{n}"), issue).await?);
    }
    let checked = wait_until_checked(&client, &base, &ids).await;
    loom.shutdown().await;
    let checked = checked?;

    for (id, (rule, posted)) in ids.iter().zip(issues) {
        let one = find(&checked, id).ok_or("an issue is not held")?;
        assert_eq!(one.state, "rejected", "an issue that breaks {rule}");
        assert_eq!(one.record, posted);
    }
    Ok(())
}

/// What the example's `validate` prints when it is handed `stdin`: how it
/// ended, its stdout, and its stderr.
fn validate(stdin: &str) -> Result<(bool, String, String), Failure> {
    let mut child = Command::new(example().join("leaves/validate"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(stdin.as_bytes())?;
    let out = child.wait_with_output()?;
    Ok((
        out.status.success(),
        String::from_utf8(out.stdout)?,
        String::from_utf8(out.stderr)?,
    ))
}

/// **`LOOM-command`** / **`LOOM-stdin`.** Decision 0025, point 10. The
/// command, handed an issue on its standard input, says on stderr every
/// rule the issue breaks, one per line, and not only the first; it prints
/// nothing on stdout, whether the issue passes or fails. Something that is
/// not a JSON object fails, and says so.
#[test]
fn looms_command_issues_validate_says_every_rule_an_issue_breaks() -> TestResult {
    if !jq_is_here("validate says every rule an issue breaks") {
        return Ok(());
    }
    let (passed, stdout, stderr) =
        validate(r#"{"title":"Slow login","body":"It is slow.","labels":[]}"#)?;
    assert!(passed, "{stderr}");
    assert_eq!((stdout.as_str(), stderr.as_str()), ("", ""));

    for (rule, issue) in broken() {
        let (passed, stdout, stderr) = validate(&issue.to_string())?;
        assert!(!passed, "{rule}");
        assert_eq!(stdout, "");
        assert_eq!(stderr, format!("{rule}\n"));
    }

    let (passed, stdout, stderr) = validate(r#"{"title":"","labels":["bug",{"not":"a string"}]}"#)?;
    assert!(!passed);
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "title: empty\nbody: missing\nlabels: not all strings\n"
    );

    for not_an_object in ["[]", "\"an issue\"", "not json", ""] {
        let (passed, _, stderr) = validate(not_an_object)?;
        assert!(!passed, "{not_an_object}");
        assert_eq!(stderr, "issue: not a JSON object\n");
    }
    Ok(())
}
