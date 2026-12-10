//! Where a state's command comes from (decision 0017), when the loom is
//! started as a user starts it: from a definition's file.
//!
//! **`LOOM-command`** / **`LOOM-host`.** The host finds the command for a
//! state's line in three places, the first that has one: the host
//! document's leaf of that name, the file `leaves/<line>` beside the
//! definition's file, never beside the host document, and the line itself.
//! A definition alone is enough to start a loom: a posted record is placed
//! at its start.

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use loom_core::Envelope;
use loom_server::host::{self, HostDocument};
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::RunningLoom;
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A question is placed in `checking`, the start, whose command is `check`:
/// it goes to `green` when the command passed and to `red` when it failed.
fn checker() -> Value {
    json!({
        "start": "checking",
        "state": {
            "checking": {
                "run": "check",
                "move": [{ "passed": "green" }, { "failed": "red" }]
            },
            "green": {},
            "red": {}
        },
        "consumes": ["question"]
    })
}

/// A directory of its own in the temporary directory, removed when
/// dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> std::io::Result<Self> {
        let dir = format!("loom-leaves-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(dir);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("leaves"))?;
        Ok(Self(path))
    }

    /// Write `text` to the file `name` here.
    fn holding(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    }

    /// Write the command `leaves/<name>` here, a shell script that can be
    /// run.
    fn leaf(&self, name: &str, script: &str) -> std::io::Result<PathBuf> {
        let path = self.holding(&format!("leaves/{name}"), &format!("#!/bin/sh\n{script}\n"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Start what `document` says, on localhost, as a host told it from a
/// file in `folder`; or, with no document, the definition `loom` alone.
async fn start(document: Option<&Value>, loom: &Path) -> Result<RunningLoom, Failure> {
    let document = match document {
        Some(document) => HostDocument::from_json(&document.to_string())?,
        None => HostDocument::default(),
    };
    let mut document = document;
    document.loom = Some(loom.to_string_lossy().into_owned());
    document.port = Some(0);
    Ok(host::settle(document)?.start().await?)
}

/// Post a question to the loom at `url`, and wait until it has left
/// `checking`: the state it is in then.
async fn asked(url: &str) -> Result<String, Failure> {
    let client = reqwest::Client::new();
    let question = Envelope {
        input: None,
        id: "q-1".to_string(),
        envelope_type: "question".to_string(),
        schema_version: 1,
        produced_by: "asker".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: json!({ "id": "q-1" }),
    };
    let posted = client
        .post(format!("{url}{RECORDS_PATH}"))
        .json(&question)
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    for _ in 0..2_000 {
        let held: Vec<Envelope> = client
            .get(format!("{url}{HELD_PATH}/question"))
            .send()
            .await?
            .json()
            .await?;
        let state = held
            .first()
            .and_then(|envelope| envelope.record["state"].as_str())
            .unwrap_or_default()
            .to_string();
        if !["", "checking"].contains(&state.as_str()) {
            return Ok(state);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Err("the question never left checking".into())
}

/// **`LOOM-host`** / **`LOOM-command`.** A definition alone starts a loom,
/// with no host document: what is posted is placed at its start, and the
/// command for its line is the file beside it, which exits with status 0:
/// it passed, and the question is `green`. With no such file, the line is
/// run as it is, and `sh` finds no command `check`: it failed, and the
/// question is `red`.
#[tokio::test]
async fn looms_host_a_definition_alone_runs_with_its_leaves_folder() -> TestResult {
    let folder = Folder::new("alone")?;
    folder.leaf("check", "cat > /dev/null; exit 0")?;
    let bare = folder.holding("bare.json", &checker().to_string())?;
    let loom = start(None, &bare).await?;
    assert_eq!(asked(loom.base_url()).await?, "green");
    loom.shutdown().await;

    let empty = Folder::new("empty")?;
    let bare = empty.holding("bare.json", &checker().to_string())?;
    let loom = start(None, &bare).await?;
    assert_eq!(asked(loom.base_url()).await?, "red");
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-command`.** A leaf in the host document that writes only a
/// `limit` for a line names no command: the loom starts, and the command is
/// found as if the leaf were not there, the file beside the definition,
/// or, with none, the line itself; the leaf's limit stands. Here the file
/// sleeps past the limit, and is killed: the question is `red`.
#[tokio::test]
async fn looms_command_a_leaf_with_only_a_limit_keeps_its_limit() -> TestResult {
    let limited = json!({ "leaves": { "check": { "limit": "200ms" } } });

    let folder = Folder::new("limited")?;
    folder.leaf("check", "sleep 30")?;
    let bare = folder.holding("bare.json", &checker().to_string())?;
    let started = std::time::Instant::now();
    let loom = start(Some(&limited), &bare).await?;
    assert_eq!(asked(loom.base_url()).await?, "red");
    assert!(started.elapsed() < Duration::from_secs(20));
    loom.shutdown().await;

    let empty = Folder::new("limited-alone")?;
    let bare = empty.holding("bare.json", &checker().to_string())?;
    let loom = start(Some(&limited), &bare).await?;
    assert_eq!(asked(loom.base_url()).await?, "red");
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-command`.** Every definition is a file, so its `leaves/` folder
/// is beside that file, and the one beside the host document is not looked
/// in. The `check` beside the definition passes, though the host
/// document's folder has a `leaves/check` that fails.
#[tokio::test]
async fn looms_command_definition_finds_its_folder_beside_its_file_not_the_host_document()
-> TestResult {
    let defined = Folder::new("defined")?;
    defined.leaf("check", "exit 0")?;
    let definition = defined.holding("definition.json", &checker().to_string())?;
    let hosting = Folder::new("hosting")?;
    hosting.leaf("check", "exit 1")?;
    let said = json!({ "loom": definition, "port": 0 });
    let document = hosting.holding("host.json", &said.to_string())?;

    let host = host::settle(host::read(&document)?)?;
    let loom = host.start().await?;

    assert_eq!(asked(loom.base_url()).await?, "green");
    loom.shutdown().await;
    Ok(())
}
