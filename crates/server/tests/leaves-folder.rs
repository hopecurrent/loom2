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
use loom_engine::AsItStands;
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
        }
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
        let held: Vec<AsItStands> = client
            .get(format!("{url}{HELD_PATH}"))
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
/// it passed, and the question is `green`. With no such file, the loom
/// does not start: the command is missing.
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
    assert!(start(None, &bare).await.is_err());
    Ok(())
}

/// **`LOOM-command`.** A leaf in the host document that writes only a
/// `limit` for a line names no command: the loom starts, and the command is
/// found as if the leaf were not there, the file beside the definition;
/// the leaf's limit stands. Here the file sleeps past the limit, and is
/// killed: the question is `red`. With no file, the loom does not start:
/// the limit names no command.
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
    assert!(start(Some(&limited), &bare).await.is_err());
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

/// Why a loom whose definition `definition` writes, in `folder`, with
/// `document` as its host document, was not started; empty when it
/// started.
async fn refusal(folder: &Folder, document: Option<&Value>, definition: &Value) -> String {
    let Ok(file) = folder.holding("draft.json", &definition.to_string()) else {
        return "the definition could not be written".to_string();
    };
    match start(document, &file).await {
        Ok(loom) => {
            loom.shutdown().await;
            String::new()
        }
        Err(error) => error.to_string(),
    }
}

/// The checker, its command `run` written as `command`.
fn checking(command: &Value) -> Value {
    let mut definition = checker();
    definition["state"]["checking"]["run"] = command.clone();
    definition
}

/// **`LOOM-command`** (decision 0025, item 23.8). At start the host finds
/// what each command the definition names would run: the host document's
/// leaf, then the `leaves` folder. A name in neither is missing, and the
/// loom does not start: the error names the state, the command and the
/// path looked at.
#[tokio::test]
async fn looms_command_a_missing_command_refuses_the_start() -> TestResult {
    let folder = Folder::new("missing")?;
    let error = refusal(&folder, None, &checker()).await;
    let looked = folder.0.join("leaves").join("check");
    assert!(error.contains("state \"checking\""), "{error}");
    assert!(error.contains("command \"check\""), "{error}");
    assert!(error.contains(&looked.display().to_string()), "{error}");
    assert!(error.contains("there is no such file"), "{error}");

    // A list's first item is looked up the same way.
    let error = refusal(&folder, None, &checking(&json!(["check", "--strict"]))).await;
    assert!(error.contains(&looked.display().to_string()), "{error}");
    Ok(())
}

/// **`LOOM-command`** (decision 0025, item 23.8). A command that resolves
/// to a file that cannot be run, one that is not executable or is not a
/// file, refuses the start, and the error says which.
#[tokio::test]
async fn looms_command_a_file_that_cannot_be_run_refuses_the_start() -> TestResult {
    let folder = Folder::new("unrunnable")?;
    folder.holding("leaves/check", "#!/bin/sh\nexit 0\n")?;
    let error = refusal(&folder, None, &checker()).await;
    assert!(error.contains("command \"check\""), "{error}");
    assert!(error.contains("it is not executable"), "{error}");

    let folder = Folder::new("a-folder")?;
    std::fs::create_dir_all(folder.0.join("leaves").join("check"))?;
    let error = refusal(&folder, None, &checker()).await;
    assert!(error.contains("it is not a file"), "{error}");
    Ok(())
}

/// **`LOOM-command`** (decision 0025, item 23.8). A list whose first item
/// is a path runs that file: when it is not there, the start is refused,
/// and the error names the path. When it is there and can be run, the
/// loom starts.
#[tokio::test]
async fn looms_command_a_list_naming_a_missing_path_refuses_the_start() -> TestResult {
    let folder = Folder::new("list-path")?;
    let path = folder.0.join("bin").join("check");
    let list = json!([path.to_string_lossy(), "--strict"]);
    let error = refusal(&folder, None, &checking(&list)).await;
    assert!(
        error.contains(&format!("{}: there is no such file", path.display())),
        "{error}"
    );

    std::fs::create_dir_all(folder.0.join("bin"))?;
    folder.leaf("check", "exit 0")?;
    std::fs::rename(folder.0.join("leaves").join("check"), &path)?;
    assert_eq!(refusal(&folder, None, &checking(&list)).await, "");
    Ok(())
}

/// **`LOOM-command`** (decision 0025, item 23.8). A command line run by
/// `sh -c` is not checked: the host document's command for a name, and a
/// line that is not a name, start whatever they say, and a name the host
/// document gives a command for is not looked for in the folder.
#[tokio::test]
async fn looms_command_a_line_run_by_sh_is_not_checked() -> TestResult {
    let folder = Folder::new("unchecked")?;
    let named = json!({ "leaves": { "check": { "command": "./no/such/check" } } });
    assert_eq!(refusal(&folder, Some(&named), &checker()).await, "");
    assert_eq!(
        refusal(&folder, Some(&named), &checking(&json!(["check"]))).await,
        ""
    );
    assert_eq!(
        refusal(&folder, None, &checking(&json!("./no/such/check"))).await,
        ""
    );
    assert_eq!(
        refusal(&folder, None, &checking(&json!("no such check"))).await,
        ""
    );
    Ok(())
}
