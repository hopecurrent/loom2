//! `SqlStore`: a sto's store in a Durable Object's SQLite.
//!
//! The engine's [`Store`] over three tables, and a fourth the host keeps
//! beside them. Nothing is kept in memory:
//! every call reads or writes rows, so an object that is dropped and made
//! again holds what it held before, each record in its state with the time
//! it entered it and its wake time (`STOE-host`, decision 0002).
//!
//! | table | a row is | read by |
//! |---|---|---|
//! | `records` | a record held: the ID the store handed out for it, its wake time, the number of the command started for its present stay, and the record as the engine holds it, as JSON, with `state` and `since` beside it | `commanded`, `due`, `next_wake`, `GET /held`; `forget` deletes it |
//! | `numbers` | one row: the last number handed out for a command | `number` |
//! | `ids` | one row: the last ID handed out for a record, as a number | `id` |
//! | `sent` | a post the host handed to `step`: its `Idempotency-Key`, and the ID its record was held under, a record that is gone included (**`STOE-arrival`**, R16) | [`Keep::sent`]; [`Keep::one_write`] writes it |
//!
//! A store saved before the engine read no envelope has a `records` table
//! with a `produced_at` column, and no `ids`: it is not read (R12). Nor is
//! one saved before `since` was kept beside the record: its `held` holds
//! `entered_at` in its place. Nor one saved before the state was kept
//! beside the record, as `state` beside `since`.
//!
//! `records` has an index on the wake time, so a step reads the records
//! that are due and no others (decision 0013), one on the command's
//! number, so an ending finds its record by one read. Nothing produced is
//! kept (**`STOE-no-produce`**).
//!
//! A Durable Object applies what one event writes together when nothing is
//! awaited between the writes, and a step awaits nothing. So a step's
//! saves are kept together or not at all when the object stops. A
//! statement that fails does not stop the event, so every step, and a
//! post's `sent` row with it, is one transaction ([`Keep::one_write`],
//! [`Sql::transaction`]): when one of its statements fails, or the step
//! does, those before it are undone.
//!
//! A number SQLite gives back has passed through JavaScript, so a time past
//! [`MAX_INTEGER`](crate::sql::MAX_INTEGER) milliseconds is kept, in a
//! column, as that. The record itself is text and is kept whole.

use std::fmt;
use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;
use stoe_engine::{Engine, Held, Stepped, Store};
use stoe_host::Served;
use stoe_host::keep::{self, Keep};

use crate::sql::{Sql, SqlValue};

/// The tables and their indexes, one statement each. Each is made only when
/// it is not there, so opening a store that exists changes nothing.
pub const SCHEMA: [&str; 6] = [
    "CREATE TABLE IF NOT EXISTS records (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        id TEXT NOT NULL UNIQUE,
        wake INTEGER,
        command INTEGER,
        held TEXT NOT NULL
    )",
    "CREATE INDEX IF NOT EXISTS records_wake ON records (wake, id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS records_command ON records (command)",
    "CREATE TABLE IF NOT EXISTS numbers (
        one INTEGER PRIMARY KEY CHECK (one = 1),
        last INTEGER NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS ids (
        one INTEGER PRIMARY KEY CHECK (one = 1),
        last INTEGER NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS sent (
        id TEXT PRIMARY KEY,
        held TEXT NOT NULL
    )",
];

/// Why the store could not do what it was asked.
#[derive(Debug)]
pub enum SqlStoreError<E> {
    /// A statement could not be run.
    Sql(E),
    /// A row holds something this store did not write, or a record could
    /// not be written as JSON.
    Json(serde_json::Error),
}

impl<E: fmt::Display> fmt::Display for SqlStoreError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sql(error) => write!(f, "sql: {error}"),
            Self::Json(error) => write!(f, "a row is not what the store wrote: {error}"),
        }
    }
}

impl<E: std::error::Error> std::error::Error for SqlStoreError<E> {}

impl<E> From<serde_json::Error> for SqlStoreError<E> {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

/// A sto's records, kept in SQLite.
#[derive(Debug)]
pub struct SqlStore<Q, R> {
    sql: Q,
    record: PhantomData<fn() -> R>,
}

/// What a call to the store replies with.
type Stored<T, Q> = Result<T, SqlStoreError<<Q as Sql>::Error>>;

impl<Q: Sql, R> SqlStore<Q, R> {
    /// The store kept in `sql`, with its tables made if they are not there.
    ///
    /// # Errors
    ///
    /// When a table or an index could not be made.
    pub fn open(sql: Q) -> Stored<Self, Q> {
        let store = Self {
            sql,
            record: PhantomData,
        };
        for statement in SCHEMA {
            store.run(statement, Vec::new())?;
        }
        Ok(store)
    }

    /// The one row of `table`, `numbers` or `ids`, goes up by one, in the
    /// statement that reads it back.
    fn next(&self, table: &str) -> Stored<u64, Q> {
        let number = self.first_value(
            &format!(
                "INSERT INTO {table} (one, last) VALUES (1, 1)
                 ON CONFLICT (one) DO UPDATE SET last = last + 1
                 RETURNING last"
            ),
            Vec::new(),
        )?;
        number.as_ref().and_then(SqlValue::as_u64).ok_or_else(|| {
            // `last` is a whole number and never `NULL`: only a row this
            // store did not write gives back anything else.
            SqlStoreError::Json(serde::de::Error::custom(
                "the last number handed out is not a whole number",
            ))
        })
    }

    /// **`STOE-arrival`.** Keep that the host handed the post whose
    /// `Idempotency-Key` is `key` to `step`, and its record is held under
    /// `held`.
    fn keep_sent(&self, key: &str, held: &str) -> Stored<(), Q> {
        self.run(
            "INSERT INTO sent (id, held) VALUES (?, ?)",
            vec![key.into(), held.into()],
        )?;
        Ok(())
    }

    /// Run one statement and reply with its rows.
    fn run(&self, query: &str, bindings: Vec<SqlValue>) -> Stored<Vec<Vec<SqlValue>>, Q> {
        self.sql.exec(query, bindings).map_err(SqlStoreError::Sql)
    }

    /// The first column of each row a statement returned.
    fn column(&self, query: &str, bindings: Vec<SqlValue>) -> Stored<Vec<SqlValue>, Q> {
        let rows = self.run(query, bindings)?;
        Ok(rows
            .into_iter()
            .filter_map(|row| row.into_iter().next())
            .collect())
    }

    /// The first column of the first row a statement returned, when it
    /// returned one that is not `NULL`.
    fn first_value(&self, query: &str, bindings: Vec<SqlValue>) -> Stored<Option<SqlValue>, Q> {
        let value = self.column(query, bindings)?.into_iter().next();
        Ok(value.filter(|value| *value != SqlValue::Null))
    }

    /// Each row's first column, read as the JSON this store wrote.
    fn read_json_column<T: DeserializeOwned>(
        &self,
        query: &str,
        bindings: Vec<SqlValue>,
    ) -> Stored<Vec<T>, Q> {
        self.column(query, bindings)?
            .into_iter()
            .filter_map(SqlValue::into_text)
            .map(|json| serde_json::from_str(&json).map_err(SqlStoreError::Json))
            .collect()
    }
}

impl<Q, R> Store<R> for SqlStore<Q, R>
where
    Q: Sql,
    R: Serialize + DeserializeOwned,
{
    type Error = SqlStoreError<Q::Error>;

    /// The one row of `ids` goes up by one, as for [`number`](Self::number),
    /// and is written out.
    fn id(&mut self) -> Stored<String, Q> {
        Ok(self.next("ids")?.to_string())
    }

    /// The one row of `numbers` goes up by one, in the statement that
    /// reads it back.
    fn number(&mut self) -> Stored<u64, Q> {
        self.next("numbers")
    }

    fn commanded(&self, number: u64) -> Stored<Option<Held<R>>, Q> {
        let held = self.read_json_column(
            "SELECT held FROM records WHERE command = ?",
            vec![number.into()],
        )?;
        Ok(held.into_iter().next())
    }

    fn due(&self, now: u64) -> Stored<Vec<Held<R>>, Q> {
        self.read_json_column(
            "SELECT held FROM records WHERE wake IS NOT NULL AND wake <= ? ORDER BY wake, id",
            vec![now.into()],
        )
    }

    fn save(&mut self, held: Held<R>, wake: Option<u64>) -> Stored<(), Q> {
        let json = serde_json::to_string(&held)?;
        let id = held.id();
        self.run(
            "INSERT INTO records (id, wake, command, held)
             VALUES (?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET
                wake = excluded.wake,
                command = excluded.command,
                held = excluded.held",
            vec![id.into(), wake.into(), held.command.into(), json.into()],
        )?;
        Ok(())
    }

    /// The record's row goes.
    fn forget(&mut self, id: &str) -> Stored<(), Q> {
        self.run("DELETE FROM records WHERE id = ?", vec![id.into()])?;
        Ok(())
    }

    fn next_wake(&self) -> Stored<Option<u64>, Q> {
        let wake = self.first_value("SELECT MIN(wake) FROM records", Vec::new())?;
        Ok(wake.as_ref().and_then(SqlValue::as_u64))
    }
}

impl<Q, R> Served<R> for SqlStore<Q, R>
where
    Q: Sql,
    R: Serialize + DeserializeOwned,
{
    fn every_held(&self) -> Stored<Vec<Held<R>>, Q> {
        self.read_json_column("SELECT held FROM records ORDER BY seq", Vec::new())
    }

    fn held_under(&self, id: &str) -> Stored<Option<Held<R>>, Q> {
        let held =
            self.read_json_column("SELECT held FROM records WHERE id = ?", vec![id.into()])?;
        Ok(held.into_iter().next())
    }
}

/// Why a step run as one transaction was not kept: the step's own error,
/// or the store's.
enum Undone<E, S> {
    Step(E),
    Store(S),
}

impl<Q, R> Keep<R> for SqlStore<Q, R>
where
    Q: Sql,
    R: Serialize + DeserializeOwned,
{
    fn sent(&self, key: &str) -> Stored<Option<String>, Q> {
        let held = self.first_value("SELECT held FROM sent WHERE id = ?", vec![key.into()])?;
        Ok(held.and_then(SqlValue::into_text))
    }

    /// `work`, and the key's row in `sent`, in one transaction
    /// ([`Sql::transaction`]): when either fails, what was written is
    /// undone.
    fn one_write<E>(
        engine: &mut Engine<R, Self>,
        key: Option<&str>,
        work: impl FnOnce(&mut Engine<R, Self>) -> Result<Stepped, E>,
    ) -> Stored<Result<Stepped, E>, Q> {
        let sql = engine.store().sql.clone();
        let done = sql
            .transaction(|| {
                let stepped = work(engine).map_err(Undone::Step)?;
                if let Some((key, held)) = keep::kept(key, &stepped) {
                    engine.store().keep_sent(key, held).map_err(Undone::Store)?;
                }
                Ok(stepped)
            })
            .map_err(SqlStoreError::Sql)?;
        match done {
            Ok(stepped) => Ok(Ok(stepped)),
            Err(Undone::Step(error)) => Ok(Err(error)),
            Err(Undone::Store(error)) => Err(error),
        }
    }
}
