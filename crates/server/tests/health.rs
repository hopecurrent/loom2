//! `GET /health` on the laptop host: a loom says it is running and what it
//! is, to anyone, token or none.
//!
//! The spec has no requirement id for it yet: these tests cite decision
//! 0025 ("the health reply").

use std::error::Error;
use std::path::PathBuf;

use serde_json::{Value, json};
use stoe_engine::serve::{release_id, sha256};
use stoe_server::host::{self, HostDocument};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A draft, as its bytes are written: spaces and all, so that its SHA-256
/// is of what was handed over and not of the draft read and written again.
const DESK: &str = "{ \"weavecode\": 1, \"start\": \"new\",\n  \"state\": { \"new\": { \"move\": [{ \"go\": \"done\" }] }, \"done\": {} } }\n";

/// Decision 0025. `GET /health` replies 200 as `application/health+json`:
/// `status` `pass`, `releaseId` the build, `version` the weavecode
/// version, and the draft's name and the SHA-256 of its file's bytes. It
/// is served without the token when one is set, where `GET /held` is not.
#[tokio::test]
async fn health_says_the_loom_runs_and_what_it_is() -> TestResult {
    let file = std::env::temp_dir().join(format!("loom-health-{}-desk.json", std::process::id()));
    std::fs::write(&file, DESK)?;
    let file = Scratch(file);
    let document = HostDocument::from_json(
        &json!({ "draft": file.0, "port": 0, "token": { "env": "STOE_TOKEN" } }).to_string(),
    )?;
    let host = host::settle_with(document, |_| Some("s3cret".to_string()))?;
    let name = host::name_of(&file.0);
    let loom = host.start().await?;
    let client = reqwest::Client::new();

    let health = client
        .get(format!("{}/health", loom.base_url()))
        .send()
        .await?;
    assert_eq!(health.status().as_u16(), 200);
    assert_eq!(
        health.headers().get("content-type"),
        Some(&"application/health+json".parse()?)
    );
    let body: Value = health.json().await?;
    assert_eq!(
        body,
        json!({
            "status": "pass",
            "releaseId": release_id(),
            "version": "1",
            "draft": { "name": name, "sha256": sha256(DESK.as_bytes()) },
        })
    );
    assert!(
        body["releaseId"]
            .as_str()
            .is_some_and(|release| release.starts_with(env!("CARGO_PKG_VERSION")))
    );

    let held = client
        .get(format!("{}/held", loom.base_url()))
        .send()
        .await?;
    assert_eq!(held.status().as_u16(), 401);

    loom.shutdown().await;
    Ok(())
}
