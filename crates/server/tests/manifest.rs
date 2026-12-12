//! The manifest a running stoe serves.
//!
//! **`STOE-http-manifest`.** A stoe advertises itself at
//! `/.well-known/stoe.json`: its name, from where it is started, and where
//! it is reached. This test starts the dev example on port 0 and reads the
//! manifest back over real HTTP, so a manifest that stopped naming its stoe
//! fails here rather than in a reader's browser.

mod example;

use std::error::Error;

use stoe_core::StoeManifest;
use stoe_server::{
    command::Leaves,
    http::MANIFEST_PATH,
    stoe::{HostConfig, RunningStoe},
    threading,
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// The example stoe called `name`, started from its file, on a random
/// localhost port, with `cat` for its commands `work` and `check`: the
/// dev weave has no leaves folder, and a command that is in none is
/// refused at start.
async fn start(name: &str) -> Result<RunningStoe, std::io::Error> {
    let config = HostConfig {
        leaves: Leaves::none().with("work", "cat").with("check", "cat"),
        ..HostConfig::default()
    };
    threading::start_at(&example::path(name), ("127.0.0.1", 0), None, config).await
}

/// `GET /.well-known/stoe.json` from a running stoe.
async fn manifest_of(stoe: &RunningStoe) -> Result<StoeManifest, Box<dyn Error + Send + Sync>> {
    Ok(reqwest::Client::new()
        .get(format!("{}{MANIFEST_PATH}", stoe.base_url()))
        .send()
        .await?
        .json()
        .await?)
}

/// **`STOE-http-manifest`.** The manifest of the dev example names it after
/// its file and says where it is reached.
#[tokio::test]
async fn dev_manifest_names_the_stoe_and_its_endpoint() -> TestResult {
    let stoe = start("dev").await?;

    let manifest = manifest_of(&stoe).await?;
    assert_eq!(manifest.name, "dev");
    assert_eq!(manifest.endpoint, stoe.base_url());

    Ok(())
}

/// **`STOE-http-manifest`** (item 23.23e). The manifest is at
/// `/.well-known/stoe.json`; `/.well-known/loom.json`, where it was, is a
/// path the stoe does not serve, 404.
#[tokio::test]
async fn stoe_http_manifest_is_at_well_known_stoe_json() -> TestResult {
    let stoe = start("dev").await?;
    assert_eq!(MANIFEST_PATH, "/.well-known/stoe.json");
    let client = reqwest::Client::new();
    let here = client
        .get(format!("{}/.well-known/stoe.json", stoe.base_url()))
        .send()
        .await?;
    assert_eq!(here.status().as_u16(), 200);
    let gone = client
        .get(format!("{}/.well-known/loom.json", stoe.base_url()))
        .send()
        .await?;
    assert_eq!(gone.status().as_u16(), 404);
    Ok(())
}
