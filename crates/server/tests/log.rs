//! The laptop host keeps each record's log and serves it at
//! `GET /records/{id}`: a stoe started from a threading, talked to over
//! HTTP, its commands real shell lines.
//!
//! The spec has no requirement id for the log yet: each test cites
//! decisions 0024 and 0025, points 5 to 7.

use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use stoe_host::threading::Threading;
use stoe_server::http::RECORDS_PATH;
use stoe_server::threading;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A folder of its own in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("stoe-log-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A record posted goes from `new` to `work`; completed is `done`, failed
/// `failed`.
const WEAVE: &str = r#"{
  "weavecode": 0.1,
  "start": "new",
  "state": {
    "new": { "move": [{ "go": "work" }] },
    "work": { "run": "work", "move": [{ "completed": "done" }, { "failed": "failed" }] },
    "done": {},
    "failed": {}
  }
}"#;

/// The command `work` names: `slow` sleeps past its limit of a second,
/// `bad` writes twenty bytes and a newline on stderr, of which the last 8
/// are kept, and exits 1; anything
/// else writes `ok` there and passes.
const WORK: &str = r#"r=$(cat); case "$r" in *slow*) sleep 5;; *bad*) echo 'abcdefghij0123456789' >&2; exit 1;; *) echo ok >&2;; esac"#;

/// The repository's `adapters/append-to-file`.
fn append_to_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../adapters/append-to-file")
}

/// Decisions 0024 and 0025, points 5 to 7, and findings 75 and 79. On the
/// laptop host, `GET /records/{id}` serves the record held under that ID
/// with its log, behind the token: being placed, then each move, the move
/// after a command with its line, its exit and the end of its stderr, as
/// much as the threading's `log_keep` keeps, and `cut` when that was not
/// all of it. A command killed at its limit is `TimedOut` in the log and
/// in the events alike. The events say the same stderr as the log. An ID
/// nothing is held under is 404, in words.
#[tokio::test]
async fn a_record_keeps_its_log_on_the_laptop() -> TestResult {
    let scratch = Scratch::new("log")?;
    let weave = scratch.0.join("desk.json");
    std::fs::write(&weave, WEAVE)?;
    let kept = scratch.0.join("events.jsonl");
    let threading = json!({
        "weave": weave,
        "port": 0,
        "token": { "env": "LOG_TOKEN" },
        "log_keep": "8b",
        "leaves": { "work": { "command": WORK, "limit": "1s" } },
        "adapters": [{
            "command": format!(
                "STOE_EVENTS_FILE='{}' '{}'",
                kept.display(),
                append_to_file().display()
            ),
            "events": ["stoelzl.command.ended", "stoelzl.record.moved"]
        }]
    });
    let document = Threading::from_json(&threading.to_string())?;
    let host = threading::settle_with(document, |name| {
        (name == "LOG_TOKEN").then(|| "t0ken".to_string())
    })?;
    let stoe = host.start().await?;
    let base = stoe.base_url().to_string();
    let client = reqwest::Client::new();

    let mut ids = Vec::new();
    for kind in ["ok", "bad", "slow"] {
        let reply: Value = client
            .post(format!("{base}{RECORDS_PATH}"))
            .bearer_auth("t0ken")
            .json(&json!({ "kind": kind }))
            .send()
            .await?
            .json()
            .await?;
        ids.push(reply["id"].as_str().unwrap_or_default().to_string());
    }
    let [ok, bad, slow] = ids.as_slice() else {
        return Err(format!("{ids:?}").into());
    };

    let record = |id: &str| {
        client
            .get(format!("{base}{RECORDS_PATH}/{id}"))
            .bearer_auth("t0ken")
            .send()
    };
    // Each record's command ends, and it leaves `work`.
    let deadline = Instant::now() + Duration::from_secs(20);
    for id in &ids {
        loop {
            let served: Value = record(id).await?.json().await?;
            if served["log"].as_array().is_some_and(|log| log.len() == 3) {
                break;
            }
            if Instant::now() > deadline {
                return Err(format!("{id} did not move on: {served}").into());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    let response = record(bad).await?;
    assert_eq!(response.status().as_u16(), 200);
    let served: Value = response.json().await?;
    assert_eq!(served["id"], bad.as_str());
    assert_eq!(served["state"], "failed");
    assert_eq!(served["record"], json!({ "kind": "bad" }));
    assert!(served["record"].get("state").is_none());
    let log = served["log"].as_array().cloned().unwrap_or_default();
    let without_at = |entry: &Value| {
        let mut entry = entry.clone();
        assert!(entry["at"].is_string(), "{entry}");
        entry.as_object_mut().map(|entry| entry.remove("at"));
        entry
    };
    let log: Vec<Value> = log.iter().map(without_at).collect();
    assert_eq!(
        log,
        [
            json!({ "to": "new", "reason": "Posted" }),
            json!({ "from": "new", "to": "work", "reason": "Otherwise" }),
            json!({
                "from": "work", "to": "failed", "reason": "Failed",
                "command": "work", "exit": 1, "stderr": "[cut]\n3456789", "cut": true
            }),
        ]
    );

    let served: Value = record(ok).await?.json().await?;
    let last = without_at(&served["log"][2]);
    assert_eq!(
        last,
        json!({
            "from": "work", "to": "done", "reason": "Completed",
            "command": "work", "exit": 0, "stderr": "ok"
        })
    );

    let served: Value = record(slow).await?.json().await?;
    let last = without_at(&served["log"][2]);
    assert_eq!(
        last,
        json!({ "from": "work", "to": "failed", "reason": "TimedOut", "command": "work" })
    );

    // The events say what the log says: the same kept end, the same reason.
    let deadline = Instant::now() + Duration::from_secs(20);
    let events: Vec<Value> = loop {
        let text = std::fs::read_to_string(&kept).unwrap_or_default();
        let events: Vec<Value> = text
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        if events.len() >= 9 || Instant::now() > deadline {
            break events;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let of = |kind: &str, id: &str| {
        events
            .iter()
            .rev()
            .find(|event| event["type"] == kind && event["subject"] == id)
            .map(|event| event["data"].clone())
            .unwrap_or_default()
    };
    assert_eq!(of("stoelzl.command.ended", bad)["stderr"], "[cut]\n3456789");
    assert_eq!(of("stoelzl.record.moved", slow)["reason"], "TimedOut");

    // Nothing held under an ID: 404, in words. Behind the token.
    let response = record("99").await?;
    assert_eq!(response.status().as_u16(), 404);
    let said: Value = response.json().await?;
    assert_eq!(said, json!({ "error": "no record is held under \"99\"" }));
    let response = client
        .get(format!("{base}{RECORDS_PATH}/{ok}"))
        .send()
        .await?;
    assert_eq!(response.status().as_u16(), 401);
    stoe.shutdown().await;
    Ok(())
}
