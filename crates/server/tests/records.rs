//! A stol's records as REST, through the `stol` binary (decision 0044): a
//! record that waits in a state with no command is moved by a patch that
//! sets the field its way out reads, and a record deleted while its
//! command runs has that command killed.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A folder in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let folder = format!("stol-records-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    /// The file `name` in the folder, holding `text`.
    fn holding(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `stol --host <threading>`, started, and the address it listens on.
async fn serve(threading: &Path) -> Result<(Child, String), Failure> {
    let mut process = Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("--host")
        .arg(threading)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = process.stdout.take().ok_or("the process has no stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    loop {
        let line = lines.next_line().await?.ok_or("the stol never listened")?;
        if let Some((_, url)) = line.split_once(" listening on ") {
            return Ok((process, url.to_string()));
        }
    }
}

/// The JSON `response` carries, with its status.
async fn read(response: reqwest::Response) -> Result<(u16, Value), Failure> {
    let status = response.status().as_u16();
    Ok((status, response.json().await?))
}

/// **`STOL-patch`** / **`STOL-http-held`** (decision 0044). A weave whose
/// state has no command and one way out, open when the record has an
/// `answer`: a record posted waits there; a `PATCH` that sets `answer`
/// moves it, by the weave's way out, and the reply and the log say so.
/// `GET /records?state=` lists it where it is, `/held` is not served, and
/// `GET /weave` is the weave's file, byte for byte.
#[tokio::test]
async fn stol_patch_a_record_that_waits_is_moved_by_a_patch() -> TestResult {
    let scratch = Scratch::new("asking")?;
    let written = r#"{
  "weavecode": 0.1,
  "start": "asking",
  "state": {
    "asking": { "move": [{ "when": { "ne": ["answer", null] }, "go": "answered" }] },
    "answered": {}
  }
}
"#;
    let weave = scratch.holding("asking.stol.json", written)?;
    let threading = json!({ "weave": weave, "port": 0 }).to_string();
    let threading = scratch.holding("host.json", &threading)?;
    let (_process, base) = serve(&threading).await?;
    let client = reqwest::Client::new();

    let posted = client
        .post(format!("{base}/records"))
        .json(&json!({ "question": "what next?" }))
        .send()
        .await?;
    assert_eq!(read(posted).await?, (201, json!({ "id": "1" })));

    // It waits: nothing moves it, and it is listed where it is.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let asking = client
        .get(format!("{base}/records?state=asking"))
        .send()
        .await?;
    let (status, asking) = read(asking).await?;
    assert_eq!(status, 200);
    assert_eq!(asking[0]["id"], "1");
    assert_eq!(asking[0]["state"], "asking");
    let answered = format!("{base}/records?state=answered");
    let none = client.get(&answered).send().await?;
    assert_eq!(read(none).await?, (200, json!([])));

    let patched = client
        .patch(format!("{base}/records/1"))
        .json(&json!({ "answer": "ship it" }))
        .send()
        .await?;
    let (status, record) = read(patched).await?;
    assert_eq!(status, 200, "{record}");
    assert_eq!(record["state"], "answered");
    assert_eq!(
        record["record"],
        json!({ "question": "what next?", "answer": "ship it" })
    );
    let reasons: Vec<&Value> = record["log"]
        .as_array()
        .ok_or("no log")?
        .iter()
        .map(|entry| &entry["reason"])
        .collect();
    assert_eq!(reasons, ["Posted", "Patched", "When"]);

    let shown = client.get(format!("{base}/records/1")).send().await?;
    assert_eq!(read(shown).await?, (200, record.clone()));
    let listed = client.get(&answered).send().await?;
    let (_, listed) = read(listed).await?;
    assert_eq!(listed[0]["id"], "1");

    let held = client.get(format!("{base}/held")).send().await?;
    assert_eq!(held.status().as_u16(), 404);
    let put = client.put(format!("{base}/records/1")).send().await?;
    assert_eq!(put.status().as_u16(), 405);
    let weave = client.get(format!("{base}/weave")).send().await?;
    assert_eq!(weave.status().as_u16(), 200);
    assert_eq!(weave.text().await?, written);
    Ok(())
}

/// **`STOL-delete`** (decision 0044). A record deleted while its state's
/// command runs is gone at once, and the laptop kills the command: what
/// the command would have done after is not done. A patch at that time is
/// refused, 409.
#[tokio::test]
async fn stol_delete_while_a_command_runs_kills_it() -> TestResult {
    let scratch = Scratch::new("working")?;
    let weave = scratch.holding(
        "working.stol.json",
        r#"{
            "weavecode": 0.1,
            "start": "working",
            "state": {
                "working": { "run": "work", "move": [{ "completed": "worked" }] },
                "worked": {}
            }
        }"#,
    )?;
    let began = scratch.0.join("began");
    let finished = scratch.0.join("finished");
    let command = format!(
        "touch '{}'; sleep 1; touch '{}'",
        began.display(),
        finished.display()
    );
    let threading = json!({
        "weave": weave,
        "port": 0,
        "leaves": { "work": { "command": command, "limit": "1m" } }
    });
    let threading = scratch.holding("host.json", &threading.to_string())?;
    let (_process, base) = serve(&threading).await?;
    let client = reqwest::Client::new();

    let posted = client
        .post(format!("{base}/records"))
        .json(&json!({ "job": 1 }))
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    for _ in 0..500 {
        if began.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(began.exists(), "the command never began");

    let patched = client
        .patch(format!("{base}/records/1"))
        .json(&json!({ "job": 2 }))
        .send()
        .await?;
    assert_eq!(patched.status().as_u16(), 409);
    let deleted = client.delete(format!("{base}/records/1")).send().await?;
    assert_eq!(deleted.status().as_u16(), 204);
    assert_eq!(deleted.text().await?, "");

    // Past the command's second: it was killed, and no record came back.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(!finished.exists(), "the command ran on to its end");
    let held = client.get(format!("{base}/records")).send().await?;
    assert_eq!(read(held).await?, (200, json!([])));
    Ok(())
}
