//! What is the SQLite store's alone: what it keeps is in the database, and
//! a database that fails or holds something else is said, not guessed past.
//!
//! **`STOE-host`.** What every store replies is in `store-contract.rs`.

mod support;

use std::error::Error;

use serde_json::{Value, json};
use stoe_engine::record::Entry;
use stoe_engine::{Held, Store};
use stoe_host::Served;
use stoe_worker::sql::{MAX_INTEGER, Sql, SqlValue};
use stoe_worker::store::{SCHEMA, SqlStore, SqlStoreError};

use support::Sqlite;

type TestResult = Result<(), Box<dyn Error>>;

fn held(id: &str) -> Held<Value> {
    Held::new(id, "shelved", json!({ "id": id }), 5)
}

/// Nothing is kept in memory: a store opened again over the same database
/// holds each record with its time of entry and its wake time.
#[test]
fn stoe_host_sqlite_store_opened_again_holds_what_it_held() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    before.save(held("a"), Some(700))?;
    before.save(held("b"), None)?;
    drop(before);

    let after: SqlStore<Sqlite, Value> = SqlStore::open(sql)?;

    assert_eq!(after.next_wake()?, Some(700));
    assert_eq!(after.due(700)?, [held("a")]);
    assert_eq!(after.every_held()?, [held("a"), held("b")]);
    Ok(())
}

/// A time SQLite could not give back exactly is kept as the largest it
/// can, so a record asked to wake at the end of time is due then.
#[test]
fn stoe_host_sqlite_store_keeps_a_time_past_what_sqlite_gives_back() -> TestResult {
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(Sqlite::new()?)?;
    store.save(held("a"), Some(u64::MAX))?;

    assert_eq!(store.next_wake()?, Some(MAX_INTEGER));
    assert!(store.due(MAX_INTEGER - 1)?.is_empty());
    assert_eq!(store.due(u64::MAX)?.len(), 1);
    assert_eq!(SqlValue::from(7_u64), SqlValue::Integer(7));
    assert_eq!(SqlValue::from(None), SqlValue::Null);
    assert_eq!(SqlValue::Integer(-1).as_u64(), None);
    assert_eq!(SqlValue::Null.into_text(), None);
    Ok(())
}

/// A database that fails is the store's error, in the database's words,
/// and a record whose row could not be written is held as it was.
#[test]
fn stoe_host_sqlite_store_that_cannot_write_keeps_the_record_as_it_was() -> TestResult {
    let sql = Sqlite::new()?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    store.save(held("a"), Some(700))?;
    let mut moved = held("a");
    moved.since = 900;

    // The record's own row is not written.
    sql.fail_after(0);
    let saved = store.save(moved, None);
    let read = store.next_wake();
    sql.mend();

    assert!(matches!(saved, Err(SqlStoreError::Sql(_))));
    assert_eq!(
        read.map_err(|error| error.to_string()),
        Err("sql: the disk is gone".to_string())
    );
    assert_eq!(store.due(700)?, [held("a")]);
    Ok(())
}

/// A row this store did not write is damage, and the store says so.
#[test]
fn stoe_host_sqlite_store_does_not_guess_past_a_row_it_did_not_write() -> TestResult {
    let sql = Sqlite::new()?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    sql.exec(
        "INSERT INTO records (id, wake, held) VALUES ('a', 1, 'torn')",
        Vec::new(),
    )?;
    sql.exec("INSERT INTO ids (one, last) VALUES (1, -5)", Vec::new())?;
    assert!(matches!(store.id(), Err(SqlStoreError::Json(_))));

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
fn stoe_host_sqlite_store_schema_is_made_once() -> TestResult {
    let sql = Sqlite::new()?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    store.save(held("a"), Some(9))?;

    let again: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;

    assert_eq!(again.next_wake()?, Some(9));
    let tables = sql.exec(
        "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%'",
        Vec::new(),
    )?;
    assert_eq!(tables, [[SqlValue::Integer(SCHEMA.len() as i64)]]);
    Ok(())
}

/// A store saved before the engine read no envelope is not read (R12): its
/// `records` table keeps the `producedAt` each record arrived with, which
/// nothing gives it now, so no record can be saved there.
#[test]
fn stoe_host_sqlite_store_saved_before_is_not_read() -> TestResult {
    let sql = Sqlite::new()?;
    sql.exec(
        "CREATE TABLE records (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            id TEXT NOT NULL UNIQUE,
            produced_at INTEGER NOT NULL,
            wake INTEGER,
            command INTEGER,
            held TEXT NOT NULL
        )",
        Vec::new(),
    )?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql)?;

    assert!(matches!(
        store.save(held("a"), None),
        Err(SqlStoreError::Sql(_))
    ));
    Ok(())
}

/// A store saved before `since` was kept beside the record, when a
/// record's time of entry was written as `entered_at`, is not read: its
/// rows are not what the store writes now (decision 0025, point 8; as
/// 22.24). A record saved now keeps `since` beside it in its row.
#[test]
fn stoe_host_sqlite_store_saved_before_since_is_not_read() -> TestResult {
    let sql = Sqlite::new()?;
    let store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    sql.exec(
        r#"INSERT INTO records (id, wake, held)
           VALUES ('1', 1, '{"id":"1","record":{"state":"shelved"},"entered_at":5}')"#,
        Vec::new(),
    )?;

    assert!(matches!(store.every_held(), Err(SqlStoreError::Json(_))));
    assert!(matches!(store.due(5), Err(SqlStoreError::Json(_))));

    let sql = Sqlite::new()?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    store.save(held("a"), None)?;
    let row = sql.exec("SELECT held FROM records", Vec::new())?;
    let kept: Value = match row.first().and_then(|row| row.first()) {
        Some(SqlValue::Text(json)) => serde_json::from_str(json)?,
        other => return Err(format!("no row kept: {other:?}").into()),
    };
    assert_eq!(kept["since"], 5);
    assert_eq!(kept.get("entered_at"), None);
    Ok(())
}

/// A store saved before a record's state was kept beside it, when the
/// state was a field of the record, is not read: its rows are not what the
/// store writes now (decision 0025, point 8; as 22.24). A record saved now
/// keeps `state` beside it in its row, and not in the record.
#[test]
fn stoe_host_sqlite_store_saved_before_state_is_not_read() -> TestResult {
    let sql = Sqlite::new()?;
    let store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    sql.exec(
        r#"INSERT INTO records (id, wake, held)
           VALUES ('1', 1, '{"id":"1","since":5,"record":{"state":"shelved"}}')"#,
        Vec::new(),
    )?;

    assert!(matches!(store.every_held(), Err(SqlStoreError::Json(_))));
    assert!(matches!(store.due(5), Err(SqlStoreError::Json(_))));

    let sql = Sqlite::new()?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    store.save(held("a"), None)?;
    let row = sql.exec("SELECT held FROM records", Vec::new())?;
    let kept: Value = match row.first().and_then(|row| row.first()) {
        Some(SqlValue::Text(json)) => serde_json::from_str(json)?,
        other => return Err(format!("no row kept: {other:?}").into()),
    };
    assert_eq!(kept["state"], "shelved");
    assert_eq!(kept["record"].get("state"), None);
    Ok(())
}

/// A store saved before a record's log was kept beside it is not read: its
/// rows are not what the store writes now (decisions 0024 and 0025, point
/// 8; as 22.24). A record saved now keeps its log beside it in its row, and
/// reads it back.
#[test]
fn stoe_host_sqlite_store_saved_before_log_is_not_read() -> TestResult {
    let sql = Sqlite::new()?;
    let store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    sql.exec(
        r#"INSERT INTO records (id, wake, held)
           VALUES ('1', 1, '{"id":"1","state":"shelved","since":5,"record":{}}')"#,
        Vec::new(),
    )?;

    assert!(matches!(store.every_held(), Err(SqlStoreError::Json(_))));
    assert!(matches!(store.due(5), Err(SqlStoreError::Json(_))));

    let sql = Sqlite::new()?;
    let mut store: SqlStore<Sqlite, Value> = SqlStore::open(sql.clone())?;
    let mut logged = held("a");
    logged.log.push(Entry::posted("shelved", 5));
    store.save(logged.clone(), None)?;
    let row = sql.exec("SELECT held FROM records", Vec::new())?;
    let kept: Value = match row.first().and_then(|row| row.first()) {
        Some(SqlValue::Text(json)) => serde_json::from_str(json)?,
        other => return Err(format!("no row kept: {other:?}").into()),
    };
    assert_eq!(
        kept["log"],
        json!([{ "at": 5, "to": "shelved", "reason": "Posted" }])
    );
    assert_eq!(store.held_under("b")?, None);
    assert_eq!(store.held_under("a")?, Some(logged.clone()));
    assert_eq!(store.every_held()?, [logged]);
    Ok(())
}
