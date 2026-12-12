//! One record, stepped: the strictly pure function under `step`.
//!
//! **`STOL-step-record`.** [`step_record`] depends only on the record, the
//! time it entered its state, and the time now.
//! It reads no store, no clock and no other record, so it can be called by
//! hand with nothing else in reach.
//!
//! **`STOL-entry`.** An arriving record is a record of its own (decision
//! 0014): [`place`] makes it one, in its entry state. The ID it is held
//! under is the store's to hand out (decision 0019, point 3). The state it
//! is in is kept beside it, in [`Held`] (decision 0025, point 8): a `state`
//! its sender wrote in it is a field like any other.
//! Nothing of an arriving record is ever written onto another.
//!
//! **`STOL-ladder`.** A record takes the first way out of its state that is
//! open, and at most one.
//!
//! Nothing is performed here, and nothing is produced
//! (**`STOL-no-produce`**).

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use stol_core::{Exited, Opened, Times, Transition, WayOut, open_row, way_out};

use crate::carry::{self, Carry};
use crate::construct::{Command, Line, Timeout, Verb};
use crate::failure::FailureKind;
use crate::step::Reason;

/// Something that arrived for a stol: a record, and the state it is sent
/// to. Nothing of the post it came in reaches the engine (decision
/// 0019, point 3).
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    /// The record that arrived, as it was sent.
    pub record: Value,
    /// **`STOL-side-channel`.** The state its sender named, when it named
    /// one: the record is placed there, and is refused when the stol has no
    /// such state. `None` places it at the start (**`STOL-start`**).
    pub state: Option<String>,
}

impl Arrival {
    /// A record posted to the stol, naming no state.
    #[must_use]
    pub fn handed(record: Value) -> Self {
        Self {
            record,
            state: None,
        }
    }

    /// A record posted to the stol, sent to `state`
    /// (`STOL-side-channel`).
    #[must_use]
    pub fn sent(record: Value, state: impl Into<String>) -> Self {
        Self {
            record,
            state: Some(state.into()),
        }
    }
}

/// A record as a stol holds it: the record, and beside it the stol's own
/// facts of it (decision 0025, point 8): the ID the store handed out for
/// it, the state it is in, and since when it has been in that state
/// (decision 0014, point 1). A store keeps it as JSON in this shape,
/// `{"id", "state", "since", "log", "record", …}`, so a store saved before
/// `state`, `since` or `log` was kept beside the record is not read.
///
/// What is beside the record is not a field of it, so no record type
/// declares it, and a command handed the record is not handed it. Nothing
/// is kept of the post it arrived in.
///
/// What is kept of the record's own stay
/// is the number of the command it started ([`Held::command`]), so an
/// ending is shown to the stay that started the command and to no other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held<R> {
    /// The ID the record is held under: the store handed it out, and the
    /// engine never looks inside it.
    pub id: String,
    /// The state the record is in. Only a step sets it: by placing the
    /// record, or by moving it.
    pub state: String,
    /// Since when the record has been in the state it is in, in Unix
    /// milliseconds: the time of the step that placed it, or of the step
    /// that last moved it.
    pub since: u64,
    /// **The record's log** (decisions 0024 and 0025, points 5 and 6): one
    /// [`Entry`] for every move it made, in order, being placed the first.
    /// Only a step writes it, and a command is never handed it. It goes
    /// when the record goes.
    pub log: Vec<Entry>,
    /// The record as it stands now.
    pub record: R,
    /// **`STOL-exit`.** The number of the command started for the record's
    /// present stay, when one was. The store handed it out; how the command
    /// ended is reported by it, and finds this record only while it is
    /// here. A record that moves drops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<u64>,
}

impl<R> Held<R> {
    /// `record` held under `id` in `state`, which it entered at `since`,
    /// with no command started for its stay.
    #[must_use]
    pub fn new(id: impl Into<String>, state: impl Into<String>, record: R, since: u64) -> Self {
        Self {
            id: id.into(),
            state: state.into(),
            record,
            since,
            log: Vec::new(),
            command: None,
        }
    }

    /// The ID the record is held under.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The record as it stands.
    #[must_use]
    pub fn record(&self) -> &R {
        &self.record
    }
}

/// One entry of a record's log (decisions 0024 and 0025, points 5 and 6):
/// a move it made, its being placed, or a patch laid over it, and, where the move came after the
/// command of the state it left ended, that command and what the host said
/// of how it ended. Kept as JSON in this shape, a field that does not apply
/// left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The time of the step that made the move, in Unix milliseconds.
    pub at: u64,
    /// The state the record left; none for being placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The state the record entered.
    pub to: String,
    /// Why: `Posted` for being placed, else why the way out was open; and
    /// `TimedOut` in place of `Failed` where the host killed the command at
    /// its time limit, as the host's events say it.
    pub reason: Reason,
    /// The command line of the state left, as the weave writes it, a list
    /// its items with a space between: set where the move came after that
    /// command ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The command's exit status, when the host said it exited with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// The kept end of the command's stderr, as the host cut it
    /// ([`kept_end`](crate::step::kept_end)), when the host said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    /// Whether the command wrote more on its stderr than was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

impl Entry {
    /// Being placed in `to` at `at`: a log's first entry.
    #[must_use]
    pub fn posted(to: impl Into<String>, at: u64) -> Self {
        Self {
            at,
            from: None,
            to: to.into(),
            reason: Reason::Posted,
            command: None,
            exit: None,
            stderr: None,
            cut: false,
        }
    }
}

impl Entry {
    /// A patch laid over the record at `at`, while it was in `state`
    /// (decision 0044): not a move, so it has no `from`, and `to` is the
    /// state the record was in.
    #[must_use]
    pub fn patched(state: impl Into<String>, at: u64) -> Self {
        Self {
            reason: Reason::Patched,
            ..Self::posted(state, at)
        }
    }
}

/// **`STOL-patch`.** `record` with `patch` laid over it as a JSON Merge
/// Patch (RFC 7396): a field given is set, a field given as `null` is
/// removed, and an object given is laid over the object the record has
/// there, field by field.
pub(crate) fn merged(record: Value, patch: &Map<String, Value>) -> Value {
    let mut fields = match record {
        Value::Object(fields) => fields,
        // What is not an object is replaced by one, as the RFC says.
        _ => Map::new(),
    };
    for (name, given) in patch {
        match given {
            Value::Null => {
                fields.remove(name);
            }
            Value::Object(inner) => {
                let before = fields.remove(name).unwrap_or(Value::Null);
                fields.insert(name.clone(), merged(before, inner));
            }
            given => {
                fields.insert(name.clone(), given.clone());
            }
        }
    }
    Value::Object(fields)
}

/// What a step reads of a stol's weave: its table, each state's
/// command, its start, its timeouts and what its events carry.
pub struct Defined<'a, R, P = ()> {
    /// The transitions the stol allows.
    pub table: &'a [Transition<R, P>],
    /// **`STOL-verb`.** Each state's command, at most one for a state.
    pub commands: &'a [Command],
    /// **`STOL-start`.** The start, where a record sent to no state is
    /// placed, when the stol has one.
    pub start: Option<&'a str>,
    /// Each timeout of the table.
    pub timeouts: &'a [Timeout],
    /// What the stol's events carry of a record (decision 0039).
    pub carry: &'a Carry,
}

impl<'a, R, P> Defined<'a, R, P> {
    /// A stol that is `table`, has no command and no start, and has no
    /// timeout.
    #[must_use]
    pub fn new(table: &'a [Transition<R, P>]) -> Self {
        Self {
            table,
            commands: &[],
            start: None,
            timeouts: &[],
            carry: &carry::NOTHING,
        }
    }

    /// The same stol, its states carrying the commands `commands`.
    #[must_use]
    pub fn commanding(mut self, commands: &'a [Command]) -> Self {
        self.commands = commands;
        self
    }

    /// The same stol, with `start` as its start.
    #[must_use]
    pub fn starting(mut self, start: &'a str) -> Self {
        self.start = Some(start);
        self
    }

    /// The same stol, with the timeouts `timeouts`.
    #[must_use]
    pub fn timing(mut self, timeouts: &'a [Timeout]) -> Self {
        self.timeouts = timeouts;
        self
    }

    /// The same stol, its events carrying what `carry` says.
    #[must_use]
    pub fn carrying(mut self, carry: &'a Carry) -> Self {
        self.carry = carry;
        self
    }
}

/// An arriving record this stol cannot read: it is not a JSON object, or
/// it is not a record of this stol's type.
///
/// `FailureKind::Input`: the sender can fix it by sending something else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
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
            "the record is not one this stol can read: {}",
            self.cause
        )
    }
}

impl std::error::Error for Unreadable {}

/// A held record that cannot be written as JSON, so the command of the
/// state it entered cannot be handed it: its `Serialize` failed.
///
/// `FailureKind::Local`: the stol's own failure, not the sender's.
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

/// **`STOL-entry`.** The record that arrived, read as a record of its own.
/// The step holds it under an ID the store hands out, in its entry state,
/// entered at the time of the step: those are kept beside it, in [`Held`].
///
/// The record is read as it was sent: a `state` the sender wrote in it is
/// a field like any other, never the state it is placed in.
///
/// # Errors
///
/// [`Unreadable`] when the arriving record is not a JSON object, or is not
/// a record of type `R`.
pub fn place<R>(record: &Value) -> Result<R, Unreadable>
where
    R: DeserializeOwned,
{
    let unreadable = |cause: String| Unreadable { cause };
    let Value::Object(arriving) = record else {
        return Err(unreadable("the record is not an object".to_string()));
    };
    read_in(arriving.clone()).map_err(unreadable)
}

/// The record `fields` make: what [`place`] and [`taken`] share, so an
/// arriving record and one a `take` printed are read the same way.
fn read_in<R>(fields: Map<String, Value>) -> Result<R, String>
where
    R: DeserializeOwned,
{
    serde_json::from_value(Value::Object(fields)).map_err(|error| error.to_string())
}

/// **`STOL-take`.** The record a `take` command printed, in place of the
/// held one: what it printed is the whole record, read as [`place`] reads
/// an arriving one, one JSON object. The state the record is in is kept
/// beside it, so what the command printed cannot move it. `None` when
/// `printed` gives no such record: it is empty, is not one JSON object, or
/// is not a record of type `R`.
pub(crate) fn taken<R>(printed: &[u8]) -> Option<R>
where
    R: DeserializeOwned,
{
    read_in(one_object(printed)?).ok()
}

/// **`STOL-query`.** What a `query` that completed brought back: the one JSON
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
    /// Why the way out it took was open, when it took one (decision 0025).
    pub reason: Option<Opened>,
    /// Where the way out it took stands in the stol's table, when it took
    /// one: what the weave wrote of it is found by it (decision 0039).
    pub row: Option<usize>,
    /// **`STOL-gone`.** Whether the record is gone: its state's command
    /// ended a way for which no way out is written, or none is open. It
    /// did not move and started nothing, and is not to be held any longer.
    pub gone: bool,
    /// **`STOL-verb`.** The command the record's move started: set when it
    /// moved into a state that has one. Not a record: nothing of it is
    /// kept. A record's step has no store, so its
    /// [`number`](Started::number) is 0 here, and [`Held::command`] is
    /// `None`: [`Engine::step`](crate::Engine::step) takes a number from
    /// the store and sets it on both.
    pub started: Option<Started>,
}

/// **`STOL-verb`** / **`STOL-effects`.** A command for the host to start: a
/// record entered a state that has one. The engine performs nothing; this
/// says what the host is to do. It is not a record: it is not kept, and
/// not served.
#[derive(Debug, Clone, PartialEq)]
pub struct Started {
    /// **`STOL-exit`.** The command's number. The stol hands it out and
    /// reads it back: the host only passes it on, in the
    /// [`Ended`](crate::Ended) it reports. How the command ends counts for
    /// the stay that started it, and for no other.
    pub number: u64,
    /// The ID of the record the command is for, so a host can say which
    /// record its events are of (decision 0025). It is for telling events
    /// only: the host still reports the ending by [`number`](Self::number),
    /// and the command is not handed it.
    pub id: String,
    /// The state whose command this is: the one the record entered, and
    /// stays in while the command runs. Kept beside the record, as the
    /// record's state is (decision 0025, point 8).
    pub state: String,
    /// The verb, as the state's [`Command`] gives it.
    pub verb: Verb,
    /// The line, as the state's [`Command`] gives it, kept as written: a
    /// string or a list.
    pub line: Line,
    /// The record as it stands in the state it entered, as JSON, for the
    /// host to hand the command. The state is not written into it: it is
    /// beside it, in [`state`](Self::state), and a `state` field the record
    /// has is its own (decision 0025, point 8).
    pub record: Value,
}

impl Started {
    /// The command of `state`, when `stol` gives it one, started for the
    /// stay `held` began when it entered `state`. Its number is 0 until
    /// whoever holds the store gives it one.
    ///
    /// # Errors
    ///
    /// [`Unwritable`] when `state` has a command and `held`'s record cannot
    /// be written as JSON.
    pub(crate) fn of<R: Serialize, P>(
        stol: &Defined<'_, R, P>,
        state: &str,
        held: &Held<R>,
    ) -> Result<Option<Self>, Unwritable> {
        let Some(command) = stol.commands.iter().find(|command| command.state == state) else {
            return Ok(None);
        };
        let record = serde_json::to_value(held.record()).map_err(|error| Unwritable {
            record: held.id().to_string(),
            cause: error.to_string(),
        })?;
        Ok(Some(Self {
            number: 0,
            id: held.id().to_string(),
            state: state.to_string(),
            verb: command.verb,
            line: command.line.clone(),
            record,
        }))
    }
}

/// **`STOL-timeout`.** When `held` next needs looking at, seen from `now`.
///
/// `now` when a way out of its state is open already: the record moves on
/// the next step. Otherwise the earliest moment after `now` at which a
/// timeout of its state opens, which is its time of entry plus the
/// timeout's length. A record in a state with no timeout, and no way out
/// open, needs no look until something arrives for it.
pub(crate) fn wake_of<R>(stol: &Defined<'_, R>, held: &Held<R>, now: u64) -> Option<u64> {
    let at = Times::at(now).entered(held.since);
    if matches!(
        way_out(stol.table, &held.state, held.record(), &(), at),
        WayOut::Open { .. }
    ) {
        return Some(now);
    }
    stol.timeouts
        .iter()
        .filter(|timeout| timeout.state == held.state)
        .map(|timeout| held.since.saturating_add(timeout.after))
        .filter(|opens| *opens > now)
        .min()
}

/// **`STOL-step-record`.** Step one record at the time `now`: try the ways
/// out of the state `held` is in and take the first that is open; at most
/// one (`STOL-ladder`).
///
/// A record that moves has entered its new state at `now`.
/// A record with no way out open stays as it is, time of entry included,
/// which is not an error.
///
/// **`STOL-verb`.** A record that moves into a state with a command starts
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
    stol: &Defined<'_, R>,
    held: Held<R>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Serialize,
{
    tried(stol, held, None, None, now)
}

/// **`STOL-exit`.** Step one record at the time `now` when its state's
/// command ended as `exited`: as [`step_record`], but the
/// way out is the first open one by [`way_out_after`](stol_core::way_out_after), so a way out written
/// for how the command ended may be taken. A record that moves starts what
/// any move does.
///
/// **`STOL-gone`.** A record that takes no way out has nowhere to go: no
/// way out is written for how its command ended, or none written is open
/// (decision 0018 point 10). The step says it is
/// [`gone`](RecordStep::gone); it is as it was, and nothing is assumed in
/// place of the way out not written.
///
/// **`STOL-query`.** `came_back` is what the state's `query` brought back,
/// when it did: [`way_out_after`](stol_core::way_out_after) hands it to each guard for this one try.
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
    stol: &Defined<'_, R>,
    held: Held<R>,
    exited: Exited,
    came_back: Option<&Value>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Serialize,
{
    tried(stol, held, Some(exited), came_back, now)
}

/// `held`'s ways out tried at the time `now`, after its command ended as
/// `exited` when it did, the first open one taken: what [`step_record`]
/// and [`step_after`] share. After a command, a record that takes none is
/// gone.
fn tried<R: Serialize>(
    stol: &Defined<'_, R>,
    held: Held<R>,
    exited: Option<Exited>,
    came_back: Option<&Value>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable> {
    let at = Times::at(now).entered(held.since);
    let row = open_row(
        stol.table,
        &held.state,
        held.record(),
        exited,
        came_back,
        &(),
        at,
    );
    let mut step = take(stol, held, row, now)?;
    step.gone = exited.is_some() && row.is_none();
    Ok(step)
}

/// `held` takes the way out that is row `row` of the table at the time
/// `now`, when one is open: what [`step_record`] and [`step_after`] share
/// once the way out is found.
fn take<R>(
    stol: &Defined<'_, R>,
    mut held: Held<R>,
    row: Option<usize>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Serialize,
{
    let Some((index, way)) = row.and_then(|index| Some((index, stol.table.get(index)?))) else {
        return Ok(RecordStep {
            wake: wake_of(stol, &held, now),
            held,
            moved: false,
            reason: None,
            row: None,
            gone: false,
            started: None,
        });
    };
    let new_state = way.to.clone();
    let reason = way.opened();

    held.state.clone_from(&new_state);
    held.since = now;
    // The command of the stay left is done with: an ending reported for it
    // finds no record.
    held.command = None;
    // Entering a state with a command starts it, for the stay begun here.
    let started = Started::of(stol, &new_state, &held)?;
    Ok(RecordStep {
        wake: wake_of(stol, &held, now),
        held,
        moved: true,
        reason: Some(reason),
        row: Some(index),
        gone: false,
        started,
    })
}
