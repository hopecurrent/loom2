//! `Journal`: what a loom held before a restart, it holds after it.
//!
//! **`LOOM-host`** / **`LOOM-step`.** The first tests step the dev loom by
//! hand over a journal, drop it, which is all a restart is to a store with
//! no shutdown step, and open the same file again. The file is written to
//! directly where a test needs the state a killed process leaves behind.
//! The last test is a whole loom over real HTTP, stopped and started again.

use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use loom_core::Envelope;
use loom_engine::{Answer, Arrival, Engine, Store};
use loom_server::{
    construct::Loom,
    domains::{self, dev::WorkItem},
    http::RECORDS_PATH,
    journal::Journal,
    weave::{HostConfig, Served},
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

type Dev = Engine<WorkItem, Journal<WorkItem>>;

/// The dev loom over the journal at `path`, as it is when a process starts.
fn dev(path: &Path) -> Result<Dev, Failure> {
    let mut parts = domains::dev_parts()?;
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
    Some((held.record().state.clone(), held.entered_at))
}

/// **`LOOM-host`.** A loom stepped over a journal and opened again holds
/// what it held: each record in its state with the time it entered it, what
/// was produced, and the next wake time. The steps after the restart carry
/// on from there, and an arrival seen before it is still seen.
#[test]
fn looms_host_journal_holds_after_a_restart_what_it_held_before() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("holds");

    let mut before = dev(file.path())?;
    let arrived = before.step(&[Arrival::handed(work_item("wi-1"))], T)?;
    assert_eq!(arrived.answers, [Answer::Accepted]);
    assert_eq!(stands(&before, "wi-1"), Some(("leased".to_string(), T)));
    drop(before);

    // Stopped with the item leased: it is leased when the loom is back.
    let mut before = dev(file.path())?;
    assert_eq!(stands(&before, "wi-1"), Some(("leased".to_string(), T)));
    let started = before.step(&[], T + 1)?;
    assert_eq!(
        stands(&before, "wi-1"),
        Some(("running".to_string(), T + 1))
    );
    let produced = before.store().produced().to_vec();
    assert_eq!(produced.len(), 1);
    drop(before);

    let mut after = dev(file.path())?;
    assert_eq!(stands(&after, "wi-1"), Some(("running".to_string(), T + 1)));
    assert_eq!(after.store().produced(), produced);
    assert_eq!(after.store().next_wake()?, started.wake);
    assert!(started.wake.is_some());

    // The same work item again was seen before the restart: one record,
    // still running, and no second lease.
    let again = after.step(&[Arrival::handed(work_item("wi-1"))], T + 2)?;
    assert_eq!(again.answers, [Answer::Accepted]);
    assert!(again.produced.is_empty());
    assert_eq!(after.store().held().len(), 1);
    assert_eq!(stands(&after, "wi-1"), Some(("running".to_string(), T + 1)));

    // The lease is counted from the entry the journal kept.
    let lease_ends = started.wake.ok_or("a running item has no wake time")?;
    after.step(&[], lease_ends)?;
    assert_eq!(
        stands(&after, "wi-1"),
        Some(("lost".to_string(), lease_ends))
    );
    drop(after);

    let last = dev(file.path())?;
    assert_eq!(
        stands(&last, "wi-1"),
        Some(("lost".to_string(), lease_ends))
    );
    Ok(())
}

/// **`LOOM-host`.** A process killed between appending what a record
/// produced and saving the record finds the record as it was, steps it
/// again, and produces the same envelope again under the same ID: nothing is
/// lost, and the lease is served once.
#[test]
fn looms_host_journal_killed_between_append_and_save_steps_the_record_again() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("between");

    let mut before = dev(file.path())?;
    before.step(&[Arrival::handed(work_item("wi-1"))], T)?;
    drop(before);
    // The file as the kill left it: the lease's line, and no line for the
    // record the step went on to save.
    let whole = fs::read_to_string(file.path())?;
    let first_line = whole.lines().next().ok_or("the journal is empty")?;
    assert!(first_line.contains("Produced"), "{first_line}");
    fs::write(file.path(), format!("{first_line}\n"))?;

    let mut after = dev(file.path())?;
    assert!(after.store().held().is_empty());
    assert_eq!(after.store().produced().len(), 1);

    // The sender was never answered, and sends again.
    let again = after.step(&[Arrival::handed(work_item("wi-1"))], T + 5)?;
    assert_eq!(again.answers, [Answer::Accepted]);
    assert_eq!(stands(&after, "wi-1"), Some(("leased".to_string(), T + 5)));
    let leases = after.store().produced();
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].id, "wi-1::lease");
    assert!(leases[0].produced_at >= T + 5);
    Ok(())
}

/// **`LOOM-host`.** A tail with no newline is a write a kill cut short, in a
/// step that was never answered: the journal opens without it, cuts it from
/// the file, and carries on.
#[test]
fn looms_host_journal_opens_without_a_line_a_kill_cut_short() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("torn");

    let mut before = dev(file.path())?;
    before.step(&[Arrival::handed(work_item("wi-1"))], T)?;
    drop(before);
    let whole = fs::read(file.path())?;
    file.append(br#"{"Saved":[{"envelope":{"id":"wi-2","#)?;

    let mut after = dev(file.path())?;
    assert_eq!(after.store().held().len(), 1);
    assert_eq!(stands(&after, "wi-1"), Some(("leased".to_string(), T)));
    assert_eq!(fs::read(file.path())?, whole);

    // What is written next starts on a line of its own.
    after.step(&[], T + 1)?;
    drop(after);
    let last = dev(file.path())?;
    assert_eq!(stands(&last, "wi-1"), Some(("running".to_string(), T + 1)));
    Ok(())
}

/// **`LOOM-host`.** A whole line that is not one the journal wrote is
/// damage, not a crash: the journal does not open, and says which line. A
/// path that is not a file does not open either.
#[test]
fn looms_host_journal_does_not_guess_past_a_damaged_line() -> TestResult {
    let file = JournalFile::new("damaged");
    fs::write(file.path(), "{\"Produced\":[]}\nnot a line\n")?;

    let Err(error) = Journal::<WorkItem>::open(file.path()) else {
        return Err("a damaged journal opened".into());
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    assert!(Journal::<WorkItem>::open(std::env::temp_dir()).is_err());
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

/// Poll until the one work item the loom at `base` holds is `running`.
async fn running(client: &reqwest::Client, base: &str) -> Result<Envelope, Failure> {
    for _ in 0..1_000 {
        let held = poll(client, base, "work-item").await?;
        assert_eq!(held.len(), 1, "{held:?}");
        if held[0].record.get("state") == Some(&json!("running")) {
            return Ok(held[0].clone());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Reached only when the item never runs, which fails the test.
    Err("the work item never ran".into())
}

/// **`LOOM-host`** / **`LOOM-http-submit`.** A loom started with a journal,
/// stopped and started again from the same file loses nothing it answered
/// 201 for: the work item is served as it stood, with the lease it was
/// claimed under, and the same post again changes nothing. A loom that
/// starts with a record already due steps it without being asked.
#[tokio::test]
async fn looms_host_restarted_loom_loses_nothing_it_answered_201_for() -> TestResult {
    let file = JournalFile::new("restart");
    let client = reqwest::Client::new();
    let start = || {
        domains::start_at(
            "dev",
            ("127.0.0.1", 0),
            Some(file.path()),
            &[],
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
    // Stopped the moment the post is answered: the work item is claimed,
    // and the step that would start it may not have run.
    first.shutdown().await;

    let second = start().await?;
    let item = running(&client, second.base_url()).await?;
    assert_eq!(item.id, "wi-kept");
    let leases = poll(&client, second.base_url(), "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    assert_eq!(leases[0].id, "wi-kept::lease");
    let lease_expiry = leases[0].record.get("lease_expiry").and_then(Value::as_u64);
    second.shutdown().await;

    let third = start().await?;
    let again = client
        .post(format!("{}{RECORDS_PATH}", third.base_url()))
        .json(&work_item("wi-kept"))
        .send()
        .await?;
    assert_eq!(again.status().as_u16(), 201);
    assert_eq!(running(&client, third.base_url()).await?, item);
    let leases = poll(&client, third.base_url(), "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    assert_eq!(
        leases[0].record.get("lease_expiry").and_then(Value::as_u64),
        lease_expiry
    );
    Ok(())
}
