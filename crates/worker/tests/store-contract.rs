//! What the engine asks of a store, asked of every store there is.
//!
//! **`STOL-step-record`** / **`STOL-host`.** The engine's `Store` says what
//! each call returns, `Served` what `GET /records` reads, and `Keep` what a
//! host asks beside: the ID a post's key was held under, and a step with
//! its key as one write (decision 0035, point 2). The store in memory, the
//! journal in a file and the store in SQLite are held to the same words
//! here, call by call, so a stol is the same stol whichever keeps it.

mod support;

use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use stol_engine::construct::Stol;
use stol_engine::define::Weave;
use stol_engine::{Arrival, Engine, Held, MemoryStore, Outcome};
use stol_host::{Keep, Served};
use stol_server::journal::Journal;
use stol_worker::store::SqlStore;

use support::Sqlite;

type TestResult = Result<(), Box<dyn Error>>;

/// A record held under `id`, which entered `state` at `since`.
fn held(id: &str, since: u64, state: &str) -> Held<Value> {
    Held::new(id, state, json!({ "id": id }), since)
}

/// Whether `store` holds a record under `id`: whether `GET /records` serves
/// one.
fn holds<S: Served<Value>>(store: &S, id: &str) -> Result<bool, S::Error> {
    Ok(store.every_held()?.iter().any(|held| held.id() == id))
}

fn ids(held: &[Held<Value>]) -> Vec<&str> {
    held.iter().map(Held::id).collect()
}

/// An empty store holds nothing, is due nothing and wakes for nothing.
fn empty_store_holds_nothing<S: Served<Value>>(store: &S) -> Result<(), S::Error> {
    assert!(!holds(store, "a")?);
    assert!(store.commanded(1)?.is_none());
    assert!(store.due(u64::MAX)?.is_empty());
    assert_eq!(store.next_wake()?, None);
    assert!(store.every_held()?.is_empty());
    Ok(())
}

/// **`STOL-arrival`.** A record saved is held under its ID, whole; saved
/// again it takes the place of the one held, and keeps its place in
/// the order records are served.
fn saved_record_is_held_and_replaced<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    let first = held("a", 10, "shelved");
    let second = held("b", 20, "shelved");
    store.save(first.clone(), None)?;
    store.save(second.clone(), None)?;

    assert!(holds(&*store, "a")?);
    assert!(holds(&*store, "b")?);
    assert!(!holds(&*store, "c")?);
    assert_eq!(store.every_held()?, [first, second.clone()]);

    let mut moved = held("a", 10, "sent");
    moved.since = 500;
    store.save(moved.clone(), Some(700))?;

    assert!(holds(&*store, "a")?);
    assert_eq!(store.every_held()?, [moved, second]);
    Ok(())
}

/// The records due are those whose wake time has come, earliest first; a
/// record with no wake time is never due; the next wake is the earliest;
/// saving a record again changes when it is due.
fn due_is_by_wake_time<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    store.save(held("late", 1, "shelved"), Some(300))?;
    store.save(held("parked", 2, "shelved"), None)?;
    store.save(held("early", 3, "shelved"), Some(100))?;
    store.save(held("also-early", 4, "shelved"), Some(100))?;

    assert_eq!(store.next_wake()?, Some(100));
    assert!(store.due(99)?.is_empty());
    assert_eq!(ids(&store.due(100)?), ["also-early", "early"]);
    assert_eq!(ids(&store.due(300)?), ["also-early", "early", "late"]);
    assert_eq!(ids(&store.due(u64::MAX)?), ["also-early", "early", "late"]);

    store.save(held("early", 3, "sent"), None)?;
    store.save(held("also-early", 4, "sent"), Some(900))?;
    store.save(held("parked", 2, "sent"), Some(0))?;

    assert_eq!(store.next_wake()?, Some(0));
    assert_eq!(ids(&store.due(300)?), ["parked", "late"]);
    assert_eq!(ids(&store.due(900)?), ["parked", "late", "also-early"]);
    Ok(())
}

/// Every record held is served, in the order each was first saved.
fn every_record_held_is_served<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    store.save(held("p1", 100, "shelved"), None)?;
    store.save(held("l1", 150, "shelved"), None)?;
    store.save(held("p2", 200, "shelved"), Some(1))?;

    // **`STOL-http-held`.** Every record held is served.
    assert_eq!(ids(&store.every_held()?), ["p1", "l1", "p2"]);
    Ok(())
}

/// **`STOL-exit`.** Each number a store hands out is new. A record saved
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

    let mut a = held("a", 10, "ringing");
    a.command = Some(first);
    store.save(a.clone(), None)?;
    let mut b = held("b", 11, "ringing");
    b.command = Some(second);
    store.save(b.clone(), None)?;

    assert_eq!(store.commanded(first)?, Some(a.clone()));
    assert_eq!(store.commanded(second)?, Some(b.clone()));

    // `a` moves into another stay with a command: the number of the last
    // one finds nothing.
    a.since = 20;
    a.command = Some(third);
    store.save(a.clone(), None)?;
    assert!(store.commanded(first)?.is_none());
    assert_eq!(store.commanded(third)?, Some(a));

    // `b` moves into a state with none.
    b.since = 30;
    b.command = None;
    store.save(b, None)?;
    assert!(store.commanded(second)?.is_none());
    assert!(store.commanded(third + 1)?.is_none());
    Ok(())
}

/// **`STOL-exit`** / **`STOL-arrival`.** A store opened again keeps each
/// record's number, finds the record by it, and hands out no number and no
/// ID it handed out before, also one no record was saved with.
fn numbers_are_kept_across_a_reopen<S: Served<Value>>(
    before: &mut S,
    reopen: impl FnOnce(&S) -> Result<S, Box<dyn Error>>,
) -> TestResult
where
    S::Error: 'static,
{
    let kept = before.number()?;
    let unsaved = before.number()?;
    let first_id = before.id()?;
    let second_id = before.id()?;
    assert_ne!(first_id, second_id);
    let mut a = held("a", 10, "ringing");
    a.command = Some(kept);
    before.save(a.clone(), None)?;

    let mut after = reopen(before)?;

    assert_eq!(after.commanded(kept)?, Some(a));
    let next = after.number()?;
    assert!(next > unsaved, "{next} after {kept} and {unsaved}");
    let next_id = after.id()?;
    assert!(
        next_id != first_id && next_id != second_id,
        "{next_id} after {first_id} and {second_id}"
    );
    Ok(())
}

/// **`STOL-gone`.** A record let go is not held: it is due nothing, wakes
/// for nothing, its command's number finds nothing, and it is not served. The records beside it are
/// held as they were. Letting go a record that is not held changes nothing.
fn forgotten_record_is_gone<S: Served<Value>>(store: &mut S) -> Result<(), S::Error> {
    let number = store.number()?;
    let mut a = held("a", 10, "ringing");
    a.command = Some(number);
    store.save(a, Some(50))?;
    let b = held("b", 20, "shelved");
    store.save(b.clone(), Some(60))?;

    store.forget("a")?;
    store.forget("never")?;

    assert!(!holds(&*store, "a")?);
    assert!(store.commanded(number)?.is_none());
    assert_eq!(ids(&store.due(u64::MAX)?), vec!["b"]);
    assert_eq!(store.next_wake()?, Some(60));
    assert_eq!(store.every_held()?, vec![b]);
    Ok(())
}

/// **`STOL-gone`.** A store opened again keeps a record let go gone, and
/// holds the record beside it.
fn gone_is_kept_across_a_reopen<S: Served<Value>>(
    before: &mut S,
    reopen: impl FnOnce(&S) -> Result<S, Box<dyn Error>>,
) -> TestResult
where
    S::Error: 'static,
{
    let number = before.number()?;
    let mut a = held("a", 10, "ringing");
    a.command = Some(number);
    before.save(a, Some(50))?;
    before.save(held("b", 20, "shelved"), None)?;
    before.forget("a")?;

    let after = reopen(before)?;

    assert!(!holds(&after, "a")?);
    assert!(holds(&after, "b")?);
    assert!(after.commanded(number)?.is_none());
    assert!(after.due(u64::MAX)?.is_empty());
    assert_eq!(after.next_wake()?, None);
    assert_eq!(ids(&after.every_held()?), vec!["b"]);
    Ok(())
}

/// The dev stol, written here, its records kept in `store`.
fn dev<S: Keep<Value>>(store: S) -> Result<Engine<Value, S>, Box<dyn Error>> {
    let mut parts = Weave::from_json(&support::dev())?
        .parts::<Value, ()>("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://dev.test".to_string();
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    Ok(Engine::new(stol, store))
}

/// A work item, posted.
fn posted(id: &str) -> Arrival {
    Arrival::handed(json!({ "id": id }))
}

/// **`STOL-arrival`** (R16). A post's key is kept with the ID its step
/// held the record under, in the step's own write, and the same key asked
/// again gives that first ID. A step with no key keeps none, and a post
/// refused keeps no key: it may be sent again.
fn a_key_is_kept_with_its_record<S>(store: S) -> TestResult
where
    S: Keep<Value>,
    S::Error: 'static,
{
    let mut engine = dev(store)?;
    assert_eq!(engine.store().sent("k-1")?, None);

    let first = S::one_write(&mut engine, Some("k-1"), |engine| {
        engine.step(&[posted("a")], &[], 10)
    })??;
    assert_eq!(first.outcomes, [Outcome::Accepted("1".to_string())]);
    assert_eq!(engine.store().sent("k-1")?.as_deref(), Some("1"));
    assert!(holds(engine.store(), "1")?);

    let unkeyed = S::one_write(&mut engine, None, |engine| {
        engine.step(&[posted("b")], &[], 20)
    })??;
    assert_eq!(unkeyed.outcomes, [Outcome::Accepted("2".to_string())]);

    let refused = S::one_write(&mut engine, Some("k-2"), |engine| {
        engine.step(&[Arrival::sent(json!({ "id": "c" }), "nowhere")], &[], 30)
    })??;
    assert!(matches!(
        refused.outcomes.as_slice(),
        [Outcome::Refused { .. }]
    ));
    assert_eq!(engine.store().sent("k-2")?, None);

    // The first key still gives the first ID, and no other key was kept.
    assert_eq!(engine.store().sent("k-1")?.as_deref(), Some("1"));
    assert_eq!(engine.store().sent("2")?, None);
    Ok(())
}

/// **`STOL-arrival`** / decision 0035, point 2. A step that fails keeps
/// nothing it wrote, nor its post's key: the store holds what it held
/// before it, and the same post may be sent again.
fn a_step_that_fails_keeps_neither_record_nor_key<S>(store: S) -> TestResult
where
    S: Keep<Value>,
    S::Error: 'static,
{
    let mut engine = dev(store)?;
    let kept = S::one_write(&mut engine, Some("k-0"), |engine| {
        engine.step(&[posted("a")], &[], 10)
    })??;
    assert_eq!(kept.outcomes, [Outcome::Accepted("1".to_string())]);

    let failed = S::one_write(&mut engine, Some("k-1"), |engine| {
        let stepped = engine.step(&[posted("b")], &[], 20);
        assert!(stepped.is_ok(), "{stepped:?}");
        Err("the step failed")
    })?;

    assert_eq!(failed.err(), Some("the step failed"));
    assert_eq!(engine.store().sent("k-1")?, None);
    assert_eq!(ids(&engine.store().every_held()?), ["1"]);
    assert_eq!(engine.store().sent("k-0")?.as_deref(), Some("1"));
    Ok(())
}

/// Every part of the contract, each on a store of its own from `open`.
fn contract<S>(mut open: impl FnMut() -> Result<S, Box<dyn Error>>) -> TestResult
where
    S: Keep<Value>,
    S::Error: 'static,
{
    empty_store_holds_nothing(&open()?)?;
    saved_record_is_held_and_replaced(&mut open()?)?;
    due_is_by_wake_time(&mut open()?)?;
    every_record_held_is_served(&mut open()?)?;
    a_command_is_found_by_its_number(&mut open()?)?;
    forgotten_record_is_gone(&mut open()?)?;
    a_key_is_kept_with_its_record(open()?)?;
    a_step_that_fails_keeps_neither_record_nor_key(open()?)?;
    Ok(())
}

#[test]
fn stol_step_record_store_in_memory_keeps_the_contract() -> TestResult {
    contract(|| Ok(MemoryStore::<Value>::new()))
}

/// **`STOL-exit`.** The store in memory, written as JSON and read back, is
/// opened again.
#[test]
fn stol_exit_store_in_memory_keeps_numbers_across_a_reopen() -> TestResult {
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
            "stol-store-contract-{}-{}.jsonl",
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
fn stol_step_record_journal_keeps_the_contract() -> TestResult {
    let mut files = Files(Vec::new());
    contract(|| Ok(Journal::<Value>::open(files.next())?))
}

#[test]
fn stol_step_record_store_in_sqlite_keeps_the_contract() -> TestResult {
    contract(|| Ok(SqlStore::<Sqlite, Value>::open(Sqlite::new()?)?))
}

/// **`STOL-exit`.** The journal opened again over the same file.
#[test]
fn stol_exit_journal_keeps_numbers_across_a_reopen() -> TestResult {
    let mut files = Files(Vec::new());
    let path = files.next();
    let mut before = Journal::<Value>::open(&path)?;
    numbers_are_kept_across_a_reopen(&mut before, |_| Ok(Journal::open(&path)?))
}

/// **`STOL-exit`.** The SQLite store opened again over the same database.
#[test]
fn stol_exit_store_in_sqlite_keeps_numbers_across_a_reopen() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = SqlStore::<Sqlite, Value>::open(sql.clone())?;
    numbers_are_kept_across_a_reopen(&mut before, |_| Ok(SqlStore::open(sql)?))
}

/// **`STOL-gone`.** The store in memory, written as JSON and read back,
/// keeps a record let go gone.
#[test]
fn stol_gone_store_in_memory_keeps_it_gone_across_a_reopen() -> TestResult {
    gone_is_kept_across_a_reopen(&mut MemoryStore::<Value>::new(), |before| {
        Ok(serde_json::from_str(&serde_json::to_string(before)?)?)
    })
}

/// **`STOL-gone`.** The journal opened again over the same file.
#[test]
fn stol_gone_journal_keeps_it_gone_across_a_reopen() -> TestResult {
    let mut files = Files(Vec::new());
    let path = files.next();
    let mut before = Journal::<Value>::open(&path)?;
    gone_is_kept_across_a_reopen(&mut before, |_| Ok(Journal::open(&path)?))
}

/// **`STOL-gone`.** The SQLite store opened again over the same database.
#[test]
fn stol_gone_store_in_sqlite_keeps_it_gone_across_a_reopen() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = SqlStore::<Sqlite, Value>::open(sql.clone())?;
    gone_is_kept_across_a_reopen(&mut before, |_| Ok(SqlStore::open(sql)?))
}

/// **`STOL-arrival`.** A post's key is kept across a reopen: the journal
/// opened again over the same file gives the first ID.
#[test]
fn stol_arrival_journal_keeps_a_key_across_a_reopen() -> TestResult {
    let mut files = Files(Vec::new());
    let path = files.next();
    let mut before = dev(Journal::<Value>::open(&path)?)?;
    Journal::one_write(&mut before, Some("k-1"), |engine| {
        engine.step(&[posted("a")], &[], 10)
    })??;
    drop(before);

    let after = Journal::<Value>::open(&path)?;
    assert_eq!(after.sent("k-1")?.as_deref(), Some("1"));
    Ok(())
}

/// **`STOL-arrival`.** The SQLite store opened again over the same
/// database gives the first ID. A key whose row cannot be written is not
/// kept, and neither is the step it came with.
#[test]
fn stol_arrival_store_in_sqlite_keeps_a_key_with_its_step_or_neither() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = dev(SqlStore::<Sqlite, Value>::open(sql.clone())?)?;
    SqlStore::one_write(&mut before, Some("k-1"), |engine| {
        engine.step(&[posted("a")], &[], 10)
    })??;

    sql.refuse("INSERT INTO sent");
    let refused = SqlStore::one_write(&mut before, Some("k-2"), |engine| {
        engine.step(&[posted("b")], &[], 20)
    });
    assert!(refused.is_err());
    sql.mend();
    drop(before);

    let after = SqlStore::<Sqlite, Value>::open(sql)?;
    assert_eq!(after.sent("k-1")?.as_deref(), Some("1"));
    assert_eq!(after.sent("k-2")?, None);
    assert_eq!(ids(&after.every_held()?), ["1"]);
    Ok(())
}
