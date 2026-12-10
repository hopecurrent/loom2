//! What the tests stand in for a Durable Object with: a SQLite database in
//! memory behind [`Sql`], and envelopes to hand a loom.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use loom_core::Envelope;
use loom_worker::sql::{Sql, SqlValue};
use rusqlite::types::{Value as Bound, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde_json::Value;

/// The document of the definition called `name`, `dev`, `ci` or `runner`,
/// in the weave of three the examples were before decision 0019, which
/// the native host's tests keep in `crates/server/tests/woven/`: what a
/// Worker is handed as its `DEFINITION`. The Worker knows no definition by
/// name; a test hands it one as data.
#[must_use]
pub fn woven(name: &str) -> &'static str {
    match name {
        "dev" => include_str!("../../../server/tests/woven/dev.json"),
        "ci" => include_str!("../../../server/tests/woven/ci.json"),
        _ => include_str!("../../../server/tests/woven/runner.json"),
    }
}

/// Why the stand-in database did not run a statement.
#[derive(Debug)]
pub enum Refused {
    /// SQLite's own error.
    Sqlite(rusqlite::Error),
    /// The test said to fail.
    Told,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "{error}"),
            Self::Told => write!(f, "the disk is gone"),
        }
    }
}

impl std::error::Error for Refused {}

/// A SQLite database in memory: what a Durable Object's storage is to the
/// store. A clone is the same database, so a test can drop everything a
/// host holds in memory and open the database again.
#[derive(Clone)]
pub struct Sqlite {
    connection: Rc<Connection>,
    /// How many more statements run before every one fails; `None` is all.
    left: Rc<Cell<Option<usize>>>,
}

impl Sqlite {
    /// An empty database.
    pub fn new() -> rusqlite::Result<Self> {
        Ok(Self {
            connection: Rc::new(Connection::open_in_memory()?),
            left: Rc::new(Cell::new(None)),
        })
    }

    /// From now on, run `statements` more statements and fail every one
    /// after.
    pub fn fail_after(&self, statements: usize) {
        self.left.set(Some(statements));
    }

    /// Run every statement again.
    pub fn mend(&self) {
        self.left.set(None);
    }
}

impl Sql for Sqlite {
    type Error = Refused;

    fn exec(&self, query: &str, bindings: Vec<SqlValue>) -> Result<Vec<Vec<SqlValue>>, Refused> {
        match self.left.get() {
            Some(0) => return Err(Refused::Told),
            Some(left) => self.left.set(Some(left - 1)),
            None => {}
        }
        let bound = bindings.into_iter().map(|value| match value {
            SqlValue::Null => Bound::Null,
            SqlValue::Integer(number) => Bound::Integer(number),
            SqlValue::Text(text) => Bound::Text(text),
        });
        let mut statement = self.connection.prepare(query).map_err(Refused::Sqlite)?;
        let columns = statement.column_count();
        let mut rows = statement
            .query(params_from_iter(bound))
            .map_err(Refused::Sqlite)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(Refused::Sqlite)? {
            let mut cells = Vec::with_capacity(columns);
            for column in 0..columns {
                cells.push(match row.get_ref(column).map_err(Refused::Sqlite)? {
                    ValueRef::Integer(number) => SqlValue::Integer(number),
                    ValueRef::Text(text) => SqlValue::Text(String::from_utf8_lossy(text).into()),
                    ValueRef::Null | ValueRef::Real(_) | ValueRef::Blob(_) => SqlValue::Null,
                });
            }
            out.push(cells);
        }
        Ok(out)
    }
}

/// An envelope of `record_type` produced at `produced_at`.
pub fn envelope(id: &str, record_type: &str, produced_at: u64, depends_on: &[&str]) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at,
        depends_on: depends_on.iter().map(ToString::to_string).collect(),
        record: serde_json::json!({ "id": id }),
    }
}

/// The same envelope carrying `record`.
pub fn carrying(mut envelope: Envelope, record: Value) -> Envelope {
    envelope.record = record;
    envelope
}
