//! The one shared token, on the laptop host: the `loom` binary run as a
//! process, told by a threading which variable holds its token, and talked
//! to over HTTP.
//!
//! The spec has no requirement id for the token yet: these tests cite
//! decision 0025, point 9.

use std::error::Error;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use loom_core::Envelope;
use loom_server::http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let file = format!("loom-token-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, text)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A loom with no command: what is posted goes to `done`, and stays.
const DESK: &str =
    r#"{ "start": "new", "state": { "new": { "move": [{ "go": "done" }] }, "done": {} } }"#;

/// A threading for `definition`, on a port the system picks, with `token`
/// as its `token` when there is one.
fn threading(name: &str, definition: &Scratch, token: Option<Value>) -> std::io::Result<Scratch> {
    let mut document = json!({ "loom": definition.0, "port": 0 });
    if let Some(token) = token {
        document["token"] = token;
    }
    Scratch::holding(name, &document.to_string())
}

/// The `loom` binary, started with `--host <threading>` and `STOE_TOKEN`
/// set to `token`, or unset, with its output piped.
fn loom(threading: &Scratch, token: Option<&str>) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_loom"));
    command
        .arg("--host")
        .arg(&threading.0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    match token {
        Some(token) => command.env("STOE_TOKEN", token),
        None => command.env_remove("STOE_TOKEN"),
    };
    command
}

/// The address `process` says it listens on.
async fn listening(process: &mut Child) -> Result<String, Box<dyn Error + Send + Sync>> {
    let stdout = process.stdout.take().ok_or("the process has no stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    loop {
        let line = lines.next_line().await?.ok_or("the loom never listened")?;
        if let Some((_, url)) = line.split_once(" listening on ") {
            return Ok(url.to_string());
        }
    }
}

/// Tell `process` to terminate, and what it said on stderr.
async fn stopped(process: Child) -> Result<String, Box<dyn Error + Send + Sync>> {
    let id = process.id().ok_or("the process has no ID")?;
    kill(Pid::from_raw(i32::try_from(id)?), Signal::SIGTERM)?;
    let output =
        tokio::time::timeout(Duration::from_secs(20), process.wait_with_output()).await??;
    assert!(output.status.success(), "{}", output.status);
    Ok(String::from_utf8_lossy(&output.stderr).into_owned())
}

/// An envelope to post.
fn question(id: &str) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: "question".to_string(),
        schema_version: 1,
        produced_by: "members".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: json!({ "text": "what next?" }),
    }
}

/// Decision 0025, point 9. A threading that says
/// `"token": { "env": "STOE_TOKEN" }` guards every request but
/// `GET /health`: one without `Authorization: Bearer <token>`, or with
/// another token, is answered 401 with `WWW-Authenticate: Bearer` and
/// nothing is done; a post refused is not held. One that carries it is
/// served as before. A path no route serves is guarded too. The host does
/// not say it is open.
#[tokio::test]
async fn token_guards_every_request_but_get_health() -> TestResult {
    let definition = Scratch::holding("guarded.json", DESK)?;
    let document = threading(
        "guarded-host.json",
        &definition,
        Some(json!({ "env": "STOE_TOKEN" })),
    )?;
    let mut process = loom(&document, Some("s3cret")).spawn()?;
    let base = listening(&mut process).await?;
    let client = reqwest::Client::new();

    for (method, path) in [
        ("GET", HELD_PATH),
        ("GET", MANIFEST_PATH),
        ("POST", RECORDS_PATH),
        ("GET", "/nowhere"),
        ("POST", "/health"),
    ] {
        for authorization in [None, Some("Bearer wrong"), Some("Basic s3cret")] {
            let mut request = client
                .request(method.parse()?, format!("{base}{path}"))
                .json(&question("q-refused"));
            if let Some(authorization) = authorization {
                request = request.header("authorization", authorization);
            }
            let response = request.send().await?;
            assert_eq!(response.status().as_u16(), 401, "{method} {path}");
            assert_eq!(
                response.headers().get("www-authenticate"),
                Some(&"Bearer".parse()?),
                "{method} {path}"
            );
            assert_eq!(response.text().await?, "", "{method} {path}");
        }
    }

    // `GET /health` is not refused for want of the token.
    let health = client.get(format!("{base}/health")).send().await?;
    assert_ne!(health.status().as_u16(), 401);

    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .bearer_auth("s3cret")
        .json(&question("q-1"))
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    let held: Vec<Value> = client
        .get(format!("{base}{HELD_PATH}"))
        .header("authorization", "bearer s3cret")
        .send()
        .await?
        .json()
        .await?;
    // Only the post that carried the token was taken.
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["record"]["text"], "what next?");

    let stderr = stopped(process).await?;
    assert!(!stderr.contains("open"), "{stderr}");
    assert!(!stderr.contains("s3cret"), "{stderr}");
    Ok(())
}

/// Decision 0025, point 9. With no token, a host serves as before, a post
/// with no `Authorization` taken, and says on stderr when it starts that it
/// is open.
#[tokio::test]
async fn token_none_serves_every_request_and_says_it_is_open() -> TestResult {
    let definition = Scratch::holding("open.json", DESK)?;
    let document = threading("open-host.json", &definition, None)?;
    let mut process = loom(&document, Some("s3cret")).spawn()?;
    let base = listening(&mut process).await?;

    let posted = reqwest::Client::new()
        .post(format!("{base}{RECORDS_PATH}"))
        .json(&question("q-1"))
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);

    let stderr = stopped(process).await?;
    assert!(stderr.contains("no token is set"), "{stderr}");
    assert!(stderr.contains("this loom is open"), "{stderr}");
    Ok(())
}

/// Decision 0025. A threading that names a token's variable that is not
/// set does not start: it is not served open in place of guarded. What it
/// says names the variable.
#[tokio::test]
async fn token_named_and_not_set_stops_the_host() -> TestResult {
    let definition = Scratch::holding("unset.json", DESK)?;
    let document = threading(
        "unset-host.json",
        &definition,
        Some(json!({ "env": "STOE_TOKEN" })),
    )?;

    let output = loom(&document, None).output().await?;

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the environment variable STOE_TOKEN is not set"),
        "{stderr}"
    );
    Ok(())
}
