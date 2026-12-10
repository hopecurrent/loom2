//! One record, stepped: the strictly pure function under `step`.
//!
//! **`LOOM-step-record`.** [`step_record`] depends only on the record, the
//! time it entered its state, and the time now.
//! It reads no store, no clock and no other record, so it can be called by
//! hand with nothing else in reach.
//!
//! **`LOOM-entry`.** An arriving record is a record of its own (decision
//! 0014): [`place`] makes it one, in its entry state, held under the ID of
//! the envelope it arrived in. The state its sender wrote is not read.
//! Nothing of an arriving record is ever written onto another.
//!
//! **`LOOM-ladder`.** A record takes the first way out of its state that is
//! open, and at most one.
//!
//! Nothing is performed here, and nothing is produced
//! (**`LOOM-no-produce`**).

use std::fmt;

use loom_core::{Envelope, Exited, Stateful, Times, Transition, WayOut, way_out, way_out_after};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::construct::{Command, Line, Timeout, Verb};
use crate::failure::FailureKind;

/// The `schemaVersion` of the envelope of a record a loom starts with.
const SCHEMA_VERSION: u32 = 1;

/// Something that arrived for a loom: an envelope, and the state it is sent
/// to.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    /// The envelope that arrived.
    pub envelope: Envelope,
    /// **`LOOM-side-channel`.** The state its sender named, when it named
    /// one: the record is placed there, and is refused when the loom has no
    /// such state. `None` places it at the start (**`LOOM-start`**). What
    /// the envelope says of its sender, and its type, are not read.
    pub state: Option<String>,
}

impl Arrival {
    /// An envelope posted to the loom, naming no state.
    #[must_use]
    pub fn handed(envelope: Envelope) -> Self {
        Self {
            envelope,
            state: None,
        }
    }

    /// An envelope posted to the loom, sent to `state`
    /// (`LOOM-side-channel`).
    #[must_use]
    pub fn sent(envelope: Envelope, state: impl Into<String>) -> Self {
        Self {
            envelope,
            state: Some(state.into()),
        }
    }
}

/// A record as a loom holds it: its identity and data, which are the
/// envelope it arrived in, the state it is in, which the record carries,
/// and when it entered that state (decision 0014, point 1).
///
/// The time of entry is not a field of the record, so no record type
/// declares it. Nothing is kept of what has arrived since: a record that
/// arrives again is known because its ID is already held.
///
/// What is kept of the record's own stay
/// is the number of the command it started ([`Held::command`]), so an
/// ending is shown to the stay that started the command and to no other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held<R> {
    /// The envelope the record arrived in, carrying the record as it stands
    /// now. Its ID is the record's identity: the ID it is held under.
    pub envelope: Envelope<R>,
    /// When the record entered the state it is in, in Unix milliseconds: the
    /// time it was placed, or the time of the step that last moved it.
    pub entered_at: u64,
    /// **`LOOM-exit`.** The number of the command started for the record's
    /// present stay, when one was. The store handed it out; how the command
    /// ended is reported by it, and finds this record only while it is
    /// here. A record that moves drops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<u64>,
}

impl<R> Held<R> {
    /// `record` held under `id` as it is, in the state it carries, which it
    /// entered at `entered_at`: a record a loom starts with, which did not
    /// arrive and so was not placed.
    #[must_use]
    pub fn starting(id: impl Into<String>, record: R, entered_at: u64) -> Self {
        Self {
            envelope: Envelope {
                id: id.into(),
                envelope_type: String::new(),
                schema_version: SCHEMA_VERSION,
                produced_by: String::new(),
                produced_at: 0,
                depends_on: Vec::new(),
                record,
            },
            entered_at,
            command: None,
        }
    }

    /// The ID the record is held under.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.envelope.id
    }

    /// The record as it stands.
    #[must_use]
    pub fn record(&self) -> &R {
        &self.envelope.record
    }
}

/// What a step reads of a loom's definition: its table, each state's
/// command, its start and its timeouts.
pub struct Defined<'a, R, P = ()> {
    /// The transitions the loom allows.
    pub table: &'a [Transition<R, P>],
    /// **`LOOM-verb`.** Each state's command, at most one for a state.
    pub commands: &'a [Command],
    /// **`LOOM-start`.** The start, where a record sent to no state is
    /// placed, when the loom has one.
    pub start: Option<&'a str>,
    /// Each timeout of the table.
    pub timeouts: &'a [Timeout],
}

impl<'a, R, P> Defined<'a, R, P> {
    /// A loom that is `table`, has no command and no start, and has no
    /// timeout.
    #[must_use]
    pub fn new(table: &'a [Transition<R, P>]) -> Self {
        Self {
            table,
            commands: &[],
            start: None,
            timeouts: &[],
        }
    }

    /// The same loom, its states carrying the commands `commands`.
    #[must_use]
    pub fn commanding(mut self, commands: &'a [Command]) -> Self {
        self.commands = commands;
        self
    }

    /// The same loom, with `start` as its start.
    #[must_use]
    pub fn starting(mut self, start: &'a str) -> Self {
        self.start = Some(start);
        self
    }

    /// The same loom, with the timeouts `timeouts`.
    #[must_use]
    pub fn timing(mut self, timeouts: &'a [Timeout]) -> Self {
        self.timeouts = timeouts;
        self
    }
}

/// An arriving envelope whose record this loom cannot read: it is not a JSON
/// object, or, set in its entry state, it is not a record of this loom's
/// type.
///
/// `FailureKind::Input`: the sender can fix it by sending something else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The ID of the envelope that could not be read.
    pub envelope: String,
    /// Why its record could not be read.
    pub cause: String,
}

impl Unreadable {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Input
    }
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "envelope {:?} carries no record this loom can read: {}",
            self.envelope, self.cause
        )
    }
}

impl std::error::Error for Unreadable {}

/// A held record that cannot be written as JSON, so the command of the
/// state it entered cannot be handed it: its `Serialize` failed.
///
/// `FailureKind::Local`: the loom's own failure, not the sender's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unwritable {
    /// The ID of the held record that could not be written.
    pub record: String,
    /// Why it could not be written.
    pub cause: String,
}

impl Unwritable {
    /// The kind this failure reaches.
    #[must_use]
    pub const fn kind(&self) -> FailureKind {
        FailureKind::Local
    }
}

impl fmt::Display for Unwritable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "record {:?} cannot be written as JSON: {}",
            self.record, self.cause
        )
    }
}

impl std::error::Error for Unwritable {}

/// **`LOOM-entry`.** The record `envelope` carries, placed in `state` at the
/// time `now`: its own record, in its entry state, which it entered at
/// `now`, held under the ID of the envelope it arrived in.
///
/// `state` is the state the arrival is sent to, or the start. Nothing checks that a sender is who its
/// envelope says: authenticating senders is not this function's part.
///
/// The state the sender wrote in the record is never read.
///
/// # Errors
///
/// [`Unreadable`] when the arriving record is not a JSON object, or is not,
/// set in its entry state, a record of type `R`.
pub fn place<R>(envelope: &Envelope, state: &str, now: u64) -> Result<Held<R>, Unreadable>
where
    R: Stateful + DeserializeOwned,
{
    let unreadable = |cause: String| Unreadable {
        envelope: envelope.id.clone(),
        cause,
    };
    let Value::Object(arriving) = &envelope.record else {
        return Err(unreadable("the record is not an object".to_string()));
    };
    let record = read_in(arriving.clone(), state).map_err(unreadable)?;

    Ok(Held {
        envelope: Envelope {
            id: envelope.id.clone(),
            envelope_type: envelope.envelope_type.clone(),
            schema_version: envelope.schema_version,
            produced_by: envelope.produced_by.clone(),
            produced_at: envelope.produced_at,
            depends_on: envelope.depends_on.clone(),
            record,
        },
        entered_at: now,
        command: None,
    })
}

/// The record `fields` make, in `state`: what [`place`] and [`taken`] share,
/// so an arriving record and one a `take` printed are read the same way.
///
/// The state the fields carry is overwritten before the record is read, so
/// fields with none are still a record, and set again after, for a record
/// type that keeps its state under another name.
fn read_in<R>(mut fields: Map<String, Value>, state: &str) -> Result<R, String>
where
    R: Stateful + DeserializeOwned,
{
    fields.insert("state".to_string(), Value::String(state.to_string()));
    let mut record: R =
        serde_json::from_value(Value::Object(fields)).map_err(|error| error.to_string())?;
    record.set_state(state.to_string());
    Ok(record)
}

/// **`LOOM-take`.** The record a `take` command printed, in place of
/// `held`'s: what it printed is the whole record, read as [`place`] reads an
/// arriving one, one JSON object, and its state is set to the state `held`
/// is in. `None` when `printed` gives no such record: it is empty, is not
/// one JSON object, or is not a record of type `R`.
pub(crate) fn taken<R>(held: &Held<R>, printed: &[u8]) -> Option<R>
where
    R: Stateful + DeserializeOwned,
{
    read_in(one_object(printed)?, held.record().state()).ok()
}

/// **`LOOM-query`.** What a `query` that passed brought back: the one JSON
/// object it printed (R6). `None` when `printed` is empty or is not one
/// JSON object. It is handed to the ways out for one try, and never read
/// in as a record.
pub(crate) fn came_back(printed: &[u8]) -> Option<Value> {
    one_object(printed).map(Value::Object)
}

/// The fields of the one JSON object `printed` is, when it is one: what
/// [`taken`] and [`came_back`] share.
fn one_object(printed: &[u8]) -> Option<Map<String, Value>> {
    match serde_json::from_slice(printed) {
        Ok(Value::Object(fields)) => Some(fields),
        _ => None,
    }
}

/// What stepping one record came to.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordStep<R> {
    /// The record after the step, with its time of entry.
    pub held: Held<R>,
    /// When the record next needs looking at, in Unix milliseconds: `now`
    /// when a way out of its state is open already, else the earliest moment
    /// a timeout of its state opens, else never.
    pub wake: Option<u64>,
    /// Whether the record took a way out in this step.
    pub moved: bool,
    /// **`LOOM-gone`.** Whether the record is gone: its state's command
    /// ended a way for which no way out is written, or none is open. It
    /// did not move and started nothing, and is not to be held any longer.
    pub gone: bool,
    /// **`LOOM-verb`.** The command the record's move started: set when it
    /// moved into a state that has one. Not a record: nothing of it is
    /// kept. A record's step has no store, so its
    /// [`number`](Started::number) is 0 here, and [`Held::command`] is
    /// `None`: [`Engine::step`](crate::Engine::step) takes a number from
    /// the store and sets it on both.
    pub started: Option<Started>,
}

/// **`LOOM-verb`** / **`LOOM-effects`.** A command for the host to start: a
/// record entered a state that has one. The engine performs nothing; this
/// says what the host is to do. It is not a record: it is not kept, and
/// not served.
#[derive(Debug, Clone, PartialEq)]
pub struct Started {
    /// **`LOOM-exit`.** The command's number. The loom hands it out and
    /// reads it back: the host only passes it on, in the
    /// [`Ended`](crate::Ended) it reports, and knows nothing of which record
    /// the command is for. How the command ends counts for the stay that
    /// started it, and for no other.
    pub number: u64,
    /// The verb, as the state's [`Command`] gives it.
    pub verb: Verb,
    /// The line, as the state's [`Command`] gives it, kept as written: a
    /// string or a list.
    pub line: Line,
    /// The record as it stands in the state it entered, as JSON, for the
    /// host to hand the command.
    pub record: Value,
}

impl Started {
    /// The command of `state`, when `loom` gives it one, started for the
    /// stay `held` began when it entered `state`. Its number is 0 until
    /// whoever holds the store gives it one.
    ///
    /// # Errors
    ///
    /// [`Unwritable`] when `state` has a command and `held`'s record cannot
    /// be written as JSON.
    pub(crate) fn of<R: Serialize, P>(
        loom: &Defined<'_, R, P>,
        state: &str,
        held: &Held<R>,
    ) -> Result<Option<Self>, Unwritable> {
        let Some(command) = loom.commands.iter().find(|command| command.state == state) else {
            return Ok(None);
        };
        let record = serde_json::to_value(held.record()).map_err(|error| Unwritable {
            record: held.id().to_string(),
            cause: error.to_string(),
        })?;
        Ok(Some(Self {
            number: 0,
            verb: command.verb,
            line: command.line.clone(),
            record,
        }))
    }
}

/// **`LOOM-timeout`.** When `held` next needs looking at, seen from `now`.
///
/// `now` when a way out of its state is open already: the record moves on
/// the next step. Otherwise the earliest moment after `now` at which a
/// timeout of its state opens, which is its time of entry plus the
/// timeout's length. A record in a state with no timeout, and no way out
/// open, needs no look until something arrives for it.
pub(crate) fn wake_of<R: Stateful>(loom: &Defined<'_, R>, held: &Held<R>, now: u64) -> Option<u64> {
    let at = Times::at(now).entered(held.entered_at);
    if matches!(
        way_out(loom.table, held.record(), &(), at),
        WayOut::Open { .. }
    ) {
        return Some(now);
    }
    loom.timeouts
        .iter()
        .filter(|timeout| timeout.state == held.record().state())
        .map(|timeout| held.entered_at.saturating_add(timeout.after))
        .filter(|opens| *opens > now)
        .min()
}

/// **`LOOM-step-record`.** Step one record at the time `now`: try the ways
/// out of the state `held` is in and take the first that is open; at most
/// one (`LOOM-ladder`).
///
/// A record that moves has entered its new state at `now`.
/// A record with no way out open stays as it is, time of entry included,
/// which is not an error.
///
/// **`LOOM-verb`.** A record that moves into a state with a command starts
/// it: the step says so as [`RecordStep::started`], for the stay begun at
/// `now`. Nothing is run here.
///
/// The result is the record after, the command it started, and when it
/// next needs looking at.
///
/// This function is strictly pure: the same three arguments give the same
/// result, and nothing else is read or written.
///
/// # Errors
///
/// [`Unwritable`] when the record moved into a state with a command and
/// cannot be written as JSON, so its command cannot be handed it.
/// Nothing of the step is returned.
pub fn step_record<R>(
    loom: &Defined<'_, R>,
    held: Held<R>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Stateful + Serialize,
{
    let at = Times::at(now).entered(held.entered_at);
    let way = way_out(loom.table, held.record(), &(), at);
    take(loom, held, way, now)
}

/// **`LOOM-exit`.** Step one record at the time `now` when its state's
/// command ended as `exited`: as [`step_record`], but the
/// way out is the first open one by [`way_out_after`], so a way out written
/// for how the command ended may be taken. A record that moves starts what
/// any move does.
///
/// **`LOOM-gone`.** A record that takes no way out has nowhere to go: no
/// way out is written for how its command ended, or none written is open
/// (decision 0018 point 10). The step says it is
/// [`gone`](RecordStep::gone); it is as it was, and nothing is assumed in
/// place of the way out not written.
///
/// **`LOOM-query`.** `came_back` is what the state's `query` brought back,
/// when it did: [`way_out_after`] hands it to each guard for this one try.
/// Nothing of it is written to the record or to what the step returns.
///
/// Whether the exit is for the record's present stay is not this
/// function's to say: whoever holds the record finds it by the command's
/// number first.
///
/// # Errors
///
/// [`Unwritable`], as for [`step_record`].
pub fn step_after<R>(
    loom: &Defined<'_, R>,
    held: Held<R>,
    exited: Exited,
    came_back: Option<&Value>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Stateful + Serialize,
{
    let at = Times::at(now).entered(held.entered_at);
    let way = way_out_after(loom.table, held.record(), exited, came_back, &(), at);
    let gone = matches!(way, WayOut::Stays);
    let mut step = take(loom, held, way, now)?;
    step.gone = gone;
    Ok(step)
}

/// `held` takes `way` at the time `now`: what [`step_record`] and
/// [`step_after`] share once the way out is found.
fn take<R>(
    loom: &Defined<'_, R>,
    mut held: Held<R>,
    way: WayOut,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Stateful + Serialize,
{
    let WayOut::Open { new_state, .. } = way else {
        return Ok(RecordStep {
            wake: wake_of(loom, &held, now),
            held,
            moved: false,
            gone: false,
            started: None,
        });
    };

    held.envelope.record.set_state(new_state.clone());
    held.entered_at = now;
    // The command of the stay left is done with: an ending reported for it
    // finds no record.
    held.command = None;
    // Entering a state with a command starts it, for the stay begun here.
    let started = Started::of(loom, &new_state, &held)?;
    Ok(RecordStep {
        wake: wake_of(loom, &held, now),
        held,
        moved: true,
        gone: false,
        started,
    })
}
