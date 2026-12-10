//! The one thing the store asks of a database: run this SQL.
//!
//! A Durable Object's SQLite storage runs a statement and gives back its
//! rows, at once, with nothing to wait for. [`Sql`] is that and no more, so
//! the store over it is plain Rust: the Worker gives it the object's
//! storage, and a test gives it any SQLite.

/// A value bound to a statement, or read from a row.
///
/// The store keeps text and whole numbers and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqlValue {
    /// SQL `NULL`.
    Null,
    /// A whole number.
    Integer(i64),
    /// Text.
    Text(String),
}

impl SqlValue {
    /// The text, when the value is text.
    #[must_use]
    pub fn into_text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            Self::Null | Self::Integer(_) => None,
        }
    }

    /// The number as a time or a count, when the value is a whole number
    /// that is not negative.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Integer(number) => u64::try_from(*number).ok(),
            Self::Null | Self::Text(_) => None,
        }
    }
}

impl From<&str> for SqlValue {
    fn from(text: &str) -> Self {
        Self::Text(text.to_string())
    }
}

impl From<String> for SqlValue {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

/// The largest whole number a Durable Object's SQLite gives back exactly:
/// its numbers pass through JavaScript, which keeps 53 bits of one.
pub const MAX_INTEGER: u64 = (1 << 53) - 1;

impl From<u64> for SqlValue {
    /// A time, in Unix milliseconds, or a count. One past [`MAX_INTEGER`],
    /// which as a time is some 285,000 years off, is kept as
    /// [`MAX_INTEGER`].
    fn from(number: u64) -> Self {
        Self::Integer(i64::try_from(number.min(MAX_INTEGER)).unwrap_or(i64::MAX))
    }
}

impl From<Option<u64>> for SqlValue {
    fn from(number: Option<u64>) -> Self {
        number.map_or(Self::Null, Self::from)
    }
}

/// A SQLite database that runs one statement at a time, and keeps the
/// statements of a piece of work together or not at all.
pub trait Sql: Clone {
    /// Why a statement could not be run.
    type Error: std::error::Error;

    /// Run the one statement in `query`, with `bindings` for its `?`
    /// placeholders in order, and reply with every row it returned, each
    /// row its columns in order.
    ///
    /// # Errors
    ///
    /// When the statement could not be run.
    fn exec(&self, query: &str, bindings: Vec<SqlValue>)
    -> Result<Vec<Vec<SqlValue>>, Self::Error>;

    /// Do `work`, and keep every statement it runs together or none of
    /// them: when `work` fails, what it wrote is undone. A Durable Object
    /// does this with `transactionSync`, since its SQL runs no `BEGIN`.
    ///
    /// The inner result is what `work` replied.
    ///
    /// # Errors
    ///
    /// When the database could not keep what `work` wrote, or could not
    /// begin: nothing of it is kept.
    fn transaction<T, E>(
        &self,
        work: impl FnOnce() -> Result<T, E>,
    ) -> Result<Result<T, E>, Self::Error>;
}
