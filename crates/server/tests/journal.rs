//! `Journal`: what a loom held before a restart, it holds after it.
//!
//! **`LOOM-host`** / **`LOOM-step`.** The first tests step the dev loom of the
//! weave by hand over a journal, drop it, which is all a restart is to a store with
//! no shutdown step, and open the same file again. The file is written to
//! directly where a test needs the state a killed process leaves behind.
//! The last test is a whole loom over real HTTP, stopped and started again.

mod woven;

use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use loom_core::Envelope;
use loom_engine::construct::{Loom, LoomParts};
use loom_engine::{Arrival, Engine, Outcome, Store};
use loom_server::{
    host,
    http::{HELD_PATH, RECORDS_PATH},
    journal::Journal,
    weave::HostConfig,
};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A journal file in the system's temporary directory, removed when dropped.
struct JournalFile(PathBuf);

impl JournalFile {
    /// A path no other test uses: the process ID and the test's own `name`.
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("loom-journal-{}-{name}.jsonl", std::process::id()));
        let _ = fs::remove_file(&path);
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Append raw bytes, as a process killed mid-write would have.
    fn append(&self, bytes: &[u8]) -> io::Result<()> {
        OpenOptions::new()
            .append(true)
            .open(&self.0)?
            .write_all(bytes)
    }
}

impl Drop for JournalFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

type Dev = Engine<Value, Journal<Value>>;

/// The dev loom over the journal at `path`, as it is when a process starts.
fn dev(path: &Path) -> Result<Dev, Failure> {
    let mut parts: LoomParts<Value> = woven::definition("dev")?
        .parts("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "dev::journal-test".to_string();
    parts.manifest.endpoint = "http://dev.test".to_string();
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    Ok(Engine::new(loom, Journal::open(path)?))
}

/// A work item as its author sends it.
fn work_item(id: &str) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: "work-item".to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: json!({ "id": id, "kind": "fix", "red_tests": [], "allowed_paths": [] }),
    }
}

/// Where the record `id` stands in `dev`: its state and when it entered it.
fn stands(dev: &Dev, id: &str) -> Option<(String, u64)> {
    let held = dev
        .store()
        .held()
        .into_iter()
        .find(|held| held.id() == id)?;
    let state = held.record().get("state")?.as_str()?;
    Some((state.to_string(), held.entered_at))
}

/// **`LOOM-host`.** A loom stepped over a journal and opened again holds
/// what it held: each record in its state with the time it entered it, what
/// was produced, and the next wake time. The steps after the restart carry
/// on from there, and a record held before it is still held
/// (`LOOM-arrival`).
#[test]
fn looms_host_journal_holds_after_a_restart_what_it_held_before() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("holds");

    let mut before = dev(file.path())?;
    let arrived = before.step(&[Arrival::handed(work_item("wi-1"))], &[], T)?;
    assert_eq!(arrived.outcomes, [Outcome::Accepted]);
    assert_eq!(stands(&before, "wi-1"), Some(("leased".to_string(), T)));
    let produced = before.store().produced().to_vec();
    assert_eq!(produced.len(), 1);
    assert!(arrived.wake.is_some());
    drop(before);

    // Stopped with the item leased: it is leased when the loom is back.
    let mut after = dev(file.path())?;
    assert_eq!(stands(&after, "wi-1"), Some(("leased".to_string(), T)));
    assert_eq!(after.store().produced(), produced);
    assert_eq!(after.store().next_wake()?, arrived.wake);

    // The same work item again is a record held before the restart: one
    // record, still leased, and no second lease.
    let again = after.step(&[Arrival::handed(work_item("wi-1"))], &[], T + 2)?;
    assert_eq!(again.outcomes, [Outcome::Accepted]);
    assert!(again.produced.is_empty());
    assert_eq!(after.store().held().len(), 1);
    assert_eq!(stands(&after, "wi-1"), Some(("leased".to_string(), T)));

    // The lease is counted from the entry the journal kept.
    let lease_ends = arrived.wake.ok_or("a leased item has no wake time")?;
    after.step(&[], &[], lease_ends)?;
    assert_eq!(
        stands(&after, "wi-1"),
        Some(("queued".to_string(), lease_ends))
    );
    drop(after);

    let last = dev(file.path())?;
    assert_eq!(
        stands(&last, "wi-1"),
        Some(("queued".to_string(), lease_ends))
    );
    Ok(())
}

/// **`LOOM-host`.** A process killed between appending what a record
/// produced and saving the record finds the record as it was, steps it
/// again, and produces the same envelope again under the same ID: nothing is
/// lost, and the lease is served once. The record was saved as it was
/// placed, so the lease is named by the time it first arrived, whenever it
/// is stepped again.
#[test]
fn looms_host_journal_killed_between_append_and_save_steps_the_record_again() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("between");

    let mut before = dev(file.path())?;
    before.step(&[Arrival::handed(work_item("wi-1"))], &[], T)?;
    drop(before);
    // The file as the kill left it: the work item as it was placed, then
    // the lease's line, and no line for the record the step went on to save.
    let whole = fs::read_to_string(file.path())?;
    let lines: Vec<&str> = whole.lines().collect();
    assert_eq!(lines.len(), 3, "{whole}");
    assert!(lines[0].contains("Saved"), "{}", lines[0]);
    assert!(lines[1].contains("Produced"), "{}", lines[1]);
    fs::write(file.path(), format!("{}\n{}\n", lines[0], lines[1]))?;

    let mut after = dev(file.path())?;
    assert_eq!(stands(&after, "wi-1"), Some(("queued".to_string(), T)));
    assert_eq!(after.store().produced().len(), 1);

    // The sender was never replied to, and sends again.
    let again = after.step(&[Arrival::handed(work_item("wi-1"))], &[], T + 5)?;
    assert_eq!(again.outcomes, [Outcome::Accepted]);
    assert_eq!(stands(&after, "wi-1"), Some(("leased".to_string(), T + 5)));
    let leases = after.store().produced();
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].id, format!("wi-1::lease::{T}"));
    assert!(leases[0].produced_at >= T + 5);
    Ok(())
}

/// **`LOOM-host`.** A tail with no newline is a write a kill cut short, in a
/// step that was never replied to: the journal opens without it, cuts it from
/// the file, and carries on.
#[test]
fn looms_host_journal_opens_without_a_line_a_kill_cut_short() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("torn");

    let mut before = dev(file.path())?;
    before.step(&[Arrival::handed(work_item("wi-1"))], &[], T)?;
    drop(before);
    let whole = fs::read(file.path())?;
    file.append(br#"{"Saved":[{"envelope":{"id":"wi-2","#)?;

    let mut after = dev(file.path())?;
    assert_eq!(after.store().held().len(), 1);
    assert_eq!(stands(&after, "wi-1"), Some(("leased".to_string(), T)));
    assert_eq!(fs::read(file.path())?, whole);

    // What is written next starts on a line of its own.
    after.step(&[Arrival::handed(work_item("wi-3"))], &[], T + 1)?;
    drop(after);
    let last = dev(file.path())?;
    assert_eq!(stands(&last, "wi-1"), Some(("leased".to_string(), T)));
    assert_eq!(stands(&last, "wi-3"), Some(("leased".to_string(), T + 1)));
    Ok(())
}

/// **`LOOM-host`.** A whole line that is not one the journal wrote is
/// damage, not a crash: the journal does not open, and says which line. A
/// path that is not a file does not open either.
#[test]
fn looms_host_journal_does_not_guess_past_a_damaged_line() -> TestResult {
    let file = JournalFile::new("damaged");
    fs::write(file.path(), "{\"Produced\":[]}\nnot a line\n")?;

    let Err(error) = Journal::<Value>::open(file.path()) else {
        return Err("a damaged journal opened".into());
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    assert!(Journal::<Value>::open(std::env::temp_dir()).is_err());
    Ok(())
}

async fn poll(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!("{base}{RECORDS_PATH}/{record_type}?since=0"))
        .send()
        .await?
        .json()
        .await
}

/// The records of `record_type` the loom at the address holds, as they stand:
/// of what `GET /held` serves, those that arrived as that type.
async fn holds(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    let held: Vec<Envelope> = client
        .get(format!("{base}{HELD_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    Ok(held
        .into_iter()
        .filter(|envelope| envelope.envelope_type == record_type)
        .collect())
}

/// Poll until the one work item the loom at `base` holds is `leased`.
async fn leased(client: &reqwest::Client, base: &str) -> Result<Envelope, Failure> {
    for _ in 0..1_000 {
        let held = holds(client, base, "work-item").await?;
        assert_eq!(held.len(), 1, "{held:?}");
        if held[0].record.get("state") == Some(&json!("leased")) {
            return Ok(held[0].clone());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Reached only when the item is never claimed, which fails the test.
    Err("the work item was never leased".into())
}

/// **`LOOM-host`** / **`LOOM-http-submit`.** A loom started with a journal,
/// stopped and started again from the same file loses nothing it replied
/// 201 for: the work item is served as it stood, with the lease it was
/// claimed under, and the same post again changes nothing. A loom that
/// starts with a record already due steps it without being asked.
#[tokio::test]
async fn looms_host_restarted_loom_loses_nothing_it_replied_201_for() -> TestResult {
    let file = JournalFile::new("restart");
    let client = reqwest::Client::new();
    let dev = woven::path("dev");
    let start = || {
        host::start_at(
            &dev,
            ("127.0.0.1", 0),
            Some(file.path()),
            HostConfig::default(),
        )
    };

    let first = start().await?;
    let posted = client
        .post(format!("{}{RECORDS_PATH}", first.base_url()))
        .json(&work_item("wi-kept"))
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    // Stopped the moment the post is replied to: the work item is claimed.
    first.shutdown().await;

    let second = start().await?;
    let item = leased(&client, second.base_url()).await?;
    assert_eq!(item.id, "wi-kept");
    let leases = poll(&client, second.base_url(), "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    assert!(
        leases[0].id.starts_with("wi-kept::lease::"),
        "{}",
        leases[0].id
    );
    let lease_expiry = leases[0].record.get("lease_expiry").and_then(Value::as_u64);
    second.shutdown().await;

    let third = start().await?;
    let again = client
        .post(format!("{}{RECORDS_PATH}", third.base_url()))
        .json(&work_item("wi-kept"))
        .send()
        .await?;
    assert_eq!(again.status().as_u16(), 201);
    assert_eq!(leased(&client, third.base_url()).await?, item);
    let leases = poll(&client, third.base_url(), "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    assert_eq!(
        leases[0].record.get("lease_expiry").and_then(Value::as_u64),
        lease_expiry
    );
    Ok(())
}
