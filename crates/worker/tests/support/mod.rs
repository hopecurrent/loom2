//! What the tests stand in for a Durable Object with: a SQLite database in
//! memory behind [`Sql`], and posts to hand a loom.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use rusqlite::types::{Value as Bound, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde_json::Value;
use stoe_engine::define::{Definition, minutes};
use stoe_worker::http::Request;
use stoe_worker::sql::{Sql, SqlValue};

/// The document of a dev loom, written here: what a Worker is handed as
/// its `DEFINITION`. A work item is placed at the start, `queued`, and
/// leased at once; a lease that runs out, after thirty minutes, puts it
/// back in the queue. The Worker knows no definition by name; a test hands
/// it one as data.
#[must_use]
pub fn dev() -> String {
    Definition::from(
        Definition::new()
            .start("queued")
            .state("queued")
            .go("leased")
            .state("leased")
            .after(minutes(30))
            .go("queued"),
    )
    .to_json()
}

/// The document of a ci loom, written here: a candidate is queued, then
/// tested, and is admitted when its merge, type and lint checks are all
/// green, or else rejected.
#[must_use]
pub fn ci() -> String {
    let green = |check: &str| stoe_core::Expr::field(check);
    Definition::from(
        Definition::new()
            .start("queued")
            .state("queued")
            .go("testing")
            .state("testing")
            .when(
                green("merge_ok")
                    .and(green("type_ok"))
                    .and(green("lint_ok")),
            )
            .go("admitted")
            .otherwise("rejected"),
    )
    .to_json()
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
    /// A statement that holds this text fails.
    refused: Rc<RefCell<Option<String>>>,
}

impl Sqlite {
    /// An empty database.
    pub fn new() -> rusqlite::Result<Self> {
        Ok(Self {
            connection: Rc::new(Connection::open_in_memory()?),
            left: Rc::new(Cell::new(None)),
            refused: Rc::new(RefCell::new(None)),
        })
    }

    /// From now on, run `statements` more statements and fail every one
    /// after.
    pub fn fail_after(&self, statements: usize) {
        self.left.set(Some(statements));
    }

    /// From now on, fail every statement that holds `text`, and run the
    /// others.
    pub fn refuse(&self, text: &str) {
        *self.refused.borrow_mut() = Some(text.to_string());
    }

    /// Run every statement again.
    pub fn mend(&self) {
        self.left.set(None);
        *self.refused.borrow_mut() = None;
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
        if let Some(text) = self.refused.borrow().as_deref()
            && query.contains(text)
        {
            return Err(Refused::Told);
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

    /// `BEGIN`, then `COMMIT` when `work` succeeds and `ROLLBACK` when it
    /// fails: what a Durable Object's `transactionSync` does. Neither is
    /// counted as a statement run.
    fn transaction<T, E>(
        &self,
        work: impl FnOnce() -> Result<T, E>,
    ) -> Result<Result<T, E>, Refused> {
        self.connection
            .execute_batch("BEGIN")
            .map_err(Refused::Sqlite)?;
        let done = work();
        let end = if done.is_ok() { "COMMIT" } else { "ROLLBACK" };
        self.connection
            .execute_batch(end)
            .map_err(Refused::Sqlite)?;
        Ok(done)
    }
}

/// A post to a loom: the record that is its body, and the post's own ID,
/// sent as its `Idempotency-Key` (decision 0025, the standing rule).
#[derive(Debug, Clone, PartialEq)]
pub struct Post {
    /// The post's own ID.
    pub id: String,
    /// The record posted.
    pub record: Value,
}

impl Post {
    /// A post with the key `id`, of a record that is `{"id": id}`.
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            record: serde_json::json!({ "id": id }),
        }
    }

    /// The key as the header carries it: a Structured Field String.
    pub fn key(&self) -> String {
        format!("\"{}\"", self.id)
    }

    /// `POST /records` of the record, with the key.
    pub fn request(&self) -> Request {
        let mut request = Request::post("/records", self.record.to_string());
        request.idempotency_key = Some(self.key());
        request
    }
}

/// The same post carrying `record`.
pub fn carrying(mut post: Post, record: Value) -> Post {
    post.record = record;
    post
}
