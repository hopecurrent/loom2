//! `GET /health` on the laptop host: a stoe says it is running and what it
//! is, to anyone, token or none.
//!
//! The spec has no requirement id for it yet: these tests cite decision
//! 0025 ("the health reply").

use std::error::Error;
use std::path::PathBuf;

use serde_json::{Value, json};
use stoe_host::serve::{release_id, sha256};
use stoe_server::threading::{self, Threading};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A weave, as its bytes are written: spaces and all, so that its SHA-256
/// is of what was handed over and not of the weave read and written again.
const DESK: &str = "{ \"weavecode\": 0.1, \"start\": \"new\",\n  \"state\": { \"new\": { \"move\": [{ \"go\": \"done\" }] }, \"done\": {} } }\n";

/// Decision 0025. `GET /health` replies 200 as `application/health+json`:
/// `status` `pass`, `releaseId` the build, `version` the weavecode
/// version, and the weave's name and the SHA-256 of its file's bytes. It
/// is served without the token when one is set, where `GET /held` is not.
#[tokio::test]
async fn health_says_the_stoe_runs_and_what_it_is() -> TestResult {
    let file = std::env::temp_dir().join(format!("stoe-health-{}-desk.json", std::process::id()));
    std::fs::write(&file, DESK)?;
    let file = Scratch(file);
    let document = Threading::from_json(
        &json!({ "weave": file.0, "port": 0, "token": { "env": "STOE_TOKEN" } }).to_string(),
    )?;
    let host = threading::settle_with(document, |_| Some("s3cret".to_string()))?;
    let name = threading::name_of(&file.0);
    let stoe = host.start().await?;
    let client = reqwest::Client::new();

    let health = client
        .get(format!("{}/health", stoe.base_url()))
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
            "version": 0.1,
            "weave": { "name": name, "sha256": sha256(DESK.as_bytes()) },
        })
    );
    assert!(
        body["releaseId"]
            .as_str()
            .is_some_and(|release| release.starts_with(env!("CARGO_PKG_VERSION")))
    );

    let held = client
        .get(format!("{}/held", stoe.base_url()))
        .send()
        .await?;
    assert_eq!(held.status().as_u16(), 401);

    stoe.shutdown().await;
    Ok(())
}

/// Decision 0026, point 8: a weave's file is best named `*.stoe.json`, and
/// a stoe started from one with no name of its own drops the whole suffix,
/// on `GET /health` and in the manifest. The name is a convention: a weave
/// in a file with any other name is read and served as well, named after
/// its file as before, or by the name it is given where its file's name is
/// not a stoe's name (`[a-z0-9-]+`).
#[tokio::test]
async fn health_names_the_stoe_without_stoe_json_and_any_name_is_served() -> TestResult {
    let stem = format!("stoe-health-{}-named", std::process::id());
    for (file, given, name) in [
        (format!("{stem}.stoe.json"), None, stem.as_str()),
        (format!("{stem}.json"), None, stem.as_str()),
        (stem.clone(), None, stem.as_str()),
        (format!("{stem}.weave"), Some("desk"), "desk"),
    ] {
        let file = Scratch(std::env::temp_dir().join(file));
        std::fs::write(&file.0, DESK)?;
        let document = Threading::from_json(&json!({ "weave": file.0, "port": 0 }).to_string())?;
        let mut host = threading::settle_with(document, |_| None)?;
        host.name = given.map(str::to_string);
        let stoe = host.start().await?;
        let client = reqwest::Client::new();
        let health: Value = client
            .get(format!("{}/health", stoe.base_url()))
            .send()
            .await?
            .json()
            .await?;
        assert_eq!(health["weave"]["name"], json!(name), "{}", file.0.display());
        assert_eq!(
            health["weave"]["sha256"],
            json!(sha256(DESK.as_bytes())),
            "{}",
            file.0.display()
        );
        stoe.shutdown().await;
    }
    Ok(())
}
