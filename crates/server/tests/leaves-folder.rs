//! Where an effect's command comes from (decision 0017).
//!
//! **`LOOM-effects`** / **`LOOM-host`.** The host finds the command for
//! each effect a way out runs in three places, the first that has one: the
//! host document, the `sh` the run carries in the definition, and the file
//! `leaves/<effect>` beside the definition's file, never beside the host
//! document. The machine's own command path is not looked in. A definition alone is enough to start a loom: a posted record enters
//! its one entry state.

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

/// A question is checked by `check`, whose results are `green` and `red`.
/// `sh` is what the run carries, when it carries a command.
fn checker(sh: Option<&str>) -> Value {
    let mut run = json!({ "effect": "check", "results": ["green", "red"] });
    if let Some(sh) = sh {
        run["sh"] = json!(sh);
    }
    json!({
        "loom": "checker",
        "entries": ["asked"],
        "state": {
            "asked": { "move": [{ "go": "checking", "run": [run] }] },
            "checking": { "move": [
                { "when": { "arrived": "green" }, "go": "green" },
                { "when": { "arrived": "red" }, "go": "red" },
                { "when": { "failed": "check" }, "go": "broke" }
            ] },
            "green": {},
            "red": {},
            "broke": {}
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

    /// Write the command `leaves/<effect>` here, a shell script that can
    /// be run.
    fn leaf(&self, effect: &str, script: &str) -> std::io::Result<PathBuf> {
        let path = self.holding(
            &format!("leaves/{effect}"),
            &format!("#!/bin/sh\n{script}\n"),
        )?;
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

/// The command the running loom found for `effect`.
fn command_for<'a>(loom: &'a RunningLoom, effect: &str) -> Option<&'a str> {
    loom.leaves().of(effect)?.command.as_deref()
}

/// `path`, quoted as the host quotes it for the shell.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy())
}

/// **`LOOM-effects`.** The host document's command stands over the
/// definition's, and the definition's over the leaves folder; the folder
/// is used when neither names one. A leaf in the host document that names
/// no command keeps its limit, and its command is found as if it were not
/// there.
#[tokio::test]
async fn looms_effects_command_is_the_host_documents_then_the_runs_then_the_folders() -> TestResult
{
    let folder = Folder::new("precedence")?;
    let script = folder.leaf("check", "exit 1")?;
    let carried = folder.holding("carried.json", &checker(Some("exit 0")).to_string())?;
    let bare = folder.holding("bare.json", &checker(None).to_string())?;
    let named = json!({ "leaves": { "check": { "command": "exit 1" } } });
    let limited = json!({ "leaves": { "check": { "limit": "5s" } } });

    let loom = start(Some(&named), &carried).await?;
    assert_eq!(command_for(&loom, "check"), Some("exit 1"));
    loom.shutdown().await;

    let loom = start(Some(&limited), &carried).await?;
    assert_eq!(command_for(&loom, "check"), Some("exit 0"));
    let leaf = loom.leaves().of("check").ok_or("no leaf")?;
    assert_eq!(leaf.limit, Duration::from_secs(5));
    loom.shutdown().await;

    let loom = start(Some(&limited), &bare).await?;
    assert_eq!(command_for(&loom, "check"), Some(quoted(&script).as_str()));
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-effects`.** A definition with no command for an effect, and no
/// file for it beside the definition, does not start: the reason names the
/// effect and the three places. A file of the effect's name on the
/// machine's command path is not one of them.
#[tokio::test]
async fn looms_effects_with_no_command_anywhere_does_not_start() -> TestResult {
    let folder = Folder::new("nowhere")?;
    let bare = folder.holding("bare.json", &checker(None).to_string())?;

    let error = match start(None, &bare).await {
        Ok(_) => "the loom started".to_string(),
        Err(error) => error.to_string(),
    };

    assert!(error.contains("effect \"check\" has no command"), "{error}");
    assert!(error.contains("the host document names none"), "{error}");
    assert!(error.contains("carries \"sh\""), "{error}");
    let looked = folder.0.join("leaves").join("check");
    assert!(error.contains(&looked.display().to_string()), "{error}");
    Ok(())
}

/// Post a question to the loom at `url`, and wait until it is in a state
/// that is not `asked` or `checking`: that state.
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
        if !["", "asked", "checking"].contains(&state.as_str()) {
            return Ok(state);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Err("the question never left checking".into())
}

/// **`LOOM-host`** / **`LOOM-effects`.** A definition alone starts a loom,
/// with no host document: what is posted enters its one entry state, and
/// the command for its effect is the file beside it, whose exit status
/// picks the result. Status 1 is the second result, `red`. With the
/// command in the definition instead, no folder is needed: status 0 is
/// `green`.
#[tokio::test]
async fn looms_host_a_definition_alone_runs_with_its_leaves_folder() -> TestResult {
    let folder = Folder::new("alone")?;
    folder.leaf("check", "cat > /dev/null; exit 1")?;
    let bare = folder.holding("bare.json", &checker(None).to_string())?;
    let loom = start(None, &bare).await?;
    assert_eq!(asked(loom.base_url()).await?, "red");
    loom.shutdown().await;

    let empty = Folder::new("carried")?;
    let carried = empty.holding("carried.json", &checker(Some("exit 0")).to_string())?;
    let loom = start(None, &carried).await?;
    assert_eq!(asked(loom.base_url()).await?, "green");
    loom.shutdown().await;
    Ok(())
}

/// **`LOOM-effects`.** Every definition is a file, so its `leaves/` folder
/// is beside that file, and the one beside the host document is not looked
/// in. The runner example's `work` is `leaves/work` beside the runner's
/// definition, though the host document's folder has a `leaves/work` too.
#[tokio::test]
async fn looms_effects_definition_finds_its_folder_beside_its_file_not_the_host_document()
-> TestResult {
    let runner = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/definitions/runner.json"),
    )?;
    let defined = Folder::new("defined")?;
    let script = defined.leaf("work", "exit 0")?;
    let definition = defined.holding("runner.json", &runner)?;
    let hosting = Folder::new("hosting")?;
    hosting.leaf("work", "exit 1")?;
    let said = json!({ "loom": definition, "port": 0 });
    let document = hosting.holding("host.json", &said.to_string())?;

    let host = host::settle(host::read(&document)?)?;
    let loom = host.start().await?;

    assert_eq!(command_for(&loom, "work"), Some(quoted(&script).as_str()));
    loom.shutdown().await;
    Ok(())
}
