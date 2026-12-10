//! What a host replies: a loom's HTTP surface, decided with no HTTP in it.
//!
//! **`LOOM-http-manifest`**, **`LOOM-http-poll`**, **`LOOM-http-submit`.** A
//! host has the socket; what goes back over it is decided here, once, so a
//! loom replies to the same request the same way whatever hosts it: a process,
//! a Durable Object, a test. Nothing here reads a request or writes a
//! response. A [`Reply`] is a status and a JSON body, and the host sends it.
//!
//! - [`Reply::manifest`]: the manifest, as it is served.
//! - [`submit`]: one posted envelope, checked for shape, handed to `step`,
//!   and replied to. A host that calls `step` somewhere else uses the parts:
//!   [`shape`], [`verdict`] and [`Reply::submitted`].
//! - [`polled`] and [`Reply::polled`]: the records of one type the loom
//!   produced after a time. It reads the store through [`Served`], which
//!   asks for those records and no others. This is what a downstream polls.
//! - [`held`]: the records of one type the loom holds, each as it stands
//!   now, at [`HELD_PATH`]. A downstream does not poll them.
//! - [`notification`], [`notified`] and [`news`]: a notification, as it is
//!   sent, as it is read, and when a step is a reason to send one.
//!
//! **A notification.** A host may be told downstreams to notify. When a
//! step produced something a downstream could poll, the host sends each
//! `POST /notify` with
//! the body `{"from": "<its own endpoint>"}`. That says "I have something
//! new" and nothing more: it carries no record, and the records still
//! travel by the poll, from an address the notified host chose itself. A notified
//! host polls the upstream the notification is from now, when that address is one
//! of its upstreams; otherwise it does nothing. Either way, and whatever
//! the body, it replies with [`NOTIFIED`], so the reply says nothing of what the
//! host polls. A notification may be lost (decision 0012): the regular poll is the
//! fallback, and [`Poll`] says how often that is, or that there is none.

use std::fmt::{self, Display};
use std::time::Duration;

use loom_core::{Envelope, Exited, LoomManifest, Stateful, failure_type};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::define::read_duration;
use crate::record::{Arrival, Held, Unwritable};
use crate::step::{Engine, Outcome, StepError, Stepped};
use crate::store::{MemoryStore, Store};

/// Where a loom serves its manifest (`LOOM-http-manifest`).
pub const MANIFEST_PATH: &str = "/.well-known/loom.json";

/// Where a loom serves and accepts records (`LOOM-http-poll`,
/// `LOOM-http-submit`).
pub const RECORDS_PATH: &str = "/records";

/// Where a loom serves the records it holds, by type: `GET /held/{type}`
/// (`LOOM-http-held`).
pub const HELD_PATH: &str = "/held";

/// Where a loom is notified.
pub const NOTIFY_PATH: &str = "/notify";

/// The status every notification is replied with, with no body: the same for a
/// notification from an upstream, from anywhere else, and for one that cannot be
/// read.
pub const NOTIFIED: u16 = 204;

/// How a host is told that it polls no upstream on a timer.
const OFF: &str = "off";

/// How often a host polls its upstreams when nothing notifies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Poll {
    /// Each upstream is polled this often.
    Every(Duration),
    /// No upstream is polled on a timer: one is polled when it notifies, and
    /// a notification that is lost is not made up for.
    Off,
}

impl Poll {
    /// Read what a host is told: a length of time as a definition writes
    /// one (`"10s"`, `"1h"`), or `"off"`.
    ///
    /// # Errors
    ///
    /// What was expected, when `text` is neither.
    pub fn read(text: &str) -> Result<Self, String> {
        if text == OFF {
            return Ok(Self::Off);
        }
        read_duration(text)
            .map(Self::Every)
            .map_err(|error| format!("{error}, or {OFF:?}"))
    }
}

/// The body of a notification from the loom served at `endpoint`: who is notifying,
/// and nothing else.
#[must_use]
pub fn notification(endpoint: &str) -> Value {
    json!({ "from": endpoint })
}

/// Which of the loom's upstreams the notification with `body` is from: the one to
/// poll now. `None` when the body is not a notification, or names an address that
/// is not one of the loom's upstreams, and then nothing is to be done.
pub fn notified<R, S>(engine: &Engine<R, S>, body: &[u8]) -> Option<String>
where
    R: Stateful + Serialize + DeserializeOwned,
    S: Store<R>,
{
    let body: Value = serde_json::from_slice(body).ok()?;
    let from = body.get("from")?.as_str()?.trim().trim_end_matches('/');
    let upstreams = engine.loom().upstreams();
    upstreams.iter().find(|upstream| *upstream == from).cloned()
}

/// Whether `produced`, what a step produced, holds anything a downstream
/// could poll: that is when a host notifies. An envelope whose type is one of
/// the loom's effects is an instruction to the host and is not served, so
/// it is no reason to notify.
pub fn news<R, S>(engine: &Engine<R, S>, produced: &[Envelope]) -> bool
where
    R: Stateful + Serialize + DeserializeOwned,
    S: Store<R>,
{
    let effects = engine.loom().effects();
    produced
        .iter()
        .any(|envelope| !effects.contains(&envelope.envelope_type))
}

/// The `producedBy` of what a leaf gave as its result.
pub const LEAF_SENDER: &str = "host";

/// The key of the record a command prints that names which of its results
/// it gives. It is read and taken out: the record kept is the rest.
pub const RESULT_KEY: &str = "result";

/// How every name for a broken command ends: `<effect>-failed` is the
/// host's to make, and no command's result may be called so.
pub const FAILED_SUFFIX: &str = "-failed";

/// How a command that ran came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit<'a> {
    /// It exited with this status.
    Status(i32),
    /// It ended some other way, said in words: killed by a signal, as
    /// `signal: 9 (SIGKILL)`.
    Otherwise(&'a str),
}

/// What a command that ran to its end said, before its result is known.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// It printed one JSON object and exited with status 0. The object may
    /// name its result with [`RESULT_KEY`].
    Printed(Value),
    /// It printed nothing on stdout and exited with `status`, which picks
    /// its result by position (decision 0017, point 3). `stderr` is the end
    /// of what it printed there, for the reason when the status picks none.
    Status {
        /// The exit status.
        status: i32,
        /// The end of stderr, trimmed.
        stderr: String,
    },
}

/// What a leaf gave as its result for the effect envelope `effect`, as the arrival a
/// host hands to `step` (`LOOM-effects`): one of `results`, the results the
/// run of the effect declares (decision 0016), carrying the rest of what
/// the command printed; or `<effect>-failed` carrying the reason as
/// `failure_reason`. `None` when nothing arrives: the run declares no
/// result, so the effect is not waited for, and its command did not break.
///
/// | field | value |
/// |---|---|
/// | `id` | `<effect envelope id>::result` |
/// | `type` | the result, as [`result_of`] reads it; or `<effect>-failed` |
/// | `producedBy` | [`LEAF_SENDER`] |
/// | `producedAt` | the effect envelope's `producedAt` |
/// | `dependsOn` | the effect envelope's ID |
/// | `record` | the object printed, less [`RESULT_KEY`]; `{}` when the status picked the result. failed: `{"failure_reason": …}` |
///
/// `<effect>-failed` is made by the host only.
///
/// Every field of its identity is the effect envelope's, so whatever kind
/// of leaf gave it, and however many times, the same effect envelope gives
/// an arrival held under the same ID: the first is kept and one that comes
/// after changes nothing (`LOOM-arrival`).
#[must_use]
pub fn leaf_result(
    effect: &Envelope,
    results: &[String],
    outcome: Result<Said, String>,
) -> Option<Envelope> {
    let effect_name = &effect.envelope_type;
    let (result, record) = match outcome.and_then(|said| result_of(effect_name, results, said)) {
        Ok(Some(replied)) => replied,
        Ok(None) => return None,
        Err(reason) => (
            failure_type(effect_name),
            json!({ "failure_reason": reason }),
        ),
    };
    Some(Envelope {
        id: format!("{}::result", effect.id),
        envelope_type: result,
        schema_version: effect.schema_version,
        produced_by: LEAF_SENDER.to_string(),
        produced_at: effect.produced_at,
        depends_on: vec![effect.id.clone()],
        record,
        input: None,
    })
}

/// Which of `results`, the results the run of `effect` declares, the
/// command gave, and the record it gave with it. The one reading of a
/// command's result, for every host.
///
/// - **It printed an object naming its result** with a top-level
///   `"result": "<name>"`: that result, which must be one of `results`. The
///   record is the object less the key.
/// - **It printed an object naming none**: when its run declares one
///   result, that one, and the record is the object; when it declares
///   none, nothing arrives. A run that declares more than one needs its
///   command to say which it gives (decision 0016, point 3), so an object
///   naming none is the effect's failure.
/// - **It printed nothing**: its status picks the result, 0 the first of
///   `results`, 1 the second, and so on (decision 0017). The record is
///   `{}`.
///
/// `Ok(None)` when `results` is empty, so the effect is not waited for, and
/// the command named no result and exited with status 0: nothing arrives.
///
/// # Errors
///
/// Why what the command said is not a result, and so the effect failed:
/// its `result` is not a name, is the failure's, or is not one of
/// `results`; it names none and `results` has more than one; or its status
/// has no result at its position.
pub fn result_of(
    effect: &str,
    results: &[String],
    said: Said,
) -> Result<Option<(String, Value)>, String> {
    let declared = || {
        if results.is_empty() {
            format!("the run of {effect:?} declares no result")
        } else {
            format!("the run of {effect:?} declares {results:?}")
        }
    };
    let (status, record, stderr) = match said {
        Said::Status { status, stderr } => (status, json!({}), stderr),
        Said::Printed(mut record) => {
            let named = record
                .as_object_mut()
                .and_then(|fields| fields.remove(RESULT_KEY));
            match named {
                None if results.len() > 1 => {
                    return Err(format!(
                        "the command printed a record that does not name its result, and {} of them, so it must say which with a top-level {RESULT_KEY:?}",
                        declared()
                    ));
                }
                None => (0, record, String::new()),
                Some(Value::String(name)) if name.trim().is_empty() => {
                    return Err(format!(
                        "the command named its result {name:?}, which is no name"
                    ));
                }
                Some(Value::String(name)) if name.ends_with(FAILED_SUFFIX) => {
                    return Err(format!(
                        "the command named its result {name:?}: a name ending in {FAILED_SUFFIX:?} is the host's, for a command that broke, and no command gives it"
                    ));
                }
                Some(Value::String(name)) if results.contains(&name) => {
                    return Ok(Some((name, record)));
                }
                Some(Value::String(name)) => {
                    return Err(format!(
                        "the command named its result {name:?}, which is not one it may give: {}",
                        declared()
                    ));
                }
                Some(other) => {
                    return Err(format!(
                        "the command named its result with {other}, which is not a name"
                    ));
                }
            }
        }
    };
    if results.is_empty() && status == 0 {
        return Ok(None);
    }
    // A status below 0 or past the list names no result: that is the
    // effect's failure, below, and not a default.
    let result = usize::try_from(status)
        .ok()
        .and_then(|position| results.get(position));
    match result {
        Some(result) => Ok(Some((result.clone(), record))),
        None => Err(format!(
            "the command printed nothing and exited with status {status}, which picks no result: {}, {} of them, and status 0 picks the first: {stderr}",
            declared(),
            results.len()
        )),
    }
}

/// How much of the end of a failed command's stderr is kept as the reason,
/// in bytes.
pub const STDERR_TAIL: usize = 2_000;

/// What a command that ran to its end said (`LOOM-effects`), read the same
/// way by every host: `exit` is how it ended, `stdout` and `stderr` what it
/// printed.
///
/// - Nothing on stdout but white space, and an exit status: the status is
///   what it said, and picks its result ([`Said::Status`]).
/// - One JSON object on stdout, and status 0: the object
///   ([`Said::Printed`]).
///
/// A host runs a leaf's command where it can, a process of its own or a
/// container, and this is what both make of the result.
///
/// # Errors
///
/// Why the effect was not carried out, with the end of stderr: the command
/// printed something and ended other than with status 0; it printed
/// something other than one JSON object; or it printed nothing and ended
/// with no status, as when it was killed.
pub fn command_outcome(exit: Exit<'_>, stdout: &[u8], stderr: &[u8]) -> Result<Said, String> {
    let printed = !stdout.iter().all(u8::is_ascii_whitespace);
    match exit {
        Exit::Status(status) if !printed => {
            let stderr = stderr_tail(stderr);
            return Ok(Said::Status { status, stderr });
        }
        Exit::Status(0) => {}
        Exit::Status(status) => {
            return Err(failure_reason(&format!("exit status: {status}"), stderr));
        }
        Exit::Otherwise(ended) => return Err(failure_reason(ended, stderr)),
    }
    match serde_json::from_slice(stdout) {
        Ok(record @ Value::Object(_)) => Ok(Said::Printed(record)),
        Ok(_) => Err("the command printed JSON that is not an object".to_string()),
        Err(error) => Err(format!("the command printed no JSON record: {error}")),
    }
}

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

/// Why a command that ended as `ended` broke, with the end of its `stderr`.
fn failure_reason(ended: &str, stderr: &[u8]) -> String {
    format!("the command ended with {ended}: {}", stderr_tail(stderr))
}

/// The end of `stderr`, [`STDERR_TAIL`] bytes at most, trimmed.
fn stderr_tail(stderr: &[u8]) -> String {
    let from = stderr.len().saturating_sub(STDERR_TAIL);
    let tail = String::from_utf8_lossy(stderr.get(from..).unwrap_or_default());
    tail.trim().to_string()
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
    /// envelope, the status a poll the store could not read gets.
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
/// `GET /records/{type}?since=`, which asks for the records of one type the
/// loom produced after a time, and `GET /held/{type}`, which asks for the
/// records of one type the loom holds. A store replies to each from wherever it
/// keeps them, so a store kept in a database reads the rows asked for and no
/// others.
pub trait Served<R>: Store<R> {
    /// Each record held that arrived as `record_type` in an envelope
    /// produced after `since`, in the order each was first saved.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn held_of(&self, record_type: &str, since: u64) -> Result<Vec<Held<R>>, Self::Error>;

    /// What was produced of `record_type` after `since`, the latest
    /// envelope of each ID, in the order each ID was first appended.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn produced_of(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, Self::Error>;
}

impl<R: Clone> Served<R> for MemoryStore<R> {
    fn held_of(&self, record_type: &str, since: u64) -> Result<Vec<Held<R>>, Self::Error> {
        Ok(self
            .iter()
            .filter(|held| {
                held.envelope.envelope_type == record_type && held.envelope.produced_at > since
            })
            .cloned()
            .collect())
    }

    fn produced_of(&self, record_type: &str, since: u64) -> Result<Vec<Envelope>, Self::Error> {
        Ok(self
            .produced()
            .iter()
            .filter(|envelope| {
                envelope.envelope_type == record_type && envelope.produced_at > since
            })
            .cloned()
            .collect())
    }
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

    /// `POST /records`, as replied to: 201 and the envelope's `id` when it was
    /// taken, the same for the same envelope again; else the status the
    /// [`SubmitError`] names and a body carrying its message.
    #[must_use]
    pub fn submitted(id: &str, result: &Result<(), SubmitError>) -> Self {
        match result {
            Ok(()) => Self {
                status: 201,
                body: json!({ "id": id }),
            },
            Err(error) => Self {
                status: error.status(),
                body: json!({ "error": error.to_string() }),
            },
        }
    }

    /// `GET /records/{type}?since=` or `GET /held/{type}`, as replied to: 200 and
    /// the envelopes. A
    /// store that could not be read is a 500 with the same JSON error body a
    /// refused submit gets: the failure is this loom's, not the caller's.
    #[must_use]
    pub fn polled<E: Display>(result: Result<Vec<Envelope>, E>) -> Self {
        match result {
            Ok(envelopes) => Self {
                status: 200,
                // Envelopes are strings, numbers and JSON values, which are always written.
                body: serde_json::to_value(envelopes).unwrap_or_default(),
            },
            Err(error) => Self {
                status: 500,
                body: json!({ "error": error.to_string() }),
            },
        }
    }
}

/// Whether `envelope` has the form of one: an envelope with no `id`, no
/// `type`, or a `producedAt` of 0 never reaches the loom.
///
/// # Errors
///
/// [`SubmitError::Shape`] naming the first field that is wrong.
pub fn shape(envelope: &Envelope) -> Result<(), SubmitError> {
    let field = if envelope.id.is_empty() {
        "id"
    } else if envelope.envelope_type.is_empty() {
        "type"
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
/// is never told a record is held when it is not.
pub fn verdict<E: Display>(stepped: Result<Option<Outcome>, E>) -> Result<(), SubmitError> {
    match stepped {
        Err(error) => Err(SubmitError::Local {
            message: error.to_string(),
        }),
        Ok(Some(Outcome::Refused { reason })) => Err(SubmitError::Gate { message: reason }),
        Ok(Some(Outcome::Unreadable(_))) => Err(SubmitError::Shape {
            field: "record".to_string(),
        }),
        Ok(Some(Outcome::Accepted) | None) => Ok(()),
    }
}

/// `POST /records`: check the envelope's shape, call `step` with it at
/// `now`, and reply as the step decided (`LOOM-host`).
///
/// The envelope arrives as posted. Sent to `state`, it is placed there,
/// and refused with the gate's error when the loom has no such state
/// (`LOOM-side-channel`). Sent to none, it is placed in the state the host
/// binds posted records of its type to, or at the start. An envelope of
/// the wrong shape is not stepped. The step is given back with the reply
/// when there was one and the store kept it, for what the host does next:
/// what was produced, and when to wake.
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
    let id = envelope.id.clone();
    if let Err(error) = shape(&envelope) {
        return (Reply::submitted(&id, &Err(error)), None);
    }
    let arrival = match state {
        Some(state) => Arrival::sent(envelope, state),
        None => Arrival::handed(envelope),
    };
    let (outcome, stepped) = match engine.step(&[arrival], &[], now) {
        Ok(mut stepped) => (Ok(stepped.outcomes.pop()), Some(stepped)),
        Err(error) => (Err(error), None),
    };
    (Reply::submitted(&id, &verdict(outcome)), stepped)
}

/// The envelope a record arrived in, carrying the record as it stands now
/// (`LOOM-http-held`: computed from the domain record).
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
pub fn as_it_stands<R: Serialize>(held: &Held<R>) -> Result<Envelope, Unwritable> {
    let arrived = &held.envelope;
    let mut record = serde_json::to_value(&arrived.record).map_err(|error| Unwritable {
        record: held.id().to_string(),
        cause: error.to_string(),
    })?;
    if let Some(fields) = record.as_object_mut() {
        fields.insert(ENTERED_AT.to_string(), Value::from(held.entered_at));
    }
    Ok(Envelope {
        input: None,
        id: arrived.id.clone(),
        envelope_type: arrived.envelope_type.clone(),
        schema_version: arrived.schema_version,
        produced_by: arrived.produced_by.clone(),
        produced_at: arrived.produced_at,
        depends_on: arrived.depends_on.clone(),
        record,
    })
}

/// `GET /records/{type}?since=`: the envelopes of `record_type` the loom
/// produced strictly after `since`. This is what a downstream polls.
///
/// What the loom holds is not served here, also when it holds records of
/// the type it produces: a downstream takes what the loom produced and
/// nothing it holds ([`held`]). An envelope whose type is one of the loom's
/// effects is an instruction to its host, not a record for a loom
/// downstream: it is kept in the store, where a result to it finds its
/// record, and is not served.
///
/// # Errors
///
/// The store's error, when it could not be read.
pub fn polled<R, S>(
    engine: &Engine<R, S>,
    record_type: &str,
    since: u64,
) -> Result<Vec<Envelope>, S::Error>
where
    R: Stateful + Serialize + DeserializeOwned,
    S: Served<R>,
{
    if engine.loom().effects().iter().any(|e| e == record_type) {
        return Ok(Vec::new());
    }
    engine.store().produced_of(record_type, since)
}

/// **`LOOM-http-held`.** `GET /held/{type}`: each record the loom holds that arrived as
/// `record_type`, as it stands now ([`as_it_stands`]): with its state and
/// the time it entered that state, in the order each was first saved.
///
/// # Errors
///
/// [`StepError::Store`], the store's error, when it could not be read;
/// [`StepError::Unwritable`] when a record held cannot be written as JSON.
pub fn held<R, S>(
    engine: &Engine<R, S>,
    record_type: &str,
) -> Result<Vec<Envelope>, StepError<S::Error>>
where
    R: Stateful + Serialize + DeserializeOwned,
    S: Served<R>,
{
    let held = engine
        .store()
        .held_of(record_type, 0)
        .map_err(StepError::Store)?;
    held.iter()
        .map(|held| as_it_stands(held).map_err(StepError::Unwritable))
        .collect()
}
