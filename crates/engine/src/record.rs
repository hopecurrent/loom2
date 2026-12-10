//! One record, stepped: the strictly pure function under `step`.
//!
//! **`LOOM-step-record`.** [`step_record`] depends only on the record, the
//! time it entered its state, the input if there is one, and the time now.
//! It reads no store, no clock and no other record, so it can be called by
//! hand with nothing else in reach.
//!
//! **`LOOM-entry`.** An arriving record is a record of its own (decision
//! 0014): [`place`] makes it one, in its entry state, held under the ID of
//! the envelope it arrived in. The state its sender wrote is not read.
//! Nothing of an arriving record is ever written onto another.
//!
//! **`LOOM-input`.** A record that arrives may name one held record. For one
//! step that record's ways out are tried with the arriving record as the
//! input: its guards may read it, and nothing about it is kept.
//!
//! **`LOOM-ladder`.** A record takes the first way out of its state that is
//! open, and at most one.
//!
//! **`LOOM-effects`.** Nothing is performed here. An effect a way out names,
//! and each record type the definition produces on entering the new state,
//! is returned as an envelope produced, for the host or another loom to
//! carry out.

use std::fmt;

use loom_core::{
    Envelope, Exited, Input, Stateful, Times, Transition, WayOut, way_out, way_out_after,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::construct::{Binding, Command, Line, Produced, Source, Timeout, Verb};
use crate::failure::FailureKind;

/// The `schemaVersion` of every envelope produced here.
const SCHEMA_VERSION: u32 = 1;

/// Something that arrived for a loom: an envelope, and where it arrived
/// from.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    /// The envelope that arrived.
    pub envelope: Envelope,
    /// **`LOOM-entry`.** Where it arrived from, as the host knows it. What
    /// the envelope says of its sender is not read: the state it was sent
    /// to, or else the source and the envelope's type, choose the state it
    /// is placed in, and nothing else does.
    pub source: Source,
    /// **`LOOM-side-channel`.** The state its sender named, when it named
    /// one: the record is placed there, whatever the host binds its source
    /// and type to, and is refused when the loom has no such state. `None`
    /// places it as its source and type say.
    pub state: Option<String>,
}

impl Arrival {
    /// An envelope posted to the loom, naming no state.
    #[must_use]
    pub fn handed(envelope: Envelope) -> Self {
        Self {
            envelope,
            source: Source::Posted,
            state: None,
        }
    }

    /// An envelope posted to the loom, sent to `state`
    /// (`LOOM-side-channel`).
    #[must_use]
    pub fn sent(envelope: Envelope, state: impl Into<String>) -> Self {
        Self {
            envelope,
            source: Source::Posted,
            state: Some(state.into()),
        }
    }

    /// An envelope polled from the upstream at `address`.
    #[must_use]
    pub fn polled(envelope: Envelope, address: &str) -> Self {
        Self {
            envelope,
            source: Source::upstream(address),
            state: None,
        }
    }

    /// An envelope given by the leaf the host binds to `effect`.
    #[must_use]
    pub fn leaf(envelope: Envelope, effect: impl Into<String>) -> Self {
        Self {
            envelope,
            source: Source::Leaf(effect.into()),
            state: None,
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
/// Nor is anything kept of an input. What is kept of the record's own stay
/// is which effects began it ([`Held::ran`]), so a result is shown to the
/// stay that ran its effect and to no other, and the number of the command
/// it started ([`Held::command`]), so an ending is too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held<R> {
    /// The envelope the record arrived in, carrying the record as it stands
    /// now. Its ID is the record's identity: the ID it is held under.
    pub envelope: Envelope<R>,
    /// When the record entered the state it is in, in Unix milliseconds: the
    /// time it was placed, or the time of the step that last moved it.
    pub entered_at: u64,
    /// **`LOOM-input`.** The ID of the held record this one names, when it
    /// named one as it arrived: the record it is a reply to, or is about.
    /// It is found once, when the record arrives, and never changes. What
    /// this record produces carries it, so the next loom can find its own
    /// record without knowing this loom's IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<String>,
    /// **`LOOM-result-input`.** The IDs of the effect envelopes produced on
    /// entering the state the record is in: the effects run by the way out
    /// that began its present stay. Each ID is the record's, the effect's
    /// and the time the record entered the state it left
    /// (`<record>::<effect>::<since>`), which says which stay this is. A
    /// result is the input to the record only while this holds the effect
    /// envelope the result names. Empty for a record placed in its entry
    /// state, one a loom starts with, and one entered by a way out that runs
    /// nothing. It changes only when the record moves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ran: Vec<String>,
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
    /// arrive and so was not placed. It names no record.
    #[must_use]
    pub fn starting(id: impl Into<String>, record: R, entered_at: u64) -> Self {
        Self {
            envelope: Envelope {
                input: None,
                id: id.into(),
                envelope_type: String::new(),
                schema_version: SCHEMA_VERSION,
                produced_by: String::new(),
                produced_at: 0,
                depends_on: Vec::new(),
                record,
            },
            entered_at,
            names: None,
            ran: Vec::new(),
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

/// Builds the `record` of a produced envelope from the record that moved and
/// the time, in Unix milliseconds, it entered the state that produces one;
/// or why it cannot be built, as when the record cannot be written as JSON.
pub type Payload<R> = Box<dyn Fn(&R, u64) -> Result<Value, String> + Send + Sync>;

/// How the `record` of each produced record type is built. A payload is a
/// pure function, so producing stays one.
pub struct Payloads<R>(Vec<(String, Payload<R>)>);

impl<R> Default for Payloads<R> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<R> Payloads<R> {
    /// No payload: every produced envelope carries the record that produced
    /// it, as it stands.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The same payloads, and `payload` for envelopes of `record_type`.
    ///
    /// When a record produces one is the definition's to say
    /// (`produces(type).on_entering(state)`), not the payload's.
    #[must_use]
    pub fn with(
        mut self,
        record_type: impl Into<String>,
        payload: impl Fn(&R, u64) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        self.0.push((record_type.into(), Box::new(payload)));
        self
    }

    /// The payload for `record_type`, when one was given.
    fn of(&self, record_type: &str) -> Option<&Payload<R>> {
        self.0
            .iter()
            .find(|(name, _)| name == record_type)
            .map(|(_, payload)| payload)
    }
}

/// What a step reads of a loom's definition: its table, each state's
/// command, where an arriving
/// record is placed, what it produces on entering which state, its timeouts,
/// and the name its envelopes are produced by.
pub struct Defined<'a, R, P = ()> {
    /// The transitions the loom allows.
    pub table: &'a [Transition<R, P>],
    /// **`LOOM-verb`.** Each state's command, at most one for a state.
    pub commands: &'a [Command],
    /// **`LOOM-start`.** The start, where a posted or polled record bound
    /// to no state is placed, when the loom has one.
    pub start: Option<&'a str>,
    /// Where the host places what arrives: a state for each source and
    /// record type it binds.
    pub bindings: &'a [Binding],
    /// The record types the loom produces, each with the state a record
    /// enters to produce it.
    pub produces_on_entering: &'a [Produced],
    /// Each timeout of the table.
    pub timeouts: &'a [Timeout],
    /// How the `record` of each produced envelope is built, when the loom
    /// says.
    pub payloads: Option<&'a Payloads<R>>,
    /// The loom's ID, as its manifest names it: the `producedBy` of what it
    /// produces.
    pub loom_id: &'a str,
}

impl<'a, R, P> Defined<'a, R, P> {
    /// A loom that is `table`, has no command, no start and no source bound
    /// to a state, produces nothing and has no timeout.
    #[must_use]
    pub fn new(table: &'a [Transition<R, P>]) -> Self {
        Self {
            table,
            commands: &[],
            start: None,
            bindings: &[],
            produces_on_entering: &[],
            timeouts: &[],
            payloads: None,
            loom_id: "",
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

    /// The same loom, placing what arrives as `bindings` say.
    #[must_use]
    pub fn bound(mut self, bindings: &'a [Binding]) -> Self {
        self.bindings = bindings;
        self
    }

    /// The same loom, producing what `produces_on_entering` says.
    #[must_use]
    pub fn producing(mut self, produces_on_entering: &'a [Produced]) -> Self {
        self.produces_on_entering = produces_on_entering;
        self
    }

    /// The same loom, with the timeouts `timeouts`.
    #[must_use]
    pub fn timing(mut self, timeouts: &'a [Timeout]) -> Self {
        self.timeouts = timeouts;
        self
    }

    /// The same loom, building what it produces with `payloads`.
    #[must_use]
    pub fn carrying(mut self, payloads: &'a Payloads<R>) -> Self {
        self.payloads = Some(payloads);
        self
    }

    /// The same loom, producing its envelopes as `loom_id`.
    #[must_use]
    pub fn produced_by(mut self, loom_id: &'a str) -> Self {
        self.loom_id = loom_id;
        self
    }

    /// **`LOOM-entry`.** The state a record of `record_type` arriving from
    /// `source` is placed in: the one the host binds that source and type
    /// to. A posted or polled record bound to none is placed at the start
    /// (**`LOOM-start`**; decision 0020, point 8), and `None` only when the
    /// loom has no start. A leaf's result bound to none is not placed at
    /// all: it is the input to the record that ran the effect, and is not
    /// held.
    #[must_use]
    pub fn entry_state(&self, source: &Source, record_type: &str) -> Option<&'a str> {
        let bound = self
            .bindings
            .iter()
            .find(|binding| binding.source == *source && binding.record_type == record_type)
            .map(|binding| binding.state.as_str());
        match source {
            Source::Leaf(_) => bound,
            Source::Posted | Source::Upstream(_) => bound.or(self.start),
        }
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

/// A held record that cannot be written as JSON, so nothing it would
/// produce can be: its `Serialize` failed, or a payload built from it did.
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
/// `state` is the entry state the host binds the arrival's source and type
/// to ([`Defined::entry_state`]). Nothing checks that a sender is who its
/// envelope says: authenticating senders is not this function's part.
///
/// `names` is the ID of the held record the arrival names, when it names
/// one; whoever holds the records finds it. It is kept with the record and
/// nothing is read from the record it names: no field of one record is ever
/// written from another.
///
/// The state the sender wrote in the record is never read.
///
/// # Errors
///
/// [`Unreadable`] when the arriving record is not a JSON object, or is not,
/// set in its entry state, a record of type `R`.
pub fn place<R>(
    envelope: &Envelope,
    state: &str,
    names: Option<&str>,
    now: u64,
) -> Result<Held<R>, Unreadable>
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
            input: None,
            id: envelope.id.clone(),
            envelope_type: envelope.envelope_type.clone(),
            schema_version: envelope.schema_version,
            produced_by: envelope.produced_by.clone(),
            produced_at: envelope.produced_at,
            depends_on: envelope.depends_on.clone(),
            record,
        },
        entered_at: now,
        names: names.map(str::to_string),
        ran: Vec::new(),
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
    /// What the record produced, in order: an envelope for each effect the
    /// way out names, then one for each record type the definition produces
    /// on entering the new state. Empty when the record did not move.
    pub produced: Vec<Envelope>,
    /// When the record next needs looking at, in Unix milliseconds: `now`
    /// when a way out of its state is open already, else the earliest moment
    /// a timeout of its state opens, else never. No input is counted on: a
    /// record whose ways out all listen for one needs no look until
    /// something arrives.
    pub wake: Option<u64>,
    /// Whether the record took a way out in this step.
    pub moved: bool,
    /// **`LOOM-gone`.** Whether the record is gone: its state's command
    /// ended a way for which no way out is written, or none is open. It
    /// did not move, produced nothing and started nothing, and is not to
    /// be held any longer.
    pub gone: bool,
    /// **`LOOM-verb`.** The command the record's move started: set when it
    /// moved into a state that has one. Not a record: nothing of it is
    /// produced or kept. A record's step has no store, so its
    /// [`number`](Started::number) is 0 here, and [`Held::command`] is
    /// `None`: [`Engine::step`](crate::Engine::step) takes a number from
    /// the store and sets it on both.
    pub started: Option<Started>,
}

/// **`LOOM-verb`** / **`LOOM-effects`.** A command for the host to start: a
/// record entered a state that has one. The engine performs nothing; this
/// says what the host is to do. It is not a record: it is not appended to
/// the store, not produced, and not served.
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

/// The envelope of type `record_type` that `held` produces at `now`, having
/// been since `since` in the state it left.
///
/// **`LOOM-effects`.** Its ID is `<record id>::<type>::<since>`.
/// A record is in one state at a time, so the state it left and the time it
/// entered that one say which entering of the new state this is. Entering
/// the state again is leaving another stay, and what that produces is a new
/// record: a work item leased a second time produces a second lease. The
/// time now is not part of the ID, so the same entering stepped twice, as
/// by a host stopped between appending and saving, produces the same record
/// twice.
///
/// Its `producedAt` is `now`. Its `dependsOn` is the record's own ID, then
/// `names`: the ID of the record that one names, for an envelope produced
/// on entering a state, so whoever receives the envelope finds its own
/// record by either. An effect's envelope is given no `names`: the result
/// to it is for the record that ran the effect, and for no other. Its `record` is the loom's
/// payload for the type, of the record as it stands and of `now`, or the
/// record itself when the loom gives none.
///
/// **`LOOM-input`.** Its `input` is `input`: for an effect's envelope, the
/// fields of the record that arrived in the step that opened the way out,
/// when one did, so the command is given the result beside the record. It
/// is read from the input and written only here: nothing of it is kept on
/// `held`.
///
/// [`Unwritable`] when `held`'s record cannot be written as JSON, or the
/// payload for `record_type` cannot be built from it.
fn envelope_of<R: Serialize, P>(
    loom: &Defined<'_, R, P>,
    record_type: &str,
    held: &Held<R>,
    (since, now): (u64, u64),
    (input, names): (Option<Input<'_>>, Option<&str>),
) -> Result<Envelope, Unwritable> {
    let payload = loom.payloads.and_then(|payloads| payloads.of(record_type));
    let unwritable = |cause: String| Unwritable {
        record: held.id().to_string(),
        cause,
    };
    let record = match payload {
        Some(payload) => payload(held.record(), now).map_err(unwritable)?,
        None => {
            serde_json::to_value(held.record()).map_err(|error| unwritable(error.to_string()))?
        }
    };
    Ok(Envelope {
        input: input.map(|input| input.record.clone()),
        id: format!("{}::{record_type}::{since}", held.id()),
        envelope_type: record_type.to_string(),
        schema_version: SCHEMA_VERSION,
        produced_by: loom.loom_id.to_string(),
        produced_at: now,
        depends_on: std::iter::once(held.id())
            .chain(names)
            .map(str::to_string)
            .collect(),
        record,
    })
}

/// **`LOOM-timeout`.** When `held` next needs looking at, seen from `now`.
///
/// `now` when a way out of its state is open already: the record moves on
/// the next step. Otherwise the earliest moment after `now` at which a
/// timeout of its state opens, which is its time of entry plus the
/// timeout's length. A record in a state with no timeout, and no way out
/// open, needs no look until something arrives for it. No input is counted
/// on: a way out that listens for one is not open here.
pub(crate) fn wake_of<R: Stateful>(loom: &Defined<'_, R>, held: &Held<R>, now: u64) -> Option<u64> {
    let at = Times::at(now).entered(held.entered_at);
    if matches!(
        way_out(loom.table, held.record(), None, &(), at),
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
/// **`LOOM-input`.** `input` is the record that arrived naming this one,
/// when one did, as the envelope it arrived in and the leaf that gave it
/// ([`Input`]). For this one step the guards may read it; `failed` holds
/// only for the host's own failure, which a leaf gave (`LOOM-failed`). Nothing of it is written to `held` and nothing about
/// it is kept: the record after the step is the record before it, in its
/// new state. The envelope of each effect the way out runs carries its
/// fields as `input`, so the command is given the result that opened its
/// way out beside the record.
///
/// A record that moves has entered its new state at `now`, and produces an
/// envelope for each effect the way out names, in declaration order, then
/// one for each record type the definition produces on entering that state.
/// It keeps the IDs of those effect envelopes as [`Held::ran`]: they are
/// what its new stay waits to hear from. A record with no way out open
/// stays as it is, time of entry and `ran` included, which is not an error.
///
/// **`LOOM-verb`.** A record that moves into a state with a command starts
/// it: the step says so as [`RecordStep::started`], for the stay begun at
/// `now`. Nothing is run here.
///
/// The result is the record after, what it produced, the command it
/// started, and when it next needs looking at.
///
/// This function is strictly pure: the same four arguments give the same
/// result, and nothing else is read or written.
///
/// # Errors
///
/// [`Unwritable`] when the record moved and cannot be written as JSON, so
/// what it produces, or the record its command is handed, cannot be either.
/// Nothing of the step is returned.
pub fn step_record<R>(
    loom: &Defined<'_, R>,
    held: Held<R>,
    input: Option<Input<'_>>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Stateful + Serialize,
{
    let at = Times::at(now).entered(held.entered_at);
    let way = way_out(loom.table, held.record(), input, &(), at);
    take(loom, held, way, input, now)
}

/// **`LOOM-exit`.** Step one record at the time `now` when its state's
/// command ended as `exited`: as [`step_record`], with no input, but the
/// way out is the first open one by [`way_out_after`], so a way out written
/// for how the command ended may be taken. A record that moves produces and
/// starts what any move does.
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
    let mut step = take(loom, held, way, None, now)?;
    step.gone = gone;
    Ok(step)
}

/// `held` takes `way` at the time `now`, `input` being what opened it when
/// something did: what [`step_record`] and [`step_after`] share once the way
/// out is found.
fn take<R>(
    loom: &Defined<'_, R>,
    mut held: Held<R>,
    way: WayOut,
    input: Option<Input<'_>>,
    now: u64,
) -> Result<RecordStep<R>, Unwritable>
where
    R: Stateful + Serialize,
{
    let WayOut::Open {
        new_state, effects, ..
    } = way
    else {
        return Ok(RecordStep {
            wake: wake_of(loom, &held, now),
            held,
            produced: Vec::new(),
            moved: false,
            gone: false,
            started: None,
        });
    };

    // When the record entered the state it is leaving: with its ID and a
    // type, the identity of what this entering produces.
    let since = held.entered_at;
    held.envelope.record.set_state(new_state.clone());
    held.entered_at = now;
    // The command of the stay left is done with: an ending reported for it
    // finds no record.
    held.command = None;
    let entering = loom
        .produces_on_entering
        .iter()
        .filter(|produced| produced.on_entering == new_state)
        .map(|produced| produced.record_type.as_str());
    // An effect's envelope carries the input that opened its way out; what
    // is produced on entering the state is for other looms, and does not.
    let ran = effects
        .iter()
        .map(|effect| envelope_of(loom, effect, &held, (since, now), (input, None)))
        .collect::<Result<Vec<_>, _>>()?;
    // The stay begun here is the one these effects were run for: a result
    // to any of them is its input, and a result to anything run before is
    // not.
    held.ran = ran.iter().map(|effect| effect.id.clone()).collect();
    let produced = ran
        .into_iter()
        .map(Ok)
        .chain(entering.map(|record_type| {
            let names = held.names.as_deref();
            envelope_of(loom, record_type, &held, (since, now), (None, names))
        }))
        .collect::<Result<Vec<_>, _>>()?;
    // Entering a state with a command starts it, for the stay begun here.
    let started = Started::of(loom, &new_state, &held)?;
    Ok(RecordStep {
        wake: wake_of(loom, &held, now),
        held,
        produced,
        moved: true,
        gone: false,
        started,
    })
}
