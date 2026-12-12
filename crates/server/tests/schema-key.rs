//! Decision 0032: a weave and a threading may say `"$schema"` at the top,
//! where an editor finds the file's JSON Schema, and each reader reads it
//! and sets it aside: `stoe check`, `stoe check --host`, `stoe graph`, and
//! the laptop host at its start. The readers are tested in
//! `crates/tools/tests/check.rs` and `crates/host/tests/threading.rs`,
//! `stoe lsp` in `lsp.rs`, `stoe dash` in `dash.rs`, the Worker in
//! `crates/worker/tests/host.rs`.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use stoe_host::serve::sha256;
use stoe_server::threading;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// The line that points an editor at the weave's schema.
const SCHEMA_LINE: &str = "  \"$schema\": \"https://example.com/weavecode.schema.json\",\n";

/// A weave with no fault, `$schema` its first key.
fn weave() -> String {
    format!(
        "{{\n{SCHEMA_LINE}  \"weavecode\": 0.1,\n  \"start\": \"new\",\n  \"state\": {{ \"new\": {{ \"move\": [{{ \"after\": \"1h\", \"go\": \"done\" }}] }}, \"done\": {{}} }}\n}}\n"
    )
}

/// A folder in the temporary directory, removed when dropped, holding the
/// weave as `weave.json` and a threading for it as `threading.json`.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, weave: &str) -> std::io::Result<Self> {
        let path =
            std::env::temp_dir().join(format!("stoe-schema-key-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        std::fs::write(path.join("weave.json"), weave)?;
        std::fs::write(
            path.join("threading.json"),
            "{\n  \"$schema\": \"https://example.com/threading.schema.json\",\n  \"weave\": \"weave.json\",\n  \"port\": 0\n}\n",
        )?;
        Ok(Self(path))
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `stoe <args>`.
fn stoe(args: &[&Path]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_stoe")).args(args).output()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// **`STOE-construct`**, decision 0032. `stoe check` says nothing of a
/// weave's `$schema` and exits 0, and with `--host` nothing of the
/// threading's either. A `$schema` that is not a string is a fault at its
/// line and column, and `check` exits 1.
#[test]
fn decision_0032_check_reads_a_schema_and_says_one_not_a_string() -> TestResult {
    let folder = Folder::new("check", &weave())?;

    let alone = stoe(&[Path::new("check"), &folder.file("weave.json")])?;
    assert_eq!(
        (
            alone.status.code(),
            text(&alone.stdout),
            text(&alone.stderr)
        ),
        (Some(0), String::new(), String::new())
    );
    let hosted = stoe(&[
        Path::new("check"),
        Path::new("--host"),
        &folder.file("threading.json"),
    ])?;
    assert_eq!(
        (hosted.status.code(), text(&hosted.stdout)),
        (Some(0), String::new()),
        "{}",
        text(&hosted.stderr)
    );

    let numbered = Folder::new(
        "numbered",
        &weave().replace("\"https://example.com/weavecode.schema.json\"", "7"),
    )?;
    let output = stoe(&[Path::new("check"), &numbered.file("weave.json")])?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        format!(
            "{}:2:14: invalid type: integer `7`, expected a string\n",
            numbered.file("weave.json").display()
        )
    );
    Ok(())
}

/// Decision 0032, with decision 0026, item 24.4. `stoe graph` draws a weave
/// that says `$schema` as it draws the same weave without it.
#[test]
fn decision_0032_graph_draws_a_weave_that_says_its_schema() -> TestResult {
    let with = Folder::new("graph-with", &weave())?;
    let without = Folder::new("graph-without", &weave().replace(SCHEMA_LINE, ""))?;

    let drawn = stoe(&[Path::new("graph"), &with.file("weave.json")])?;
    let plain = stoe(&[Path::new("graph"), &without.file("weave.json")])?;
    assert_eq!(drawn.status.code(), Some(0), "{}", text(&drawn.stderr));
    assert_eq!(text(&drawn.stderr), "");
    assert_eq!(text(&drawn.stdout), text(&plain.stdout));
    Ok(())
}

/// **`STOE-host`**, decision 0032, with decision 0025 (the health reply).
/// The laptop host starts from a threading and a weave that each say
/// `$schema`. `/health` says the SHA-256 of the weave's bytes as they are
/// on disk, the `$schema` line with them: it is not the SHA-256 of the
/// same weave without the line.
#[tokio::test]
async fn decision_0032_the_laptop_host_starts_and_hashes_the_bytes() -> TestResult {
    let folder = Folder::new("host", &weave())?;
    let document = threading::read(&folder.file("threading.json"))?;
    let stoe = threading::settle(document)?.start().await?;

    let health: Value = reqwest::get(format!("{}/health", stoe.base_url()))
        .await?
        .json()
        .await?;
    assert_eq!(health["status"], "pass", "{health}");
    assert_eq!(health["weave"]["sha256"], sha256(weave().as_bytes()));
    assert_ne!(
        health["weave"]["sha256"],
        sha256(weave().replace(SCHEMA_LINE, "").as_bytes())
    );

    stoe.shutdown().await;
    Ok(())
}
