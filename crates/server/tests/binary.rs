//! The `loom` binary, run as a process: `loom --host <file>`.
//!
//! **`LOOM-host`.** One host document tells the binary everything. The
//! process here is the real one, started with that flag and nothing else,
//! serving a loom that exists only as a definition file; it is talked to
//! over HTTP and stopped as a process is stopped, by a request to terminate.

use std::error::Error;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use loom_core::Envelope;
use loom_server::http::RECORDS_PATH;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let file = format!("loom-binary-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let scratch = Self::new(name);
        std::fs::write(&scratch.0, text)?;
        Ok(scratch)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Whether the process `id` is still there.
fn alive(id: i32) -> bool {
    kill(Pid::from_raw(id), None).is_ok()
}

/// **`LOOM-host`.** `loom --host <file>` runs what the document says: it
/// serves the loom the document's definition file defines, on the port the
/// system picked, and carries out the effect with the document's leaf. Told
/// to terminate, it stops, exits with success, and kills the command it was
/// running: nothing the host started outlives it.
#[tokio::test]
async fn looms_host_binary_runs_a_host_document_and_stops_when_told() -> TestResult {
    let definition = Scratch::holding(
        "desk.json",
        r#"{
            "loom": "desk",
            "entries": ["new"],
            "states": {
                "new": [{ "go": "asked", "run": [{ "effect": "ask", "answers": [] }] }]
            },
            "consumes": ["question"]
        }"#,
    )?;
    let ids = Scratch::new("ids");
    // The command starts a sleep and waits for it, for longer than any test.
    let command = format!("sleep 60 & echo $! >>{}; wait", ids.0.display());
    let document = json!({
        "loom": definition.0,
        "port": 0,
        "posted": { "question": "new" },
        "leaves": { "ask": { "command": command, "limit": "5m" } }
    });
    let document = Scratch::holding("host.json", &document.to_string())?;

    let mut process = Command::new(env!("CARGO_BIN_EXE_loom"))
        .arg("--host")
        .arg(&document.0)
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = process.stdout.take().ok_or("the process has no stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    let mut said = Vec::new();
    let base = loop {
        let line = lines.next_line().await?.ok_or("the loom never listened")?;
        if let Some((_, url)) = line.split_once(" listening on ") {
            break url.to_string();
        }
        said.push(line);
    };
    assert!(said.contains(&format!("loom: {}", definition.0.display())));
    assert!(
        said.iter()
            .any(|line| line.starts_with("effect ask runs, for 5m at most: sleep 60")),
        "{said:?}"
    );

    let client = reqwest::Client::new();
    let question = Envelope {
        input: None,
        id: "q-1".to_string(),
        envelope_type: "question".to_string(),
        schema_version: 1,
        produced_by: "members".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: json!({ "text": "what next?" }),
    };
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(&question)
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    let held: Vec<Envelope> = client
        .get(format!("{base}{RECORDS_PATH}/question?since=0"))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(held[0].record["state"], "asked");
    assert_eq!(held[0].record["text"], "what next?");

    // The command is running: it has written the ID of the sleep it started.
    let mut sleeping = None;
    for _ in 0..2_000 {
        let written = std::fs::read_to_string(&ids.0).unwrap_or_default();
        if written.ends_with('\n') {
            sleeping = written.trim().parse::<i32>().ok();
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let sleeping = sleeping.ok_or("the command never started")?;
    assert!(alive(sleeping));

    let id = process.id().ok_or("the process has no ID")?;
    kill(Pid::from_raw(i32::try_from(id)?), Signal::SIGTERM)?;
    let status = tokio::time::timeout(Duration::from_secs(20), process.wait()).await??;

    assert!(status.success(), "{status}");
    let mut gone = false;
    for _ in 0..2_000 {
        gone = !alive(sleeping);
        if gone {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(gone, "process {sleeping} outlived the host");
    Ok(())
}

/// **`LOOM-host`.** A host document the binary cannot run ends the process
/// with failure, and what it says on stderr names the file and the key it
/// does not know. Nothing is served.
#[tokio::test]
async fn looms_host_binary_refuses_a_document_with_an_unknown_key() -> TestResult {
    let document = Scratch::holding("wrong.json", r#"{ "loom": "dev", "leafs": {} }"#)?;

    let output = Command::new(env!("CARGO_BIN_EXE_loom"))
        .arg("--host")
        .arg(&document.0)
        .output()
        .await?;

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("loom: host document"), "{stderr}");
    assert!(stderr.contains("wrong.json"), "{stderr}");
    assert!(stderr.contains("unknown field `leafs`"), "{stderr}");
    Ok(())
}
