//! What the engine asks of a store, asked of every store there is.
//!
//! **`LOOM-step-record`** / **`LOOM-host`.** The engine's `Store` says what
//! each call returns, and `Served` what a poll reads. The store in memory,
//! the journal in a file and the store in SQLite are held to the same words
//! here, call by call, so a loom is the same loom whichever keeps it.

mod support;

use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use loom_core::Envelope;
use loom_engine::{Held, MemoryStore, Served};
use loom_server::journal::Journal;
use loom_worker::store::SqlStore;
use serde_json::{Value, json};

use support::{Sqlite, envelope};

type TestResult = Result<(), Box<dyn Error>>;

/// A record held under `id`, which arrived as `record_type` at
/// `produced_at`, in `state`.
fn held(id: &str, record_type: &str, produced_at: u64, state: &str) -> Held<Value> {
    let mut arrived = envelope(id, record_type, produced_at, &[]);
    arrived.record = json!({ "id": id, "state": state });
    Held {
        envelope: arrived,
        entered_at: produced_at,
        names: None,
        ran: Vec::new(),
        command: None,
    }
}

fn ids(held: &[Held<Value>]) -> Vec<&str> {
    held.iter().map(Held::id).collect()
}

fn state(held: Option<Held<Value>>) -> Option<String> {
    held.and_then(|held| held.record().get("state")?.as_str().map(str::to_string))
}

/// An empty store holds nothing, is due nothing and wakes for nothing.
fn empty_store_holds_nothing<S: Served<Value>>(store: &S) -> Result<(), S::Error> {
    assert!(!store.holds("a")?);
    assert!(store.named(&envelope("a", "parcel", 1, &["b"]))?.is_none());
    assert!(store.commanded(1)?.is_none());
    assert!(store.due(u64::MAX)?.is_empty());
    assert_eq!(store.next_wake()?, None);
    assert!(store.held_of("parcel", 0)?.is_empty());
    assert!(store.produced_of("note", 0)?.is_empty());
    Ok(())
}

/// **`LOOM-arrival`.** A record saved is held under its ID, whole, the
/// effect envelopes that began its stay included (`LOOM-result-input`);
/// saved again it takes the place of the one held, and keeps its place in
/// the order records are served. An arrival that names it reads it as it
/// was last saved.
fn saved_record_is_held_and_replaced<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    let first = held("a", "parcel", 10, "shelved");
    store.save(first.clone(), None)?;
    store.save(held("b", "parcel", 20, "shelved"), None)?;

    assert!(store.holds("a")?);
    assert!(store.holds("b")?);
    assert!(!store.holds("c")?);
    let naming_a = envelope("reply", "receipt", 99, &["a"]);
    assert_eq!(store.named(&naming_a)?, Some(first));

    // What the stay was begun with is kept with the record, so a result is
    // still shown to the stay that ran its effect after the store is read
    // again (`LOOM-result-input`).
    let mut moved = held("a", "parcel", 10, "sent");
    moved.entered_at = 500;
    moved.ran = vec!["a::post::10".to_string()];
    store.save(moved.clone(), Some(700))?;

    assert!(store.holds("a")?);
    assert_eq!(store.named(&naming_a)?, Some(moved));
    assert_eq!(ids(&store.held_of("parcel", 0)?), ["a", "b"]);
    Ok(())
}

/// The records due are those whose wake time has come, earliest first; a
/// record with no wake time is never due; the next wake is the earliest;
/// saving a record again changes when it is due.
fn due_is_by_wake_time<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    store.save(held("late", "parcel", 1, "shelved"), Some(300))?;
    store.save(held("parked", "parcel", 2, "shelved"), None)?;
    store.save(held("early", "parcel", 3, "shelved"), Some(100))?;
    store.save(held("also-early", "parcel", 4, "shelved"), Some(100))?;

    assert_eq!(store.next_wake()?, Some(100));
    assert!(store.due(99)?.is_empty());
    assert_eq!(ids(&store.due(100)?), ["also-early", "early"]);
    assert_eq!(ids(&store.due(300)?), ["also-early", "early", "late"]);
    assert_eq!(ids(&store.due(u64::MAX)?), ["also-early", "early", "late"]);

    store.save(held("early", "parcel", 3, "sent"), None)?;
    store.save(held("also-early", "parcel", 4, "sent"), Some(900))?;
    store.save(held("parked", "parcel", 2, "sent"), Some(0))?;

    assert_eq!(store.next_wake()?, Some(0));
    assert_eq!(ids(&store.due(300)?), ["parked", "late"]);
    assert_eq!(ids(&store.due(900)?), ["parked", "late", "also-early"]);
    Ok(())
}

/// **`LOOM-input`.** An arrival names the first of its `dependsOn` that is
/// a held record or an envelope one produced. A held record that itself
/// names one is a reply: naming it, or what it produced, names the record
/// the reply was to; naming an effect's envelope a reply produced, which
/// carries only the reply's ID, names the reply, which ran the effect.
/// Each is one read by key. An arrival does not name
/// itself, and an envelope that was produced is not thereby held.
fn names_follow_what_was_produced_and_what_a_reply_names<S: Served<Value>>(
    store: &mut S,
) -> Result<(), S::Error> {
    store.save(held("item", "work-item", 10, "leased"), None)?;
    store.save(held("other", "work-item", 11, "queued"), None)?;
    store.append(vec![envelope("item::lease", "lease", 20, &["item"])])?;
    // A reply: a record of its own, which names the item.
    let mut reply = held("item::result", "work-result", 30, "returned");
    reply.names = Some("item".to_string());
    // What it produces is appended before it is saved, as a step does.
    store.append(vec![envelope(
        "item::result::candidate",
        "candidate",
        40,
        &["item::result", "item"],
    )])?;
    store.save(reply, None)?;
    // An effect the reply ran.
    store.append(vec![envelope(
        "item::result::check",
        "check",
        45,
        &["item::result"],
    )])?;
    // What was produced from what was produced still names the record.
    store.append(vec![envelope(
        "item::result::candidate::note",
        "note",
        50,
        &["item::result::candidate"],
    )])?;

    let named = |store: &S, depends_on: &[&str]| {
        store
            .named(&envelope("arriving", "admission", 60, depends_on))
            .map(|held| held.map(|held| held.id().to_string()))
    };
    assert_eq!(named(store, &["item"])?.as_deref(), Some("item"));
    assert_eq!(named(store, &["item::lease"])?.as_deref(), Some("item"));
    assert_eq!(named(store, &["item::result"])?.as_deref(), Some("item"));
    assert_eq!(
        named(store, &["item::result::check"])?.as_deref(),
        Some("item::result")
    );
    assert_eq!(
        named(store, &["item::result::candidate"])?.as_deref(),
        Some("item")
    );
    assert_eq!(
        named(store, &["item::result::candidate::note"])?.as_deref(),
        Some("item")
    );
    assert_eq!(
        named(store, &["nobody", "other"])?.as_deref(),
        Some("other")
    );
    assert_eq!(named(store, &["nobody"])?, None);
    assert_eq!(named(store, &[])?, None);
    // An arrival does not name itself.
    let own = store.named(&envelope("other", "work-item", 60, &["other"]))?;
    assert_eq!(own, None);
    // What is held is what was saved, not what was produced.
    assert!(store.holds("item")?);
    assert!(store.holds("item::result")?);
    assert!(!store.holds("item::lease")?);
    assert!(!store.holds("item::result::candidate")?);
    Ok(())
}

/// What a record produces is appended before the record is saved: once it
/// is, an arrival that depends on what it produced names it.
fn produced_before_its_record_is_saved<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    store.append(vec![envelope("new::lease", "lease", 10, &["new"])])?;
    let result = envelope("new::done", "worked", 20, &["new::lease"]);

    assert!(store.named(&result)?.is_none());

    store.save(held("new", "work-item", 5, "leased"), None)?;

    assert_eq!(state(store.named(&result)?).as_deref(), Some("leased"));
    Ok(())
}

/// `producedAt` only goes up across everything appended; an envelope with
/// the ID of one appended before takes its place; the result is the
/// envelopes as they were appended.
fn append_stamps_and_replaces<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    let stamps = |envelopes: &[Envelope]| -> Vec<(String, u64)> {
        envelopes
            .iter()
            .map(|envelope| (envelope.id.clone(), envelope.produced_at))
            .collect()
    };
    let stamped = |id: &str, at: u64| (id.to_string(), at);

    let first = store.append(vec![
        envelope("a", "note", 1_000, &[]),
        envelope("b", "note", 1_000, &[]),
        envelope("c", "note", 500, &[]),
    ])?;
    assert_eq!(
        stamps(&first),
        [
            stamped("a", 1_000),
            stamped("b", 1_001),
            stamped("c", 1_002)
        ]
    );

    let second = store.append(vec![
        envelope("d", "note", 5_000, &[]),
        carrying_state(envelope("b", "note", 10, &[]), "again"),
    ])?;
    assert_eq!(stamps(&second), [stamped("d", 5_000), stamped("b", 5_001)]);

    let kept = store.produced_of("note", 0)?;
    assert_eq!(
        stamps(&kept),
        [
            stamped("a", 1_000),
            stamped("b", 5_001),
            stamped("c", 1_002),
            stamped("d", 5_000)
        ]
    );
    let again = kept.iter().find(|envelope| envelope.id == "b");
    assert_eq!(
        again.and_then(|envelope| envelope.record.get("state")),
        Some(&json!("again"))
    );
    assert!(store.append(Vec::new())?.is_empty());
    Ok(())
}

fn carrying_state(envelope: Envelope, state: &str) -> Envelope {
    support::carrying(envelope, json!({ "state": state }))
}

/// A poll reads the records of one type produced strictly after a time:
/// held records by the type and time they arrived with, and what was
/// produced by its own.
fn served_by_type_and_since<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    store.save(held("p1", "parcel", 100, "shelved"), None)?;
    store.save(held("l1", "letter", 150, "shelved"), None)?;
    store.save(held("p2", "parcel", 200, "shelved"), Some(1))?;
    store.append(vec![
        envelope("n1", "note", 100, &["p1"]),
        envelope("r1", "receipt", 150, &["p1"]),
        envelope("n2", "note", 200, &["p2"]),
    ])?;

    assert_eq!(ids(&store.held_of("parcel", 0)?), ["p1", "p2"]);
    assert_eq!(ids(&store.held_of("parcel", 100)?), ["p2"]);
    assert!(store.held_of("parcel", 200)?.is_empty());
    assert_eq!(ids(&store.held_of("letter", 0)?), ["l1"]);
    assert!(store.held_of("note", 0)?.is_empty());

    let produced = |store: &S, record_type: &str, since: u64| {
        store.produced_of(record_type, since).map(|envelopes| {
            envelopes
                .into_iter()
                .map(|envelope| envelope.id)
                .collect::<Vec<String>>()
        })
    };
    assert_eq!(produced(store, "note", 0)?, ["n1", "n2"]);
    assert_eq!(produced(store, "note", 100)?, ["n2"]);
    assert!(produced(store, "note", 200)?.is_empty());
    assert_eq!(produced(store, "receipt", 0)?, ["r1"]);
    assert!(produced(store, "parcel", 0)?.is_empty());
    Ok(())
}

/// **`LOOM-exit`.** Each number a store hands out is new. A record saved
/// with a number is found by it, as it was last saved; saved again with
/// another, or with none, it is found by that one only. A number no record
/// holds finds nothing.
fn a_command_is_found_by_its_number<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    let first = store.number()?;
    let second = store.number()?;
    let third = store.number()?;
    assert!(
        first < second && second < third,
        "{first}, {second}, {third}"
    );
    assert!(store.commanded(first)?.is_none());

    let mut a = held("a", "parcel", 10, "ringing");
    a.command = Some(first);
    store.save(a.clone(), None)?;
    let mut b = held("b", "parcel", 11, "ringing");
    b.command = Some(second);
    store.save(b.clone(), None)?;

    assert_eq!(store.commanded(first)?, Some(a.clone()));
    assert_eq!(store.commanded(second)?, Some(b.clone()));

    // `a` moves into another stay with a command: the number of the last
    // one finds nothing.
    a.entered_at = 20;
    a.command = Some(third);
    store.save(a.clone(), None)?;
    assert!(store.commanded(first)?.is_none());
    assert_eq!(store.commanded(third)?, Some(a));

    // `b` moves into a state with none.
    b.entered_at = 30;
    b.command = None;
    store.save(b, None)?;
    assert!(store.commanded(second)?.is_none());
    assert!(store.commanded(third + 1)?.is_none());
    Ok(())
}

/// **`LOOM-exit`.** A store opened again keeps each record's number, finds
/// the record by it, and hands out none it handed out before, also one no
/// record was saved with.
fn numbers_are_kept_across_a_reopen<S: Served<Value>>(
    before: &mut S,
    reopen: impl FnOnce(&S) -> Result<S, Box<dyn Error>>,
) -> TestResult
where
    S::Error: 'static,
{
    let kept = before.number()?;
    let unsaved = before.number()?;
    let mut a = held("a", "parcel", 10, "ringing");
    a.command = Some(kept);
    before.save(a.clone(), None)?;

    let mut after = reopen(before)?;

    assert_eq!(after.commanded(kept)?, Some(a));
    let next = after.number()?;
    assert!(next > unsaved, "{next} after {kept} and {unsaved}");
    Ok(())
}

/// **`LOOM-gone`.** A record let go is not held: it is due nothing, wakes
/// for nothing, its command's number finds nothing, naming it or what it
/// produced names nothing, and it is not served. The records beside it are
/// held as they were. Letting go a record that is not held changes nothing.
fn forgotten_record_is_gone<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    let number = store.number()?;
    let mut a = held("a", "parcel", 10, "ringing");
    a.command = Some(number);
    store.save(a, Some(50))?;
    let b = held("b", "parcel", 20, "shelved");
    store.save(b.clone(), Some(60))?;
    store.append(vec![envelope("a::note", "note", 30, &["a"])])?;

    store.forget("a")?;
    store.forget("never")?;

    assert!(!store.holds("a")?);
    assert!(store.commanded(number)?.is_none());
    assert!(
        store
            .named(&envelope("r1", "receipt", 99, &["a"]))?
            .is_none()
    );
    assert!(
        store
            .named(&envelope("r2", "receipt", 99, &["a::note"]))?
            .is_none()
    );
    assert_eq!(ids(&store.due(u64::MAX)?), vec!["b"]);
    assert_eq!(store.next_wake()?, Some(60));
    assert_eq!(ids(&store.held_of("parcel", 0)?), vec!["b"]);
    assert_eq!(
        store.named(&envelope("r3", "receipt", 99, &["b"]))?,
        Some(b)
    );
    Ok(())
}

/// **`LOOM-gone`.** A store opened again keeps a record let go gone, and
/// holds the record beside it.
fn gone_is_kept_across_a_reopen<S: Served<Value>>(
    before: &mut S,
    reopen: impl FnOnce(&S) -> Result<S, Box<dyn Error>>,
) -> TestResult
where
    S::Error: 'static,
{
    let number = before.number()?;
    let mut a = held("a", "parcel", 10, "ringing");
    a.command = Some(number);
    before.save(a, Some(50))?;
    before.save(held("b", "parcel", 20, "shelved"), None)?;
    before.forget("a")?;

    let after = reopen(before)?;

    assert!(!after.holds("a")?);
    assert!(after.holds("b")?);
    assert!(after.commanded(number)?.is_none());
    assert!(after.due(u64::MAX)?.is_empty());
    assert_eq!(after.next_wake()?, None);
    assert_eq!(ids(&after.held_of("parcel", 0)?), vec!["b"]);
    Ok(())
}

/// Every part of the contract, each on a store of its own from `open`.
fn contract<S>(mut open: impl FnMut() -> Result<S, Box<dyn Error>>) -> TestResult
where
    S: Served<Value>,
    S::Error: 'static,
{
    empty_store_holds_nothing(&open()?)?;
    saved_record_is_held_and_replaced(&mut open()?)?;
    due_is_by_wake_time(&mut open()?)?;
    names_follow_what_was_produced_and_what_a_reply_names(&mut open()?)?;
    produced_before_its_record_is_saved(&mut open()?)?;
    append_stamps_and_replaces(&mut open()?)?;
    served_by_type_and_since(&mut open()?)?;
    a_command_is_found_by_its_number(&mut open()?)?;
    forgotten_record_is_gone(&mut open()?)?;
    Ok(())
}

#[test]
fn looms_step_record_store_in_memory_keeps_the_contract() -> TestResult {
    contract(|| Ok(MemoryStore::<Value>::new()))
}

/// **`LOOM-exit`.** The store in memory, written as JSON and read back, is
/// opened again.
#[test]
fn looms_exit_store_in_memory_keeps_numbers_across_a_reopen() -> TestResult {
    numbers_are_kept_across_a_reopen(&mut MemoryStore::<Value>::new(), |before| {
        Ok(serde_json::from_str(&serde_json::to_string(before)?)?)
    })
}

/// Journal files named so far in this process. Tests run on threads of one
/// process, so each file takes a number no other test's file has.
static NAMED: AtomicUsize = AtomicUsize::new(0);

/// Journal files in the system's temporary directory, removed when dropped.
struct Files(Vec<PathBuf>);

impl Files {
    fn next(&mut self) -> PathBuf {
        let name = format!(
            "loom-store-contract-{}-{}.jsonl",
            std::process::id(),
            NAMED.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        self.0.push(path.clone());
        path
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[test]
fn looms_step_record_journal_keeps_the_contract() -> TestResult {
    let mut files = Files(Vec::new());
    contract(|| Ok(Journal::<Value>::open(files.next())?))
}

#[test]
fn looms_step_record_store_in_sqlite_keeps_the_contract() -> TestResult {
    contract(|| Ok(SqlStore::<Sqlite, Value>::open(Sqlite::new()?)?))
}

/// **`LOOM-exit`.** The journal opened again over the same file.
#[test]
fn looms_exit_journal_keeps_numbers_across_a_reopen() -> TestResult {
    let mut files = Files(Vec::new());
    let path = files.next();
    let mut before = Journal::<Value>::open(&path)?;
    numbers_are_kept_across_a_reopen(&mut before, |_| Ok(Journal::open(&path)?))
}

/// **`LOOM-exit`.** The SQLite store opened again over the same database.
#[test]
fn looms_exit_store_in_sqlite_keeps_numbers_across_a_reopen() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = SqlStore::<Sqlite, Value>::open(sql.clone())?;
    numbers_are_kept_across_a_reopen(&mut before, |_| Ok(SqlStore::open(sql)?))
}

/// **`LOOM-gone`.** The store in memory, written as JSON and read back,
/// keeps a record let go gone.
#[test]
fn looms_gone_store_in_memory_keeps_it_gone_across_a_reopen() -> TestResult {
    gone_is_kept_across_a_reopen(&mut MemoryStore::<Value>::new(), |before| {
        Ok(serde_json::from_str(&serde_json::to_string(before)?)?)
    })
}

/// **`LOOM-gone`.** The journal opened again over the same file.
#[test]
fn looms_gone_journal_keeps_it_gone_across_a_reopen() -> TestResult {
    let mut files = Files(Vec::new());
    let path = files.next();
    let mut before = Journal::<Value>::open(&path)?;
    gone_is_kept_across_a_reopen(&mut before, |_| Ok(Journal::open(&path)?))
}

/// **`LOOM-gone`.** The SQLite store opened again over the same database.
#[test]
fn looms_gone_store_in_sqlite_keeps_it_gone_across_a_reopen() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = SqlStore::<Sqlite, Value>::open(sql.clone())?;
    gone_is_kept_across_a_reopen(&mut before, |_| Ok(SqlStore::open(sql)?))
}
