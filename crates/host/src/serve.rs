//! What a host replies: a stol's HTTP surface, decided with no HTTP in it.
//!
//! **`STOL-http-manifest`**, **`STOL-http-held`**, **`STOL-http-submit`.** A
//! host has the socket; what goes back over it is decided here, once, so a
//! stol replies to the same request the same way whatever hosts it: a process,
//! a Durable Object, a test. Nothing here reads a request or writes a
//! response. A [`Reply`] is a status and a JSON body, and the host sends it.
//!
//! - [`Reply::manifest`]: the manifest, as it is served.
//! - One post is read: its body is the record ([`posted`]), and its
//!   `Idempotency-Key` ([`idempotency_key`]) is the post's own ID. The
//!   record is handed to `step` by the host, which drops a post whose key
//!   it handed before (`STOL-arrival`), and replied to ([`verdict`],
//!   [`Reply::submitted`]).
//! - [`held`] and [`Reply::held`]: every record the stol holds, or those
//!   in one state, each as it stands now, at `GET` of [`RECORDS_PATH`]
//!   (decision 0044). It reads the store through [`Served`].
//! - [`record`] and [`Reply::record`]: one record with its log, at
//!   `GET /records/{id}` ([`WithLog`]). It reads the store through
//!   [`Served::held_under`]. A patch is replied to with the same.
//! - [`patch`]: the body of a `PATCH /records/{id}`, read as a patch.
//! - [`Response::weave`](crate::request::Response::weave): the weave the
//!   stol runs, at [`WEAVE_PATH`].
//! - [`Reply::health`]: that the stol is running, and what it is, at
//!   [`HEALTH_PATH`].
//!
//! **`STOL-no-produce`.** Nothing produced is served: a stol serves no
//! `GET /records/{type}`.

use std::fmt::{self, Display};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use stol_core::{Exited, StolManifest};

use stol_engine::record::{Entry, Held, Unwritable};
use stol_engine::step::{Engine, Outcome, Reason, StepError};
use stol_engine::store::{MemoryStore, Store};

/// Where a stol serves its manifest (`STOL-http-manifest`).
pub const MANIFEST_PATH: &str = "/.well-known/stol.json";

/// Where a stol accepts records (`STOL-http-submit`) and serves every
/// record it holds (`STOL-http-held`); a record held is at this and its ID.
pub const RECORDS_PATH: &str = "/records";

/// The request header that is a post's own ID (`STOL-arrival`): the IETF
/// httpapi weave "The Idempotency-Key HTTP Header Field" (decision 0025,
/// the standing rule).
pub const IDEMPOTENCY_KEY: &str = "Idempotency-Key";

/// Where a stol serves the weave it runs, as it was handed it: `GET
/// /weave` (decision 0044).
pub const WEAVE_PATH: &str = "/weave";

/// Where a stol says it is running and what it is: `GET /health`, served
/// with or without the token (decision 0025). The threading's
/// `OPEN_PATH`, in `stol-host`, is read from here.
pub const HEALTH_PATH: &str = "/health";

/// The media type the health reply is sent as, from the IETF weave
/// "Health Check Response Format for HTTP APIs".
pub const HEALTH_TYPE: &str = "application/health+json";

/// The weavecode version a stol says in its health reply: the one its
/// reader reads (decision 0039, point 17).
pub use stol_engine::define::WEAVECODE_VERSION;

/// The build of this stol: the crate's version and, when the build was
/// told one in `GITHUB_SHA` or `WORKERS_CI_COMMIT_SHA`, its git commit, as
/// semver build metadata: `0.1.0+1a2b3c4d5e6f`.
#[must_use]
pub fn release_id() -> String {
    let commit = option_env!("GITHUB_SHA").or(option_env!("WORKERS_CI_COMMIT_SHA"));
    release_of(env!("CARGO_PKG_VERSION"), commit)
}

/// The release of `version` built from `commit`: the commit's first twelve
/// characters after a `+`, or the version alone with no commit.
#[must_use]
pub fn release_of(version: &str, commit: Option<&str>) -> String {
    match commit.map(str::trim).filter(|commit| !commit.is_empty()) {
        Some(commit) => format!("{version}+{}", commit.get(..12).unwrap_or(commit)),
        None => version.to_string(),
    }
}

/// What a stol says of the weave it runs: its name, and the SHA-256 of
/// the weave's bytes as the host was handed them, in lower-case hex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaveId {
    /// The stol's name, as its manifest says it.
    pub name: String,
    /// The SHA-256 of the weave's bytes; none when the host was handed no
    /// bytes, only a stol's parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

impl WeaveId {
    /// The weave called `name` whose bytes are `bytes`.
    #[must_use]
    pub fn of(name: impl Into<String>, bytes: &[u8]) -> Self {
        Self {
            name: name.into(),
            sha256: Some(sha256(bytes)),
        }
    }
}

/// The SHA-256 of `bytes`, in lower-case hex.
#[must_use]
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// How a command that ran came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit<'a> {
    /// It exited with this status.
    Status(i32),
    /// It ended some other way, said in words: killed by a signal, as
    /// `signal: 9 (SIGKILL)`.
    Otherwise(&'a str),
}

/// How much of the end of a command's stderr a host says, in bytes.
pub const STDERR_TAIL: usize = 2_000;

/// **`STOL-exit`.** How a state's command ended, as a way out reads it: the
/// one reading of an exit, for both hosts. `exit` is how it came to its end,
/// or `None` for a command that could not be started or was still running
/// at its time limit.
///
/// Status 0 is [`Exited::Completed`]. Any other status, a kill, no start and no
/// end in time are [`Exited::Failed`]: a crash or a timeout is a non-zero
/// exit like any other, and there is no other idea of a broken command
/// (decision 0018, point 8).
#[must_use]
pub fn exited(exit: Option<Exit<'_>>) -> Exited {
    match exit {
        Some(Exit::Status(0)) => Exited::Completed,
        Some(Exit::Status(_) | Exit::Otherwise(_)) | None => Exited::Failed,
    }
}

/// Why a command that was still running when its `limit` passed has
/// failed.
#[must_use]
pub fn command_out_of_time(limit: Duration) -> String {
    format!(
        "the command ran out of time: it was still running after its limit of {}, and was killed",
        stol_engine::define::write_duration(limit)
    )
}

/// Why a command that could not be started has failed.
#[must_use]
pub fn command_not_started(reason: &str) -> String {
    format!("the command could not be started: {reason}")
}

/// The reason a submit was refused (`STOL-http-submit`).
///
/// `Gate` is the stol's reply about the record's substance; `Shape` is its
/// reply about the post's form; `Local` is the stol's own failure, not
/// the sender's. The three are exhaustive so that a new variant breaks
/// [`SubmitError::status`] at compile time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitError {
    /// The stol's gate refused the record.
    Gate {
        /// Why the gate refused it.
        message: String,
    },
    /// The post is malformed: its body, its record or its key.
    Shape {
        /// What is wrong with it, in words.
        message: String,
    },
    /// The store could not keep the record; nothing is held for it.
    Local {
        /// What the store said.
        message: String,
    },
}

impl SubmitError {
    /// The HTTP status this refusal is replied with: 400 for a shape
    /// error, 422 for a gate error, 500 for a store that could not keep the
    /// record, the status a read of `/records` the store could not make gets.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::Shape { .. } => 400,
            Self::Gate { .. } => 422,
            Self::Local { .. } => 500,
        }
    }
}

impl Display for SubmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape { message } | Self::Gate { message } | Self::Local { message } => {
                write!(f, "{message}")
            }
        }
    }
}

impl std::error::Error for SubmitError {}

/// A store a host can serve a stol's records from.
///
/// The engine's [`Store`] returns what a step asks. A host also replies to
/// `GET /records`, which asks for every record the stol holds. A store replies
/// from wherever it keeps them.
pub trait Served<R>: Store<R> {
    /// Every record held, in the order each was first saved.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn every_held(&self) -> Result<Vec<Held<R>>, Self::Error>;

    /// The record held under `id`, with its log, when one is: what
    /// `GET /records/{id}` serves. Found among [`Served::every_held`]
    /// unless the store has a quicker way.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn held_under(&self, id: &str) -> Result<Option<Held<R>>, Self::Error> {
        Ok(self.every_held()?.into_iter().find(|held| held.id() == id))
    }
}

impl<R: Clone> Served<R> for MemoryStore<R> {
    fn every_held(&self) -> Result<Vec<Held<R>>, Self::Error> {
        Ok(self.iter().cloned().collect())
    }

    fn held_under(&self, id: &str) -> Result<Option<Held<R>>, Self::Error> {
        Ok(self.get(id).cloned())
    }
}

/// One record with its log, as `GET /records/{id}` shows it (decision
/// 0025, points 7 and 8): `{"id", "state", "since", "log", "record"}`. The
/// stol's own facts of the record sit beside it, and the record is as it
/// stands now, with no `state` written into it. `GET /records` serves no log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WithLog {
    /// The ID the record is held under.
    pub id: String,
    /// The state the record is in.
    pub state: String,
    /// Since when the record has been in that state, written as
    /// [`AsItStands::since`] is.
    pub since: String,
    /// Every move the record made, in order, being placed the first.
    pub log: Vec<LogEntry>,
    /// The record as it stands.
    pub record: Value,
}

/// One entry of a record's log as it is served: an
/// [`Entry`] with its time written as
/// [`AsItStands::since`] is, a field that does not apply left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// The time of the step that made the move.
    pub at: String,
    /// The state the record left; none for being placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The state the record entered.
    pub to: String,
    /// Why.
    pub reason: Reason,
    /// The command line of the state left, when the move came after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The command's exit status, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// The kept end of the command's stderr.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    /// Whether more was written on the stderr than was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

impl From<&Entry> for LogEntry {
    fn from(entry: &Entry) -> Self {
        Self {
            at: rfc3339(entry.at),
            from: entry.from.clone(),
            to: entry.to.clone(),
            reason: entry.reason,
            command: entry.command.clone(),
            exit: entry.exit,
            stderr: entry.stderr.clone(),
            cut: entry.cut,
        }
    }
}

/// `held` with its log, as `GET /records/{id}` serves it ([`WithLog`]).
///
/// # Errors
///
/// [`Unwritable`] when the record cannot be written as JSON: it is not
/// served as `null`.
pub fn with_log<R: Serialize>(held: &Held<R>) -> Result<WithLog, Unwritable> {
    let record = serde_json::to_value(held.record()).map_err(|error| Unwritable {
        record: held.id().to_string(),
        cause: error.to_string(),
    })?;
    Ok(WithLog {
        id: held.id().to_string(),
        state: held.state.clone(),
        since: rfc3339(held.since),
        log: held.log.iter().map(LogEntry::from).collect(),
        record,
    })
}

/// `GET /records/{id}`: the record held under `id`, with its log
/// ([`with_log`]); `None` when no record is held under it.
///
/// # Errors
///
/// [`StepError::Store`], the store's error, when it could not be read;
/// [`StepError::Unwritable`] when the record cannot be written as JSON.
pub fn record<R, S>(engine: &Engine<R, S>, id: &str) -> Result<Option<WithLog>, StepError<S::Error>>
where
    R: Serialize + DeserializeOwned,
    S: Served<R>,
{
    let Some(held) = engine.store().held_under(id).map_err(StepError::Store)? else {
        return Ok(None);
    };
    with_log(&held).map(Some).map_err(StepError::Unwritable)
}

/// **`STOL-http-held`.** A held record as `GET /records` shows it:
/// `{"id", "state", "since", "record"}`. The stol's own facts of the
/// record sit beside it, and the record is as it stands now (decision 0025,
/// point 8): it has a `state` field only when its sender wrote one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsItStands {
    /// The ID the record is held under.
    pub id: String,
    /// The state the record is in.
    pub state: String,
    /// Since when the record has been in the state it is in, written as RFC
    /// 3339 in UTC to the millisecond, as `2026-12-10T09:30:00.000Z`.
    pub since: String,
    /// The record as it stands.
    pub record: Value,
}

/// What a host sends back: a status and a JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// The body, sent as `application/json`.
    pub body: Value,
}

impl Reply {
    /// `GET /.well-known/stol.json`: the manifest, 200.
    #[must_use]
    pub fn manifest(manifest: &StolManifest) -> Self {
        Self {
            status: 200,
            // A manifest is strings and lists of them, which are always written.
            body: serde_json::to_value(manifest).unwrap_or_default(),
        }
    }

    /// `GET /health`: 200, and that the stol is running and what it is, in
    /// the health check response format, sent as [`HEALTH_TYPE`]:
    /// `status` `pass`, `releaseId` the build ([`release_id`]), `version`
    /// the weavecode version, and `weave`.
    #[must_use]
    pub fn health(weave: &WeaveId) -> Self {
        Self {
            status: 200,
            body: json!({
                "status": "pass",
                "releaseId": release_id(),
                "version": WEAVECODE_VERSION,
                "weave": weave,
            }),
        }
    }

    /// `POST /records`, as replied to: 201 and the `id` the store handed
    /// out for the record when it was taken; else the status the
    /// [`SubmitError`] names and a body carrying its message.
    #[must_use]
    pub fn submitted(result: &Result<String, SubmitError>) -> Self {
        match result {
            Ok(id) => Self {
                status: 201,
                body: json!({ "id": id }),
            },
            Err(error) => Self {
                status: error.status(),
                body: json!({ "error": error.to_string() }),
            },
        }
    }

    /// `GET /records`, as replied to: 200 and the records as they stand. A
    /// store that could not be read is a 500 with the same JSON error body a
    /// refused submit gets: the failure is this stol's, not the caller's.
    #[must_use]
    pub fn held<E: Display>(result: Result<Vec<AsItStands>, E>) -> Self {
        match result {
            Ok(held) => Self {
                status: 200,
                // An ID and a JSON value, which are always written.
                body: serde_json::to_value(held).unwrap_or_default(),
            },
            Err(error) => Self {
                status: 500,
                body: json!({ "error": error.to_string() }),
            },
        }
    }

    /// A request refused with `status` for `why`, said as a refused submit
    /// is: a JSON error body.
    #[must_use]
    pub fn refused(status: u16, why: &str) -> Self {
        Self {
            status,
            body: json!({ "error": why }),
        }
    }

    /// `GET /records/{id}`, as replied to: 200 and the record with its log;
    /// 404 with a JSON error body when no record is held under `id`; 500 as
    /// [`Reply::held`] when the store could not be read.
    #[must_use]
    pub fn record<E: Display>(id: &str, result: Result<Option<WithLog>, E>) -> Self {
        match result {
            Ok(Some(record)) => Self {
                status: 200,
                // Strings, numbers and a JSON value, which are always written.
                body: serde_json::to_value(record).unwrap_or_default(),
            },
            Ok(None) => Self {
                status: 404,
                body: json!({ "error": format!("no record is held under {id:?}") }),
            },
            Err(error) => Self {
                status: 500,
                body: json!({ "error": error.to_string() }),
            },
        }
    }
}

/// The record a `POST /records` carries: its body, which is the record
/// itself (decision 0025, the standing rule).
///
/// # Errors
///
/// [`SubmitError::Shape`], in words, when the body is not a JSON object.
pub fn posted(body: Value) -> Result<Value, SubmitError> {
    match body {
        Value::Object(_) => Ok(body),
        other => Err(not_an_object("record", &other)),
    }
}

/// **`STOL-patch`.** The patch a `PATCH /records/{id}` carries: its body,
/// a JSON object laid over the record as a JSON Merge Patch (RFC 7396).
///
/// # Errors
///
/// [`SubmitError::Shape`], in words, when the body is not a JSON object:
/// a merge patch that is none would replace the whole record with what is
/// not a record.
pub fn patch(body: Value) -> Result<Map<String, Value>, SubmitError> {
    match body {
        Value::Object(fields) => Ok(fields),
        other => Err(not_an_object("patch", &other)),
    }
}

/// Why `body`, which is not a JSON object, is not a `what`.
fn not_an_object(what: &str, body: &Value) -> SubmitError {
    let kind = match body {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        // An object is not refused: no caller hands one in.
        Value::Array(_) | Value::Object(_) => "an array",
    };
    SubmitError::Shape {
        message: format!("the body is the {what}, and a {what} is a JSON object, not {kind}"),
    }
}

/// The post's own ID, read from its `Idempotency-Key` header, when it has
/// one (`STOL-arrival`). With no header, every post is new.
///
/// The weave makes the header an Item Structured Field whose value is a
/// String (RFC 9651, section 3.3.3): in double quotes, printable ASCII,
/// with `\"` and `\\` the only escapes. The key is what the quotes hold,
/// and two keys are the same key when they match exactly.
///
/// # Errors
///
/// [`SubmitError::Shape`], in words, when the header is not a String.
pub fn idempotency_key(header: Option<&str>) -> Result<Option<String>, SubmitError> {
    let Some(header) = header else {
        return Ok(None);
    };
    sf_string(header.trim_matches(' '))
        .map(Some)
        .ok_or_else(|| SubmitError::Shape {
            message: format!(
                "{IDEMPOTENCY_KEY} is a string in double quotes, as {IDEMPOTENCY_KEY}: \"8e03978e\", not {header}"
            ),
        })
}

/// What a Structured Field String holds, or `None` when `value` is not
/// one.
fn sf_string(value: &str) -> Option<String> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut key = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(escaped @ ('"' | '\\')) => key.push(escaped),
                _ => return None,
            },
            '"' => return None,
            ' '..='~' => key.push(c),
            _ => return None,
        }
    }
    Some(key)
}

/// What a sender is told of the step that took its record: `stepped` is
/// the step's outcome to that one arrival, or the step's error.
///
/// # Errors
///
/// A record this stol cannot read is a shape error, and nothing is held for
/// it. The gate's error is a gate error. A step that failed is
/// [`SubmitError::Local`] carrying the step's error as it reads: a store
/// that could not write starts `record store:` ([`StepError`]). A sender
/// is never told a record is held when it is not. A record held is told
/// the ID the store handed out for it.
pub fn verdict<E: Display>(stepped: Result<Option<Outcome>, E>) -> Result<String, SubmitError> {
    match stepped {
        Err(error) => Err(SubmitError::Local {
            message: error.to_string(),
        }),
        Ok(Some(Outcome::Refused { reason })) => Err(SubmitError::Gate { message: reason }),
        Ok(Some(Outcome::Unreadable(_))) => Err(SubmitError::Shape {
            message: "invalid record".to_string(),
        }),
        Ok(Some(Outcome::Accepted(id))) => Ok(id),
        Ok(None) => Err(SubmitError::Local {
            message: "the step gave no outcome for the record".to_string(),
        }),
    }
}

/// A held record as it stands now, under the ID the store handed out for
/// it, with since when it has been in its state (`STOL-http-held`:
/// computed from the domain record).
///
/// `since` is the store's to know, not a field of the record: it is
/// served beside the record, so a person reading it can see how long it has
/// waited. So is the state it is in. The record is served as it is held.
///
/// # Errors
///
/// [`Unwritable`] when the record cannot be written as JSON: it is not
/// served as `null`.
pub fn as_it_stands<R: Serialize>(held: &Held<R>) -> Result<AsItStands, Unwritable> {
    let record = serde_json::to_value(held.record()).map_err(|error| Unwritable {
        record: held.id().to_string(),
        cause: error.to_string(),
    })?;
    Ok(AsItStands {
        id: held.id().to_string(),
        state: held.state.clone(),
        since: rfc3339(held.since),
        record,
    })
}

/// The latest time [`rfc3339`] writes: 9999-12-31T23:59:59.999Z, in Unix
/// milliseconds. RFC 3339 has four digits for a year.
const LAST_WRITTEN: u64 = 253_402_300_799_999;

/// `millis`, a time in Unix milliseconds, written as RFC 3339 in UTC to
/// the millisecond, as `2026-12-10T09:30:00.000Z`: the form JavaScript's
/// `Date.toISOString` writes. A time past the year 9999, which no clock
/// gives, is written as [`LAST_WRITTEN`].
fn rfc3339(millis: u64) -> String {
    const DAY: u64 = 86_400_000;
    let millis = millis.min(LAST_WRITTEN);
    let (days, of_day) = (millis / DAY, millis % DAY);
    // Days to a civil date, after Howard Hinnant's `civil_from_days`, for
    // days on or after 1970-01-01: eras of 400 years from 0000-03-01.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    let (hour, minute) = (of_day / 3_600_000, of_day / 60_000 % 60);
    let (second, milli) = (of_day / 1_000 % 60, of_day % 1_000);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z")
}

/// **`STOL-http-held`.** `GET /records`: every record the stol holds, as it
/// stands now ([`as_it_stands`]): with the ID the store handed out and
/// since when it has been in its state, in the order each was first saved.
/// With a `state`, only the records in that state: whether the stol has
/// such a state is the host's to ask first.
///
/// # Errors
///
/// [`StepError::Store`], the store's error, when it could not be read;
/// [`StepError::Unwritable`] when a record held cannot be written as JSON.
pub fn held<R, S>(
    engine: &Engine<R, S>,
    state: Option<&str>,
) -> Result<Vec<AsItStands>, StepError<S::Error>>
where
    R: Serialize + DeserializeOwned,
    S: Served<R>,
{
    let held = engine.store().every_held().map_err(StepError::Store)?;
    held.iter()
        .filter(|held| state.is_none_or(|state| held.state == state))
        .map(|held| as_it_stands(held).map_err(StepError::Unwritable))
        .collect()
}
