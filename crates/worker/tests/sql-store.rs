//! What is the SQLite store's alone: what it keeps is in the database, and
//! a database that fails or holds something else is said, not guessed past.
//!
//! **`LOOM-host`.** What every store answers is in `store-contract.rs`.

mod support;

use std::error::Error;

use loom_engine::{Held, Served, Store};
use loom_worker::sql::{MAX_INTEGER, Sql, SqlValue};
use loom_worker::store::{SCHEMA, SqlStore, SqlStoreError};
use serde_json::{Value, json};

use support::{Sqlite, envelope};

type TestResult = Result<(), Box<dyn Error>>;

fn held(id: &str) -> Held<Value> {
    Held::starting(id, json!({ "id": id, "state": "shelved" }), 5)
}

/// Nothing is kept in memory: a store opened again over the same database
/// holds each record with its time of entry and its wake time, what was
/// produced, what each envelope is about, and each upstream's cursor.
#[test]
fn looms_host_sqlite_store_opened_again_holds_what_it_held() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    before.save(held("a"), Some(700))?;
    before.save(held("b"), None)?;
    let produced = before.append(vec![envelope("a::note", "note", 1_000, &["a"])])?;
    before.set_cursor("http://dev.test", 40)?;
    before.set_cursor("http://dev.test", 50)?;
    drop(before);

    let mut after: SqlStore<Sqlite, Value> = SqlStore::open(sql)?;

    assert_eq!(after.next_wake()?, Some(700));
    assert_eq!(after.due(700)?, [held("a")]);
    assert_eq!(after.produced_of("note", 0)?, produced);
    let answer = envelope("a::answer", "answer", 2_000, &["a::note"]);
    assert_eq!(after.about(&answer)?, Some(held("a")));
    assert_eq!(after.cursor("http://dev.test")?, 50);
    assert_eq!(after.cursor("http://other.test")?, 0);
    // `producedAt` goes on up from what the database holds.
    let next = after.append(vec![envelope("b::note", "note", 10, &["b"])])?;
    assert_eq!(next[0].produced_at, 1_001);
    Ok(())
}

/// A time SQLite could not give back exactly is kept as the largest it
/// can, so a record asked to wake at the end of time is due then, and a
/// poll since then finds nothing.
#[test]
fn looms_host_sqlite_store_keeps_a_time_past_what_sqlite_gives_back() -> TestResult {
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(Sqlite::new()?)?;
    store.save(held("a"), Some(u64::MAX))?;
    store.append(vec![envelope("a::note", "note", u64::MAX, &["a"])])?;

    assert_eq!(store.next_wake()?, Some(MAX_INTEGER));
    assert!(store.due(MAX_INTEGER - 1)?.is_empty());
    assert_eq!(store.due(u64::MAX)?.len(), 1);
    // The envelope itself is kept whole.
    assert_eq!(store.produced_of("note", 0)?[0].produced_at, u64::MAX);
    assert!(store.produced_of("note", u64::MAX)?.is_empty());
    assert_eq!(SqlValue::from(7_u64), SqlValue::Integer(7));
    assert_eq!(SqlValue::from(None), SqlValue::Null);
    assert_eq!(SqlValue::Integer(-1).as_u64(), None);
    assert_eq!(SqlValue::Null.into_text(), None);
    Ok(())
}

/// A database that fails is the store's error, in the database's words,
/// and a record whose row could not be written is held as it was.
#[test]
fn looms_host_sqlite_store_that_cannot_write_keeps_the_record_as_it_was() -> TestResult {
    let sql = Sqlite::new()?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    store.save(held("a"), Some(700))?;
    let mut moved = held("a");
    moved.entered_at = 900;
    moved.placed.push(loom_engine::Delivery::of(&envelope(
        "a::result",
        "result",
        800,
        &["a"],
    )));

    // What is about the record is written; the record's own row is not.
    sql.fail_after(1);
    let saved = store.save(moved, None);
    let appended = store.append(vec![envelope("a::note", "note", 1_000, &["a"])]);
    let read = store.next_wake();
    sql.mend();

    assert!(matches!(saved, Err(SqlStoreError::Sql(_))));
    assert!(matches!(appended, Err(SqlStoreError::Sql(_))));
    assert_eq!(
        read.map_err(|error| error.to_string()),
        Err("sql: the disk is gone".to_string())
    );
    assert_eq!(store.due(700)?, [held("a")]);
    assert!(store.produced_of("note", 0)?.is_empty());
    Ok(())
}

/// A row this store did not write is damage, and the store says so.
#[test]
fn looms_host_sqlite_store_does_not_guess_past_a_row_it_did_not_write() -> TestResult {
    let sql = Sqlite::new()?;
    let store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    sql.exec(
        "INSERT INTO records (id, type, produced_at, wake, held) VALUES ('a', 't', 1, 1, 'torn')",
        Vec::new(),
    )?;

    let due = store.due(5);

    assert!(matches!(due, Err(SqlStoreError::Json(_))));
    let said = due.err().map(|error| error.to_string()).unwrap_or_default();
    assert!(
        said.starts_with("a row is not what the store wrote: "),
        "{said}"
    );
    // A statement SQLite itself refuses is the stand-in's error too.
    let refused = sql.exec("SELECT nothing FROM nowhere", Vec::new());
    assert!(refused.is_err_and(|error| error.to_string().contains("nowhere")));
    Ok(())
}

/// Opening a store makes its tables only when they are not there.
#[test]
fn looms_host_sqlite_store_schema_is_made_once() -> TestResult {
    let sql = Sqlite::new()?;
    let store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    store.set_cursor("http://dev.test", 9)?;

    let again: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;

    assert_eq!(again.cursor("http://dev.test")?, 9);
    let tables = sql.exec(
        "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%'",
        Vec::new(),
    )?;
    assert_eq!(tables, [[SqlValue::Integer(SCHEMA.len() as i64)]]);
    Ok(())
}
