//! The manifest a running stol serves.
//!
//! **`STOL-http-manifest`.** A stol advertises itself at
//! `/.well-known/stol.json`: its name, from where it is started, and where
//! it is reached. This test starts the dev example on port 0 and reads the
//! manifest back over real HTTP, so a manifest that stopped naming its stol
//! fails here rather than in a reader's browser.

mod example;

use std::error::Error;

use stol_core::StolManifest;
use stol_server::{
    command::Leaves,
    http::MANIFEST_PATH,
    stol::{HostConfig, RunningStol},
    threading,
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// The example stol called `name`, started from its file, on a random
/// localhost port, with `cat` for its commands `work` and `check`: the
/// dev weave has no leaves folder, and a command that is in none is
/// refused at start.
async fn start(name: &str) -> Result<RunningStol, std::io::Error> {
    let config = HostConfig {
        leaves: Leaves::none().with("work", "cat").with("check", "cat"),
        ..HostConfig::default()
    };
    threading::start_at(&example::path(name), ("127.0.0.1", 0), None, config).await
}

/// `GET /.well-known/stol.json` from a running stol.
async fn manifest_of(stol: &RunningStol) -> Result<StolManifest, Box<dyn Error + Send + Sync>> {
    Ok(reqwest::Client::new()
        .get(format!("{}{MANIFEST_PATH}", stol.base_url()))
        .send()
        .await?
        .json()
        .await?)
}

/// **`STOL-http-manifest`.** The manifest of the dev example names it after
/// its file and says where it is reached.
#[tokio::test]
async fn dev_manifest_names_the_stol_and_its_endpoint() -> TestResult {
    let stol = start("dev").await?;

    let manifest = manifest_of(&stol).await?;
    assert_eq!(manifest.name, "dev");
    assert_eq!(manifest.endpoint, stol.base_url());

    Ok(())
}

/// **`STOL-http-manifest`** (item 23.23e). The manifest is at
/// `/.well-known/stol.json`; `/.well-known/loom.json`, where it was, is a
/// path the stol does not serve, 404.
#[tokio::test]
async fn stol_http_manifest_is_at_well_known_stol_json() -> TestResult {
    let stol = start("dev").await?;
    assert_eq!(MANIFEST_PATH, "/.well-known/stol.json");
    let client = reqwest::Client::new();
    let here = client
        .get(format!("{}/.well-known/stol.json", stol.base_url()))
        .send()
        .await?;
    assert_eq!(here.status().as_u16(), 200);
    let gone = client
        .get(format!("{}/.well-known/loom.json", stol.base_url()))
        .send()
        .await?;
    assert_eq!(gone.status().as_u16(), 404);
    Ok(())
}
