//! The issues weave, `examples/issues`, on the laptop host.
//!
//! **`STOE-verb`** / **`STOE-exit`** / **`STOE-command`** /
//! **`STOE-stdin`** / **`STOE-http-submit`** / **`STOE-http-held`.**
//! Decision 0025, point 10: the first weave deployed holds issues. An issue
//! is posted to `posted`, whose command `validate` is run on it: it is
//! `accepted` when the issue follows the format and `rejected` when it does
//! not. The stoe is started from the example's own `threading.json` and
//! `issues.stoe.json`, but on a random port; `validate` is the file in the
//! example's `leaves/` folder, and it checks the issue with `jq`. The
//! threading names the image `stoe-issues:local`, so `validate` runs in a
//! container of it, with the image's `jq` (decision 0029). Each test here
//! is skipped, and says so, when `docker` or that image is not on the
//! machine.

use std::error::Error;
use std::future::Future;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use stoe_host::AsItStands;
use stoe_server::http::{HELD_PATH, RECORDS_PATH};
use stoe_server::stoe::RunningStoe;
use stoe_server::threading;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart: two
/// minutes, as a container of an amd64 image on an Apple chip is emulated.
const TRIES: usize = 24_000;
const PAUSE: Duration = Duration::from_millis(5);

/// Held while a test runs a stoe. A container is named for the host's
/// process and the command's number, and every stoe here is in this one
/// process when the tests share it, so two at once would both name their
/// first container `stoe-<pid>-1`, and the second `docker run` would be
/// refused. A host is one stoe in its own process, and never meets this.
static ONE_STOE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The example's folder.
fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/issues")
}

/// The image the example's threading names, which holds `validate` and
/// `jq`.
const IMAGE: &str = "stoe-issues:local";

/// Whether `docker` can be run here and has the example's image. When it
/// cannot, the test that asks says on stderr that it is skipped.
fn image_is_here(test: &str) -> bool {
    let here = Command::new("docker")
        .args(["image", "inspect", IMAGE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !here {
        eprintln!(
            "{test}: skipped, because docker or the image {IMAGE} is not here; examples/issues/README.md says how it is built"
        );
    }
    here
}

/// The example's threading, settled, serving the weave beside it on a random
/// localhost port.
fn threading() -> Result<threading::Host, Failure> {
    let mut settled = threading::settle(threading::read(&example().join("threading.json"))?)?;
    // **`STOE-host`.** The weave is found beside the threading.
    assert_eq!(
        settled.weave,
        example().join("issues.stoe.json").display().to_string()
    );
    assert_eq!(settled.image.as_deref(), Some(IMAGE));
    assert!(
        settled.leaves.of("validate").is_none(),
        "validate is found in the leaves folder, not named in the threading"
    );
    settled.port = 0;
    Ok(settled)
}

/// Post `record` to the stoe at `base`, with `key` as its
/// `Idempotency-Key`: the ID the stoe gave it.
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

/// The records the stoe at `base` holds, with their IDs.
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

/// Wait until the stoe at `base` holds each of `ids` in a state other than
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

/// **`STOE-verb`** / **`STOE-exit`** / **`STOE-http-held`.** Decision
/// 0025, point 10. An issue that follows the format, labels and all, and
/// one without labels with a title of exactly 120 characters, are held in
/// `accepted`, each as it was posted: `validate` is a `run`, and a `run`
/// leaves the record untouched.
#[tokio::test]
async fn stoe_verb_issues_an_issue_that_follows_the_format_is_accepted_as_posted() -> TestResult {
    if !image_is_here("an issue that follows the format is accepted") {
        return Ok(());
    }
    let _one = ONE_STOE.lock().await;
    let stoe: RunningStoe = threading()?.start().await?;
    let client = reqwest::Client::new();
    let base = stoe.base_url().to_string();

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
    stoe.shutdown().await;
    let checked = checked?;

    for (id, posted) in ids.iter().zip([slow, longest]) {
        let one = find(&checked, id).ok_or("an issue is not held")?;
        assert_eq!(one.state, "accepted", "{posted}");
        assert_eq!(one.record, posted);
    }
    Ok(())
}

/// **`STOE-exit`** / **`STOE-http-held`.** Decision 0025, point 10. An
/// issue that breaks any one rule of the format is held in `rejected`, as
/// it was posted.
#[tokio::test]
async fn stoe_exit_issues_an_issue_that_breaks_a_rule_is_rejected() -> TestResult {
    if !image_is_here("an issue that breaks a rule is rejected") {
        return Ok(());
    }
    let _one = ONE_STOE.lock().await;
    let stoe: RunningStoe = threading()?.start().await?;
    let client = reqwest::Client::new();
    let base = stoe.base_url().to_string();

    let issues = broken();
    let mut ids = Vec::new();
    for (n, (_, issue)) in issues.iter().enumerate() {
        ids.push(post(&client, &base, &format!("broken-{n}"), issue).await?);
    }
    let checked = wait_until_checked(&client, &base, &ids).await;
    stoe.shutdown().await;
    let checked = checked?;

    for (id, (rule, posted)) in ids.iter().zip(issues) {
        let one = find(&checked, id).ok_or("an issue is not held")?;
        assert_eq!(one.state, "rejected", "an issue that breaks {rule}");
        assert_eq!(one.record, posted);
    }
    Ok(())
}

/// What the example's `validate` prints, run in the example's image as the
/// host runs it, when it is handed `stdin`: how it ended, its stdout, and
/// its stderr. `--platform` is named, so Docker does not warn on stderr
/// that the image is for another machine.
fn validate(stdin: &str) -> Result<(bool, String, String), Failure> {
    let mut child = Command::new("docker")
        .args(["run", "--rm", "-i", "--platform", "linux/amd64"])
        .args(["--entrypoint", "", IMAGE, "leaves/validate"])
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

/// **`STOE-command`** / **`STOE-stdin`.** Decision 0025, point 10. The
/// command, handed an issue on its standard input, says on stderr every
/// rule the issue breaks, one per line, and not only the first; it prints
/// nothing on stdout, whether the issue passes or fails. Something that is
/// not a JSON object fails, and says so.
#[test]
fn stoe_command_issues_validate_says_every_rule_an_issue_breaks() -> TestResult {
    if !image_is_here("validate says every rule an issue breaks") {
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

    // Nothing at all is left out: with the image's jq 1.6 it passes (finding
    // 98). The host always hands a record, so it never sends nothing.
    for not_an_object in ["[]", "\"an issue\"", "not json"] {
        let (passed, _, stderr) = validate(not_an_object)?;
        assert!(!passed, "{not_an_object}");
        assert_eq!(stderr, "issue: not a JSON object\n");
    }
    Ok(())
}
