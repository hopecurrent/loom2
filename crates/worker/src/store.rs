//! `SqlStore`: a loom's store in a Durable Object's SQLite.
//!
//! The engine's [`Store`] over four tables. Nothing is kept in memory:
//! every call reads or writes rows, so an object that is dropped and made
//! again holds what it held before, each record in its state with the time
//! it entered it and its wake time (`LOOM-host`, decision 0002).
//!
//! | table | a row is | read by |
//! |---|---|---|
//! | `records` | a record held: its ID, the type and `producedAt` it arrived with, its wake time, the number of the command started for its present stay, and the record as the engine holds it, as JSON | `holds`, `named`, `commanded`, `due`, `next_wake`, a poll; `forget` deletes it |
//! | `produced` | an envelope produced, the latest of its ID, as JSON, with its type and `producedAt` | a poll, and `append` for the last `producedAt` |
//! | `about` | the ID of an envelope a held record produced, or of a held record that itself names one, and the ID of the held record that naming it names | `named` |
//! | `numbers` | one row: the last number handed out for a command | `number` |
//!
//! `records` has an index on the wake time, so a step reads the records
//! that are due and no others (decision 0013), one on the command's
//! number, so an ending finds its record by one read, and both it and `produced`
//! have one on type and `producedAt`, which is what a poll asks by. A fifth
//! table, `cursors`, is the host's: how far each upstream has been polled.
//!
//! A Durable Object applies what one event writes together when nothing is
//! awaited between the writes, and a step awaits nothing. So a step's
//! appends and saves are kept together or not at all.
//!
//! A number SQLite gives back has passed through JavaScript, so a time past
//! [`MAX_INTEGER`](crate::sql::MAX_INTEGER) milliseconds is kept, in a
//! column, as that. The record and the envelope themselves are text and are
//! kept whole.

use std::fmt;
use std::marker::PhantomData;

use loom_core::Envelope;
use loom_engine::{Held, Served, Store};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::sql::{Sql, SqlValue};

/// The tables and their indexes, one statement each. Each is made only when
/// it is not there, so opening a store that exists changes nothing.
pub const SCHEMA: [&str; 10] = [
    "CREATE TABLE IF NOT EXISTS records (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        id TEXT NOT NULL UNIQUE,
        type TEXT NOT NULL,
        produced_at INTEGER NOT NULL,
        wake INTEGER,
        command INTEGER,
        held TEXT NOT NULL
    )",
    "CREATE INDEX IF NOT EXISTS records_wake ON records (wake, id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS records_command ON records (command)",
    "CREATE INDEX IF NOT EXISTS records_type ON records (type, produced_at)",
    "CREATE TABLE IF NOT EXISTS produced (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        id TEXT NOT NULL UNIQUE,
        type TEXT NOT NULL,
        produced_at INTEGER NOT NULL,
        envelope TEXT NOT NULL
    )",
    "CREATE INDEX IF NOT EXISTS produced_type ON produced (type, produced_at)",
    "CREATE INDEX IF NOT EXISTS produced_at ON produced (produced_at)",
    "CREATE TABLE IF NOT EXISTS about (
        id TEXT PRIMARY KEY,
        record TEXT NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS numbers (
        one INTEGER PRIMARY KEY CHECK (one = 1),
        last INTEGER NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS cursors (
        upstream TEXT PRIMARY KEY,
        cursor INTEGER NOT NULL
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

/// A loom's records and what it produced, kept in SQLite.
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

    /// The ID of the held record that naming `id` names: the one written
    /// down for it, else the record held under it.
    fn resolve(&self, id: &str) -> Stored<Option<String>, Q> {
        let resolved = self.first_value(
            "SELECT COALESCE(
                (SELECT record FROM about WHERE id = ?),
                (SELECT id FROM records WHERE id = ?)
            )",
            vec![id.into(), id.into()],
        )?;
        Ok(resolved.and_then(SqlValue::into_text))
    }

    /// Say that naming `id` names the record held under `record`.
    fn is_about(&self, id: &str, record: &str) -> Stored<(), Q> {
        self.run(
            "INSERT INTO about (id, record) VALUES (?, ?)
             ON CONFLICT (id) DO UPDATE SET record = excluded.record",
            vec![id.into(), record.into()],
        )?;
        Ok(())
    }

    /// How far `upstream` has been polled: the highest `producedAt` it has
    /// handed over that a step kept. An upstream never polled is at 0.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    pub fn cursor(&self, upstream: &str) -> Stored<u64, Q> {
        let cursor = self.first_value(
            "SELECT cursor FROM cursors WHERE upstream = ?",
            vec![upstream.into()],
        )?;
        Ok(cursor.as_ref().and_then(SqlValue::as_u64).unwrap_or(0))
    }

    /// Keep `cursor` as how far `upstream` has been polled.
    ///
    /// # Errors
    ///
    /// When the cursor could not be kept.
    pub fn set_cursor(&self, upstream: &str, cursor: u64) -> Stored<(), Q> {
        self.run(
            "INSERT INTO cursors (upstream, cursor) VALUES (?, ?)
             ON CONFLICT (upstream) DO UPDATE SET cursor = excluded.cursor",
            vec![upstream.into(), cursor.into()],
        )?;
        Ok(())
    }
}

impl<Q, R> SqlStore<Q, R>
where
    Q: Sql,
    R: DeserializeOwned,
{
    /// The record held under `id`.
    fn get(&self, id: &str) -> Stored<Option<Held<R>>, Q> {
        let held =
            self.read_json_column("SELECT held FROM records WHERE id = ?", vec![id.into()])?;
        Ok(held.into_iter().next())
    }
}

impl<Q, R> Store<R> for SqlStore<Q, R>
where
    Q: Sql,
    R: Serialize + DeserializeOwned,
{
    type Error = SqlStoreError<Q::Error>;

    fn holds(&self, id: &str) -> Stored<bool, Q> {
        let held = self.first_value("SELECT 1 FROM records WHERE id = ?", vec![id.into()])?;
        Ok(held.is_some())
    }

    fn named(&self, arrival: &Envelope) -> Stored<Option<Held<R>>, Q> {
        for id in &arrival.depends_on {
            if let Some(record) = self.resolve(id)? {
                // An arrival does not name itself.
                if record == arrival.id {
                    return Ok(None);
                }
                return self.get(&record);
            }
        }
        Ok(None)
    }

    /// The one row of `numbers` goes up by one, in the statement that
    /// reads it back.
    fn number(&mut self) -> Stored<u64, Q> {
        let number = self.first_value(
            "INSERT INTO numbers (one, last) VALUES (1, 1)
             ON CONFLICT (one) DO UPDATE SET last = last + 1
             RETURNING last",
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

    /// The row that says which record naming this one names is written
    /// first and the record's own row last, so a record whose row could not
    /// be written is held as it was.
    fn save(&mut self, held: Held<R>, wake: Option<u64>) -> Stored<(), Q> {
        let json = serde_json::to_string(&held)?;
        let id = held.id();
        if let Some(names) = &held.names {
            self.is_about(id, names)?;
        }
        self.run(
            "INSERT INTO records (id, type, produced_at, wake, command, held)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET
                type = excluded.type,
                produced_at = excluded.produced_at,
                wake = excluded.wake,
                command = excluded.command,
                held = excluded.held",
            vec![
                id.into(),
                held.envelope.envelope_type.as_str().into(),
                held.envelope.produced_at.into(),
                wake.into(),
                held.command.into(),
                json.into(),
            ],
        )?;
        Ok(())
    }

    /// The record's row goes, and so do the rows that say naming it, or
    /// anything it produced, names a record.
    fn forget(&mut self, id: &str) -> Stored<(), Q> {
        self.run(
            "DELETE FROM about WHERE id = ? OR record = ?",
            vec![id.into(), id.into()],
        )?;
        self.run("DELETE FROM records WHERE id = ?", vec![id.into()])?;
        Ok(())
    }

    fn append(&mut self, produced: Vec<Envelope>) -> Stored<Vec<Envelope>, Q> {
        let last = self.first_value("SELECT MAX(produced_at) FROM produced", Vec::new())?;
        let mut produced_at = last.as_ref().and_then(SqlValue::as_u64).unwrap_or(0);

        let mut appended = Vec::with_capacity(produced.len());
        for mut envelope in produced {
            produced_at = envelope.produced_at.max(produced_at.saturating_add(1));
            envelope.produced_at = produced_at;
            // Naming the envelope names the record it came from, or the one
            // that record names when the envelope carries that ID: its last
            // `dependsOn`. That is a held record's ID; one that is not is
            // followed to the record naming it names.
            if let Some(last) = envelope.depends_on.last() {
                let from = self.first_value(
                    "SELECT COALESCE(
                        (SELECT id FROM records WHERE id = ?),
                        (SELECT record FROM about WHERE id = ?)
                    )",
                    vec![last.as_str().into(), last.as_str().into()],
                )?;
                let from = from.and_then(SqlValue::into_text);
                self.is_about(&envelope.id, from.as_deref().unwrap_or(last))?;
            }
            self.run(
                "INSERT INTO produced (id, type, produced_at, envelope) VALUES (?, ?, ?, ?)
                 ON CONFLICT (id) DO UPDATE SET
                    type = excluded.type,
                    produced_at = excluded.produced_at,
                    envelope = excluded.envelope",
                vec![
                    envelope.id.as_str().into(),
                    envelope.envelope_type.as_str().into(),
                    produced_at.into(),
                    serde_json::to_string(&envelope)?.into(),
                ],
            )?;
            appended.push(envelope);
        }
        Ok(appended)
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
    fn held_of(&self, record_type: &str, since: u64) -> Stored<Vec<Held<R>>, Q> {
        self.read_json_column(
            "SELECT held FROM records WHERE type = ? AND produced_at > ? ORDER BY seq",
            vec![record_type.into(), since.into()],
        )
    }

    fn produced_of(&self, record_type: &str, since: u64) -> Stored<Vec<Envelope>, Q> {
        self.read_json_column(
            "SELECT envelope FROM produced WHERE type = ? AND produced_at > ? ORDER BY seq",
            vec![record_type.into(), since.into()],
        )
    }
}
