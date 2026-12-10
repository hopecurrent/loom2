//! `Journal`: what a loom held before a restart, it holds after it.
//!
//! **`LOOM-host`** / **`LOOM-step`.** The first tests step a dev loom, written
//! here, by hand over a journal, drop it, which is all a restart is to a store with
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
use loom_engine::construct::{Loom, LoomParts};
use loom_engine::define::Definition;
use loom_engine::record::Entry;
use loom_engine::{Arrival, AsItStands, Engine, Outcome, Store};
use loom_server::{
    host,
    http::{HELD_PATH, RECORDS_PATH},
    journal::Journal,
    weave::{HostConfig, Sent},
};
use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// A journal file in the system's temporary directory, removed when dropped.
struct JournalFile(PathBuf);

impl JournalFile {
    /// A path no other test uses: the process ID and the test's own `name`.
    fn new(name: &str) -> Self {
        Self::called(&format!("loom-journal-{}-{name}.jsonl", std::process::id()))
    }

    /// The file `file` in the temporary directory, which need not be a
    /// journal.
    fn called(file: &str) -> Self {
        let path = std::env::temp_dir().join(file);
        let _ = fs::remove_file(&path);
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Add raw bytes to the end, as a process killed mid-write would have.
    fn add_bytes(&self, bytes: &[u8]) -> io::Result<()> {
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

/// A dev loom: a work item is placed at the start, `queued`, and leased
/// from there; a lease that runs out, after thirty minutes, puts it back in
/// the queue.
fn leasing() -> Definition {
    Definition::new()
        .start("queued")
        .state("queued")
        .go("leased")
        .state("leased")
        .after(Duration::from_secs(30 * 60))
        .go("queued")
        .into()
}

/// The dev loom over the journal at `path`, as it is when a process starts.
fn dev(path: &Path) -> Result<Dev, Failure> {
    let mut parts: LoomParts<Value> = leasing()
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
    Some((held.state.clone(), held.since))
}

/// **`LOOM-host`.** A loom stepped over a journal and opened again holds
/// what it held: each record in its state with the time it entered it, and
/// the next wake time. The steps after the restart carry on from there, and
/// an ID handed out before it is not handed out again (`LOOM-arrival`).
#[test]
fn looms_host_journal_holds_after_a_restart_what_it_held_before() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("holds");

    let mut before = dev(file.path())?;
    let arrived = before.step(&[Arrival::handed(work_item("wi-1").record)], &[], T)?;
    assert_eq!(arrived.outcomes, [Outcome::Accepted("1".to_string())]);
    assert_eq!(stands(&before, "1"), Some(("leased".to_string(), T)));
    assert!(arrived.wake.is_some());
    drop(before);

    // Stopped with the item leased: it is leased when the loom is back.
    let mut after = dev(file.path())?;
    assert_eq!(stands(&after, "1"), Some(("leased".to_string(), T)));
    assert_eq!(after.store().next_wake()?, arrived.wake);
    // Another work item is held under an ID not handed out before.
    let next = after.step(&[Arrival::handed(work_item("wi-2").record)], &[], T + 2)?;
    assert_eq!(next.outcomes, [Outcome::Accepted("2".to_string())]);
    assert_eq!(after.store().held().len(), 2);
    assert_eq!(stands(&after, "1"), Some(("leased".to_string(), T)));

    // The lease is counted from the entry the journal kept.
    let lease_ends = arrived.wake.ok_or("a leased item has no wake time")?;
    after.step(&[], &[], lease_ends)?;
    assert_eq!(
        stands(&after, "1"),
        Some(("queued".to_string(), lease_ends))
    );
    drop(after);

    let last = dev(file.path())?;
    assert_eq!(stands(&last, "1"), Some(("queued".to_string(), lease_ends)));
    Ok(())
}

/// **`LOOM-host`.** A process killed after a record was saved as it was
/// placed, and before its move was saved, finds the record as it was
/// placed, due at once: the next step moves it, and nothing is lost.
#[test]
fn looms_host_journal_killed_before_a_move_is_saved_steps_the_record_again() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("between");

    let mut before = dev(file.path())?;
    before.step(&[Arrival::handed(work_item("wi-1").record)], &[], T)?;
    drop(before);
    // The file as the kill left it: the work item as it was placed, and no
    // line for the record the step went on to save.
    let whole = fs::read_to_string(file.path())?;
    let lines: Vec<&str> = whole.lines().collect();
    assert_eq!(lines.len(), 3, "{whole}");
    assert_eq!(lines[0], "\"Identified\"");
    assert!(lines[1].contains("Saved"), "{}", lines[1]);
    assert!(lines[2].contains("Saved"), "{}", lines[2]);
    fs::write(file.path(), format!("{}\n{}\n", lines[0], lines[1]))?;

    let mut after = dev(file.path())?;
    assert_eq!(stands(&after, "1"), Some(("queued".to_string(), T)));
    after.step(&[], &[], T + 5)?;
    assert_eq!(stands(&after, "1"), Some(("leased".to_string(), T + 5)));
    assert_eq!(after.store().held().len(), 1);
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
    before.step(&[Arrival::handed(work_item("wi-1").record)], &[], T)?;
    drop(before);
    let whole = fs::read(file.path())?;
    file.add_bytes(br#"{"Saved":[{"id":"7","#)?;

    let mut after = dev(file.path())?;
    assert_eq!(after.store().held().len(), 1);
    assert_eq!(stands(&after, "1"), Some(("leased".to_string(), T)));
    assert_eq!(fs::read(file.path())?, whole);
    // What is written next starts on a line of its own.
    after.step(&[Arrival::handed(work_item("wi-3").record)], &[], T + 1)?;
    drop(after);
    let last = dev(file.path())?;
    assert_eq!(stands(&last, "1"), Some(("leased".to_string(), T)));
    assert_eq!(stands(&last, "2"), Some(("leased".to_string(), T + 1)));
    Ok(())
}

/// **`LOOM-arrival`** / **`LOOM-host`.** A step's writes held and written
/// with the envelope its record arrived in are one line: a file cut at any
/// byte of that line holds the record and the envelope's ID, or neither,
/// and what was before it. A cut line is dropped on opening.
#[test]
fn looms_arrival_journal_cut_anywhere_holds_the_record_and_its_envelope_or_neither() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let file = JournalFile::new("one-write");

    let mut before = dev(file.path())?;
    for (n, envelope) in ["wi-0", "wi-1"].into_iter().enumerate() {
        before.store_mut().hold();
        let stepped = before.step(&[Arrival::handed(work_item(envelope).record)], &[], T)?;
        let id = (n + 1).to_string();
        assert_eq!(stepped.outcomes, [Outcome::Accepted(id.clone())]);
        before.store_mut().write_held(Some((envelope, &id)))?;
    }
    drop(before);
    let whole = fs::read(file.path())?;
    let text = String::from_utf8(whole.clone())?;
    assert_eq!(text.lines().count(), 2, "{text}");
    let last = text.lines().next().map_or(0, |line| line.len() + 1);

    for cut in last..=whole.len() {
        fs::write(file.path(), &whole[..cut])?;
        let after = dev(file.path())?;
        let both = cut == whole.len();
        let mut sent = vec![("wi-0".to_string(), "1".to_string())];
        if both {
            sent.push(("wi-1".to_string(), "2".to_string()));
        }
        assert_eq!(after.store().sent(), sent, "cut at {cut}");
        assert_eq!(after.store().held().len(), sent.len(), "cut at {cut}");
        assert_eq!(stands(&after, "1"), Some(("leased".to_string(), T)));
        assert_eq!(stands(&after, "2").is_some(), both, "cut at {cut}");
    }
    Ok(())
}

/// **`LOOM-host`.** A whole line that is not one the journal wrote is
/// damage, not a crash: the journal does not open, and says which line. A
/// path that is not a file does not open either. **`LOOM-no-produce`.** A
/// line of what a step produced is a store saved before (R12): it is not
/// read either, nor is a record saved with the envelope it arrived in.
#[test]
fn looms_host_journal_does_not_guess_past_a_damaged_line() -> TestResult {
    let file = JournalFile::new("damaged");
    fs::write(file.path(), "\"Numbered\"\nnot a line\n")?;

    let Err(error) = Journal::<Value>::open(file.path()) else {
        return Err("a damaged journal opened".into());
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    fs::write(file.path(), "\"Numbered\"\n{\"Produced\":[]}\n")?;
    let Err(error) = Journal::<Value>::open(file.path()) else {
        return Err("a journal with a produced line opened".into());
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    let enveloped = r#"{"Saved":[{"envelope":{"id":"wi-1","record":{}},"entered_at":0},null]}"#;
    fs::write(file.path(), format!("{enveloped}\n"))?;
    let Err(error) = Journal::<Value>::open(file.path()) else {
        return Err("a journal saved with envelopes opened".into());
    };
    assert!(error.to_string().starts_with("line 1: "), "{error}");
    assert!(Journal::<Value>::open(std::env::temp_dir()).is_err());
    Ok(())
}

/// **`LOOM-host`.** A journal saved before `since` was kept beside the
/// record, when a record's time of entry was written as `entered_at`, is
/// not read: it does not open, and says which line (decision 0025, point
/// 8; as 22.24). One saved with `since` opens, and holds the time.
#[test]
fn looms_host_journal_saved_before_since_is_not_read() -> TestResult {
    let file = JournalFile::new("before-since");
    let before = r#"{"Saved":[{"id":"1","record":{"state":"queued"},"entered_at":5},null]}"#;
    fs::write(file.path(), format!("\"Identified\"\n{before}\n"))?;
    let Err(error) = Journal::<Value>::open(file.path()) else {
        return Err("a journal saved before since opened".into());
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    let now = r#"{"Saved":[{"id":"1","state":"queued","since":5,"log":[],"record":{}},null]}"#;
    fs::write(file.path(), format!("\"Identified\"\n{now}\n"))?;
    let journal = Journal::<Value>::open(file.path())?;
    assert_eq!(journal.held().first().map(|held| held.since), Some(5));
    Ok(())
}

/// **`LOOM-host`.** A journal saved before a record's state was kept beside
/// it, when the state was a field of the record, is not read: it does not
/// open, and says which line (decision 0025, point 8; as 22.24). One saved
/// with `state` beside the record opens, and holds it there, a `state` in
/// the record a field like any other.
#[test]
fn looms_host_journal_saved_before_state_is_not_read() -> TestResult {
    let file = JournalFile::new("before-state");
    let before = r#"{"Saved":[{"id":"1","since":5,"record":{"state":"queued"}},null]}"#;
    fs::write(file.path(), format!("\"Identified\"\n{before}\n"))?;
    let Err(error) = Journal::<Value>::open(file.path()) else {
        return Err("a journal saved before state opened".into());
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    let now =
        r#"{"Saved":[{"id":"1","state":"queued","since":5,"log":[],"record":{"state":"x"}},null]}"#;
    fs::write(file.path(), format!("\"Identified\"\n{now}\n"))?;
    let journal = Journal::<Value>::open(file.path())?;
    let held = journal.held();
    let first = held.first().ok_or("nothing held")?;
    assert_eq!(first.state, "queued");
    assert_eq!(first.record, json!({ "state": "x" }));
    Ok(())
}

/// **`LOOM-host`.** A journal saved before a record's log was kept beside
/// it is not read: it does not open, and says which line (decisions 0024
/// and 0025, point 8; as 22.24). One saved with `log` opens, and holds each
/// entry.
#[test]
fn looms_host_journal_saved_before_log_is_not_read() -> TestResult {
    let file = JournalFile::new("before-log");
    let before = r#"{"Saved":[{"id":"1","state":"queued","since":5,"record":{}},null]}"#;
    fs::write(file.path(), format!("\"Identified\"\n{before}\n"))?;
    let Err(error) = Journal::<Value>::open(file.path()) else {
        return Err("a journal saved before log opened".into());
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().starts_with("line 2: "), "{error}");

    let entry = r#"{"at":5,"to":"queued","reason":"Posted"}"#;
    let now = format!(
        r#"{{"Saved":[{{"id":"1","state":"queued","since":5,"log":[{entry}],"record":{{}}}},null]}}"#
    );
    fs::write(file.path(), format!("\"Identified\"\n{now}\n"))?;
    let journal = Journal::<Value>::open(file.path())?;
    let held = journal.held();
    let first = held.first().ok_or("nothing held")?;
    assert_eq!(first.log, [Entry::posted("queued", 5)]);
    Ok(())
}

/// The records the loom at the address holds, as they stand: what
/// `GET /held` serves.
async fn holds(client: &reqwest::Client, base: &str) -> Result<Vec<AsItStands>, reqwest::Error> {
    client
        .get(format!("{base}{HELD_PATH}"))
        .send()
        .await?
        .json()
        .await
}

/// Poll until the one work item the loom at `base` holds is `leased`.
async fn leased(client: &reqwest::Client, base: &str) -> Result<AsItStands, Failure> {
    for _ in 0..1_000 {
        let held = holds(client, base).await?;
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
/// 201 for: the work item is served as it stood, under the ID the reply
/// gave, and the same post again changes nothing (**`LOOM-arrival`**: the
/// journal keeps the envelope's ID). A loom that starts with a record
/// already due steps it without being asked.
#[tokio::test]
async fn looms_host_restarted_loom_loses_nothing_it_replied_201_for() -> TestResult {
    let file = JournalFile::new("restart");
    let client = reqwest::Client::new();
    // The loom is named after its definition's file.
    let definition = JournalFile::called(&format!("loom-journal-{}-dev.json", std::process::id()));
    fs::write(definition.path(), leasing().to_json())?;
    let dev = definition.path().to_path_buf();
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
    let reply: Value = posted.json().await?;
    assert_eq!(reply, json!({ "id": "1" }));
    // Stopped the moment the post is replied to: the work item is claimed.
    first.shutdown().await;
    // `LOOM-arrival`: the record and its envelope's ID are one line.
    let journal = fs::read_to_string(file.path())?;
    let line = journal.lines().next().ok_or("the journal is empty")?;
    assert!(line.starts_with(r#"{"Step":["#), "{line}");
    assert!(line.contains("Saved"), "{line}");
    assert!(line.contains(r#"{"Sent":["wi-kept","1"]}"#), "{line}");

    let second = start().await?;
    let item = leased(&client, second.base_url()).await?;
    assert_eq!(item.id, "1");
    second.shutdown().await;

    let third = start().await?;
    let again = client
        .post(format!("{}{RECORDS_PATH}", third.base_url()))
        .json(&work_item("wi-kept"))
        .send()
        .await?;
    assert_eq!(again.status().as_u16(), 201);
    assert_eq!(again.json::<Value>().await?, json!({ "id": "1" }));
    assert_eq!(leased(&client, third.base_url()).await?, item);
    assert_eq!(holds(&client, third.base_url()).await?.len(), 1);
    Ok(())
}
