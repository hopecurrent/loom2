//! What a host replies: a loom's HTTP surface, decided with no HTTP in it.
//!
//! **`LOOM-http-manifest`**, **`LOOM-http-held`**, **`LOOM-http-submit`.** A
//! host has the socket; what goes back over it is decided here, once, so a
//! loom replies to the same request the same way whatever hosts it: a process,
//! a Durable Object, a test. Nothing here reads a request or writes a
//! response. A [`Reply`] is a status and a JSON body, and the host sends it.
//!
//! - [`Reply::manifest`]: the manifest, as it is served.
//! - [`submit`]: one posted envelope, checked for shape, handed to `step`,
//!   and replied to. A host that calls `step` somewhere else uses the parts:
//!   [`shape`], [`verdict`] and [`Reply::submitted`].
//! - [`held`] and [`Reply::held`]: every record the loom holds, each as it
//!   stands now, at [`HELD_PATH`]. It reads the store through [`Served`].
//!
//! **`LOOM-no-produce`.** Nothing produced is served: a loom serves no
//! `GET /records/{type}`.

use std::fmt::{self, Display};
use std::time::Duration;

use loom_core::{Envelope, Exited, LoomManifest, Stateful};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::record::{Arrival, Held, Unwritable};
use crate::step::{Engine, Outcome, StepError, Stepped};
use crate::store::{MemoryStore, Store};

/// Where a loom serves its manifest (`LOOM-http-manifest`).
pub const MANIFEST_PATH: &str = "/.well-known/loom.json";

/// Where a loom accepts records (`LOOM-http-submit`).
pub const RECORDS_PATH: &str = "/records";

/// Where a loom serves every record it holds: `GET /held`
/// (`LOOM-http-held`).
pub const HELD_PATH: &str = "/held";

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

/// **`LOOM-exit`.** How a state's command ended, as a way out reads it: the
/// one reading of an exit, for both hosts. `exit` is how it came to its end,
/// or `None` for a command that could not be started or was still running
/// at its time limit.
///
/// Status 0 is [`Exited::Passed`]. Any other status, a kill, no start and no
/// end in time are [`Exited::Failed`]: a crash or a timeout is a non-zero
/// exit like any other, and there is no other idea of a broken command
/// (decision 0018, point 8).
#[must_use]
pub fn exited(exit: Option<Exit<'_>>) -> Exited {
    match exit {
        Some(Exit::Status(0)) => Exited::Passed,
        Some(Exit::Status(_) | Exit::Otherwise(_)) | None => Exited::Failed,
    }
}

/// Why a command that was still running when its `limit` passed has
/// failed.
#[must_use]
pub fn command_out_of_time(limit: Duration) -> String {
    format!(
        "the command ran out of time: it was still running after its limit of {}, and was killed",
        crate::define::write_duration(limit)
    )
}

/// Why a command that could not be started has failed.
#[must_use]
pub fn command_not_started(reason: &str) -> String {
    format!("the command could not be started: {reason}")
}

/// The name a served record's time of entry goes by.
pub const ENTERED_AT: &str = "entered_at";

/// The reason a submit was refused (`LOOM-http-submit`).
///
/// `Gate` is the loom's reply about the record's substance; `Shape` is its
/// reply about the envelope's form; `Local` is the loom's own failure, not
/// the sender's. The three are exhaustive so that a new variant breaks
/// [`SubmitError::status`] at compile time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitError {
    /// The loom's gate refused the envelope.
    Gate {
        /// Why the gate refused it.
        message: String,
    },
    /// The envelope is malformed.
    Shape {
        /// The malformed field.
        field: String,
    },
    /// The store could not keep the envelope; nothing is held for it.
    Local {
        /// What the store said.
        message: String,
    },
}

impl SubmitError {
    /// The HTTP status this refusal is replied with: 400 for a shape
    /// error, 422 for a gate error, 500 for a store that could not keep the
    /// envelope, the status a read of `/held` the store could not make gets.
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
            Self::Shape { field } => write!(f, "invalid {field}"),
            Self::Gate { message } | Self::Local { message } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for SubmitError {}

/// A store a host can serve a loom's records from.
///
/// The engine's [`Store`] returns what a step asks. A host also replies to
/// `GET /held`, which asks for every record the loom holds. A store replies
/// from wherever it keeps them.
pub trait Served<R>: Store<R> {
    /// Every record held, in the order each was first saved.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn every_held(&self) -> Result<Vec<Held<R>>, Self::Error>;
}

impl<R: Clone> Served<R> for MemoryStore<R> {
    fn every_held(&self) -> Result<Vec<Held<R>>, Self::Error> {
        Ok(self.iter().cloned().collect())
    }
}

/// **`LOOM-http-held`.** A held record as `GET /held` shows it: the ID the
/// store handed out for it, and the record as it stands now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsItStands {
    /// The ID the record is held under.
    pub id: String,
    /// The record as it stands, with the time it entered its state as
    /// [`ENTERED_AT`].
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
    /// `GET /.well-known/loom.json`: the manifest, 200.
    #[must_use]
    pub fn manifest(manifest: &LoomManifest) -> Self {
        Self {
            status: 200,
            // A manifest is strings and lists of them, which are always written.
            body: serde_json::to_value(manifest).unwrap_or_default(),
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

    /// `GET /held`, as replied to: 200 and the records as they stand. A
    /// store that could not be read is a 500 with the same JSON error body a
    /// refused submit gets: the failure is this loom's, not the caller's.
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
}

/// Whether `envelope` has the form of one: an envelope with no `id`, or a
/// `producedAt` of 0, never reaches the loom. Its `type` may be empty: the
/// engine does not read it (R13).
///
/// # Errors
///
/// [`SubmitError::Shape`] naming the first field that is wrong.
pub fn shape(envelope: &Envelope) -> Result<(), SubmitError> {
    let field = if envelope.id.is_empty() {
        "id"
    } else if envelope.produced_at == 0 {
        "producedAt"
    } else {
        return Ok(());
    };
    Err(SubmitError::Shape {
        field: field.to_string(),
    })
}

/// What a sender is told of the step that took its envelope: `stepped` is
/// the step's outcome to that one arrival, or the step's error.
///
/// # Errors
///
/// A record this loom cannot read is a shape error, and nothing is held for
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
            field: "record".to_string(),
        }),
        Ok(Some(Outcome::Accepted(id))) => Ok(id),
        Ok(None) => Err(SubmitError::Local {
            message: "the step gave no outcome for the record".to_string(),
        }),
    }
}

/// `POST /records`: check the envelope's shape, call `step` with it at
/// `now`, and reply as the step decided (`LOOM-host`).
///
/// The envelope arrives as posted. Sent to `state`, it is placed there,
/// and refused with the gate's error when the loom has no such state
/// (`LOOM-side-channel`). Sent to none, it is placed at the start. An
/// envelope of
/// the wrong shape is not stepped. The step is given back with the reply
/// when there was one and the store kept it, for what the host does next:
/// the commands it started, and when to wake.
pub fn submit<R, S>(
    engine: &mut Engine<R, S>,
    envelope: Envelope,
    state: Option<&str>,
    now: u64,
) -> (Reply, Option<Stepped>)
where
    R: Stateful + Serialize + DeserializeOwned,
    S: Store<R>,
{
    if let Err(error) = shape(&envelope) {
        return (Reply::submitted(&Err(error)), None);
    }
    let arrival = match state {
        Some(state) => Arrival::sent(envelope.record, state),
        None => Arrival::handed(envelope.record),
    };
    let (outcome, stepped) = match engine.step(&[arrival], &[], now) {
        Ok(mut stepped) => (Ok(stepped.outcomes.pop()), Some(stepped)),
        Err(error) => (Err(error), None),
    };
    (Reply::submitted(&verdict(outcome)), stepped)
}

/// A held record as it stands now, under the ID the store handed out for
/// it (`LOOM-http-held`: computed from the domain record).
///
/// The served record also says when it entered the state it is in, as
/// [`ENTERED_AT`] in Unix milliseconds, so a person reading it can see how
/// long it has waited. That is the store's to know, not a field of the
/// record: it is added here, where the record is shown, and a record sent
/// back with it is read without it.
///
/// # Errors
///
/// [`Unwritable`] when the record cannot be written as JSON: it is not
/// served as `null`.
pub fn as_it_stands<R: Serialize>(held: &Held<R>) -> Result<AsItStands, Unwritable> {
    let mut record = serde_json::to_value(held.record()).map_err(|error| Unwritable {
        record: held.id().to_string(),
        cause: error.to_string(),
    })?;
    if let Some(fields) = record.as_object_mut() {
        fields.insert(ENTERED_AT.to_string(), Value::from(held.entered_at));
    }
    Ok(AsItStands {
        id: held.id().to_string(),
        record,
    })
}

/// **`LOOM-http-held`.** `GET /held`: every record the loom holds, as it
/// stands now ([`as_it_stands`]): with the ID the store handed out,
/// its state and the time it entered that state, in the order each was
/// first saved.
///
/// # Errors
///
/// [`StepError::Store`], the store's error, when it could not be read;
/// [`StepError::Unwritable`] when a record held cannot be written as JSON.
pub fn held<R, S>(engine: &Engine<R, S>) -> Result<Vec<AsItStands>, StepError<S::Error>>
where
    R: Stateful + Serialize + DeserializeOwned,
    S: Served<R>,
{
    let held = engine.store().every_held().map_err(StepError::Store)?;
    held.iter()
        .map(|held| as_it_stands(held).map_err(StepError::Unwritable))
        .collect()
}
