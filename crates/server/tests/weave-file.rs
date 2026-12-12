//! A stoe is data (decision 0003): served from a weave file, with no
//! Rust type for its record.
//!
//! **`STOE-host`** / **`STOE-construct`.** The stoe here exists only as a
//! JSON document in a file. No struct in this file or any other describes
//! its record, and nothing but the threading names it: the host is told
//! the file, a port, where to keep the records and the leaf for one
//! command, and serves the stoe. Its record is the JSON that arrived.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use stoe_core::StoeManifest;
use stoe_host::AsItStands;
use stoe_server::http::{HELD_PATH, MANIFEST_PATH, RECORDS_PATH};
use stoe_server::stoe::RunningStoe;
use stoe_server::threading::{self, Threading};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 2_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A book club: a book proposed with enough votes is chosen, and is
/// announced by the command `announce`, which takes it: what the command
/// printed is the book now. A book announced to anyone is being read; one
/// announced to no one is unread. A book that does not
/// get the votes in time, or whose announcement failed, is dropped.
const CLUB: &str = r#"{
  "weavecode": 0.1,
  "start": "proposed",
  "state": {
    "proposed": { "move": [
      { "when": { "ge": ["votes", 3] }, "go": "chosen" },
      { "after": "60ms", "go": "dropped" }
    ] },
    "chosen": {
      "take": "announce",
      "move": [
        { "completed": "reading", "when": { "ge": ["announced_to", 1] } },
        { "completed": "unread" },
        { "failed": "dropped" }
      ]
    },
    "reading": {},
    "unread": {}
  }
}"#;

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let file = format!("stoe-weave-file-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let scratch = Self::new(name);
        std::fs::write(&scratch.0, text)?;
        Ok(scratch)
    }

    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Start what the threading `document` says, on localhost.
async fn start(document: &Value) -> Result<RunningStoe, Failure> {
    let host = threading::settle(Threading::from_json(&document.to_string())?)?;
    Ok(host.start().await?)
}

async fn post(client: &reqwest::Client, base: &str, record: &Value) -> Result<u16, Failure> {
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(record)
        .send()
        .await?;
    Ok(posted.status().as_u16())
}

/// The records the stoe at the address holds, as they stand: what
/// `GET /held` serves.
async fn holds(client: &reqwest::Client, base: &str) -> Result<Vec<AsItStands>, Failure> {
    let held: Vec<AsItStands> = client
        .get(format!("{base}{HELD_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    Ok(held)
}

/// Poll `base` until the record under `id` is in `state`, and reply with
/// it: a bounded wait.
async fn wait_for(
    client: &reqwest::Client,
    base: &str,
    id: &str,
    state: &str,
) -> Result<Value, Failure> {
    let mut last = Value::Null;
    for _ in 0..TRIES {
        let held = holds(client, base).await?;
        if let Some(found) = held.into_iter().find(|one| one.id == id) {
            if found.state == state {
                return Ok(found.record);
            }
            last = found.record;
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err(format!("{id} never reached {state:?}; it stands as {last}").into())
}

/// **`STOE-host`.** A stoe is served from a weave file with no Rust
/// type for it. The threading names the file; the manifest is the
/// weave's. A book with the votes passes the guard, the host runs the
/// leaf for the command of the state it enters, and what the command
/// printed is the book now (`STOE-verb`): it is being read. A book without the votes,
/// and one that does not say, wait for the timeout and are dropped. Stopped
/// and started again from the same data file, the stoe still holds all of
/// them.
#[tokio::test]
async fn stoe_host_serves_a_stoe_from_a_weave_file_with_no_rust_type() -> TestResult {
    let weave = Scratch::holding("club.json", CLUB)?;
    let data = Scratch::new("club.journal");
    let document = json!({
        "weave": weave.path(),
        "port": 0,
        "data": data.path(),
        "leaves": {
            "announce": {
                "command": "sed 's/^{/{\"announced_to\": 12, /'",
                "limit": "20s"
            }
        }
    });
    let stoe = start(&document).await?;
    let base = stoe.base_url().to_string();
    let client = reqwest::Client::new();

    let manifest: StoeManifest = client
        .get(format!("{base}{MANIFEST_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    // The stoe is named after its weave's file, without `.json`.
    let file = format!("stoe-weave-file-{}-club", std::process::id());
    assert_eq!(manifest.name, file);

    // The state a sender writes is not read: every book is proposed. The
    // store hands out the IDs, `1` to `3` in the order posted.
    let books = [
        (
            "b-1",
            json!({ "title": "Middlemarch", "votes": 5, "state": "reading" }),
        ),
        ("b-2", json!({ "title": "Ulysses", "votes": 1 })),
        ("b-3", json!({ "title": "Emma" })),
    ];
    for (id, record) in books {
        let status = post(&client, &base, &record).await?;
        assert_eq!(status, 201, "{id}");
    }

    let read = wait_for(&client, &base, "1", "reading").await?;
    assert_eq!(read["title"], "Middlemarch");
    assert_eq!(read["votes"], 5);
    assert_eq!(read["announced_to"], 12);
    // Since when it is in its state is served beside the record, not in it.
    assert_eq!(read.get("entered_at"), None, "{read}");

    for id in ["2", "3"] {
        wait_for(&client, &base, id, "dropped").await?;
    }

    stoe.shutdown().await;
    let again = start(&document).await?;
    let held = holds(&client, again.base_url()).await?;
    let states: Vec<(&str, &str)> = held
        .iter()
        .map(|one| (one.id.as_str(), one.state.as_str()))
        .collect();
    assert_eq!(
        states,
        [("1", "reading"), ("2", "dropped"), ("3", "dropped")]
    );
    Ok(())
}

/// **`STOE-construct`.** A weave file is validated as a weave
/// built in Rust is, and a host that is told one that is not a stoe does
/// not start: a file that is not there, a document with a key it does not
/// know, a weave that does not say `"weavecode": 0.1` (decision 0025, point
/// 12), and a way out that can never be taken are each refused, in words
/// that say which.
#[tokio::test]
async fn stoe_construct_weave_file_that_is_not_a_stoe_does_not_start() -> TestResult {
    let refused = |document: Value| async move {
        match start(&document).await {
            Ok(_) => "the stoe started".to_string(),
            Err(error) => error.to_string(),
        }
    };

    let absent = refused(json!({ "weave": "no/such/club.json", "port": 0 })).await;
    assert!(absent.starts_with("weave no/such/club.json: "), "{absent}");

    let misspelt = Scratch::holding(
        "misspelt.json",
        &CLUB.replace(r#""start""#, r#""starts_at""#),
    )?;
    let error = refused(json!({ "weave": misspelt.path(), "port": 0 })).await;
    assert!(error.contains("unknown field `starts_at`"), "{error}");

    let unversioned = Scratch::holding(
        "unversioned.json",
        &CLUB.replace(r#""weavecode": 0.1,"#, ""),
    )?;
    let error = refused(json!({ "weave": unversioned.path(), "port": 0 })).await;
    assert!(
        error.contains(
            "a weave says the weavecode version it is written in, at the top: write \"weavecode\": 0.1"
        ),
        "{error}"
    );

    let dead = CLUB.replace(
        r#""unread": {}"#,
        r#""unread": { "move": [{ "go": "told" }, { "after": "1s", "go": "dropped" }] }"#,
    );
    let dead = Scratch::holding("dead.json", &dead)?;
    let error = refused(json!({
        "weave": dead.path(),
        "port": 0,
        "leaves": { "announce": { "command": "cat" } }
    }))
    .await;
    assert!(
        error.contains("the way out to \"dropped\" can never be taken"),
        "{error}"
    );

    Ok(())
}
