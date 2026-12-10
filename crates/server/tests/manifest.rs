//! The manifest a running loom serves.
//!
//! **`LOOM-http-manifest`.** A loom advertises itself at
//! `/.well-known/loom.json`: its name, from where it is started, and where
//! it is reached. This test starts the dev example on port 0 and reads the
//! manifest back over real HTTP, so a manifest that stopped naming its loom
//! fails here rather than in a reader's browser.

mod example;

use std::error::Error;

use loom_core::LoomManifest;
use loom_server::{
    command::Leaves,
    host,
    http::MANIFEST_PATH,
    weave::{HostConfig, RunningLoom},
};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// The example loom called `name`, started from its file, on a random
/// localhost port, with `cat` for its commands `work` and `check`: the
/// dev definition has no leaves folder, and a command that is in none is
/// refused at start.
async fn start(name: &str) -> Result<RunningLoom, std::io::Error> {
    let config = HostConfig {
        leaves: Leaves::none().with("work", "cat").with("check", "cat"),
        ..HostConfig::default()
    };
    host::start_at(&example::path(name), ("127.0.0.1", 0), None, config).await
}

/// `GET /.well-known/loom.json` from a running loom.
async fn manifest_of(loom: &RunningLoom) -> Result<LoomManifest, Box<dyn Error + Send + Sync>> {
    Ok(reqwest::Client::new()
        .get(format!("{}{MANIFEST_PATH}", loom.base_url()))
        .send()
        .await?
        .json()
        .await?)
}

/// **`LOOM-http-manifest`.** The manifest of the dev example names it after
/// its file and says where it is reached.
#[tokio::test]
async fn dev_manifest_names_the_loom_and_its_endpoint() -> TestResult {
    let loom = start("dev").await?;

    let manifest = manifest_of(&loom).await?;
    assert_eq!(manifest.name, "dev");
    assert_eq!(manifest.endpoint, loom.base_url());

    Ok(())
}
