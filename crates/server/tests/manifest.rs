//! The manifest a running loom serves.
//!
//! **`LOOM-http-manifest`.** A loom advertises itself at
//! `/.well-known/loom.json`: its name, the record types it reads and writes,
//! and a gate that says what it enforces. These tests start a loom on port 0
//! and read the manifest back over real HTTP, so a manifest that stopped naming
//! its loom, stopped naming its record types, or fell back to the placeholder
//! gate `"none wired"` fails here rather than in a reader's browser.

use std::error::Error;

use loom_core::LoomManifest;
use loom_server::{
    http::MANIFEST_PATH,
    weave::{RunningLoom, start_ci, start_dev},
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// `GET /.well-known/loom.json` from a running loom.
async fn manifest_of(loom: &RunningLoom) -> Result<LoomManifest, Box<dyn Error + Send + Sync>> {
    Ok(reqwest::Client::new()
        .get(format!("{}{MANIFEST_PATH}", loom.base_url()))
        .send()
        .await?
        .json()
        .await?)
}

/// The manifest claims the loom's name, a non-empty set of record types on
/// both sides of the wire, and a gate that is more than the placeholder.
fn assert_manifest_is_true(manifest: &LoomManifest, name: &str) {
    assert_eq!(manifest.name, name);
    assert!(
        !manifest.consumes.is_empty(),
        "{name} consumes no record type"
    );
    assert!(
        !manifest.produces.is_empty(),
        "{name} produces no record type"
    );
    assert_ne!(manifest.gate, "none wired", "{name} has no gate wired");
}

/// **`LOOM-http-manifest`.** The dev loom's manifest names the dev loom and a
/// real gate.
#[tokio::test]
async fn dev_manifest_names_loom_and_gate() -> TestResult {
    let loom = start_dev().await?;

    let manifest = manifest_of(&loom).await?;
    assert_manifest_is_true(&manifest, "dev-loom");
    assert_eq!(manifest.endpoint, loom.base_url());

    Ok(())
}

/// **`LOOM-http-manifest`.** The CI loom's manifest names the CI loom and a
/// real gate, with no upstream configured.
#[tokio::test]
async fn ci_manifest_names_loom_and_gate() -> TestResult {
    let loom = start_ci(None).await?;

    let manifest = manifest_of(&loom).await?;
    assert_manifest_is_true(&manifest, "ci-loom");
    assert_eq!(manifest.endpoint, loom.base_url());

    Ok(())
}
