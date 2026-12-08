//! One record, stepped: the strictly pure function under `step`.
//!
//! **`LOOM-step-record`.** [`step_record`] depends only on the record, the
//! time it entered its state, the arrival about it if there is one, and the
//! time now. It reads no store, no clock and no other record, so it can be
//! called by hand with nothing else in reach.
//!
//! **`LOOM-entry`.** An arriving record is placed in its entry state, chosen
//! by the upstream that sent it and its type. The state its sender wrote is
//! not read. When the loom already holds the record the arrival is about, the
//! arriving fields are merged over the held record; see [`place`].
//!
//! **`LOOM-ladder`.** A record then takes the first way out of its state
//! that is open, and at most one.
//!
//! **`LOOM-effects`.** Nothing is performed here. An effect a way out names,
//! and each record type the definition produces on entering the new state,
//! is returned as an envelope produced, for the host or another loom to
//! carry out.

use std::fmt;

use loom_core::{Envelope, Stateful, Times, Transition, WayOut, way_out};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::construct::{EntryState, Produced, Timeout};
use crate::failure::FailureKind;

/// The `schemaVersion` of every envelope produced here.
const SCHEMA_VERSION: u32 = 1;

/// Something that arrived for a loom: an envelope, and the upstream it was
/// polled from when there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    /// The envelope that arrived.
    pub envelope: Envelope,
    /// The name of the loom the envelope was polled from, as its manifest
    /// gives it. An envelope that was handed in has none, and then the name
    /// is read from the envelope's `producedBy`, up to the first `::`.
    pub upstream: Option<String>,
}

impl Arrival {
    /// An envelope handed to the loom, with no upstream known.
    #[must_use]
    pub fn handed(envelope: Envelope) -> Self {
        Self {
            envelope,
            upstream: None,
        }
    }

    /// An envelope polled from the loom called `upstream`.
    #[must_use]
    pub fn polled(envelope: Envelope, upstream: impl Into<String>) -> Self {
        Self {
            envelope,
            upstream: Some(upstream.into()),
        }
    }
}

/// **`LOOM-arrival`.** The identity of one arrival: the same three values
/// are the same envelope, arriving again.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Delivery {
    /// The envelope's ID.
    pub id: String,
    /// The envelope's `producedBy`.
    pub produced_by: String,
    /// The envelope's `producedAt`.
    pub produced_at: u64,
}

impl Delivery {
    /// The identity of `envelope`.
    #[must_use]
    pub fn of(envelope: &Envelope) -> Self {
        Self {
            id: envelope.id.clone(),
            produced_by: envelope.produced_by.clone(),
            produced_at: envelope.produced_at,
        }
    }
}

/// A record as a loom holds it: the record, when it entered the state it is
/// in, and every arrival that has been placed on it.
///
/// The time of entry is not a field of the record, so no record type
/// declares it. The arrivals placed are kept with the record, so whether an
/// arrival has been seen before is decided from the record alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held<R> {
    /// The envelope the record first arrived in, carrying the record as it
    /// stands now. Its ID is the ID the record is held under.
    pub envelope: Envelope<R>,
    /// When the record entered the state it is in, in Unix milliseconds: the
    /// time it was placed, or the time of the step that last moved it.
    pub entered_at: u64,
    /// Each arrival placed on this record, in the order placed.
    pub placed: Vec<Delivery>,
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
            placed: Vec::new(),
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
/// the time, in Unix milliseconds, it entered the state that produces one.
pub type Payload<R> = Box<dyn Fn(&R, u64) -> Value + Send + Sync>;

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
        payload: impl Fn(&R, u64) -> Value + Send + Sync + 'static,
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

/// What a step reads of a loom's definition: its table, where an arriving
/// record is placed, what it produces on entering which state, its timeouts,
/// and the name its envelopes are produced by.
pub struct Defined<'a, R, P = ()> {
    /// The transitions the loom allows.
    pub table: &'a [Transition<R, P>],
    /// The state an arriving record is placed in when no entry of
    /// `entry_states` says otherwise.
    pub default_entry_state: &'a str,
    /// The entry states that are not the default, each for one upstream or
    /// for one upstream and record type.
    pub entry_states: &'a [EntryState],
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
    /// A loom that is `table`, places every arriving record in
    /// `default_entry_state`, produces nothing and has no timeout.
    #[must_use]
    pub fn new(table: &'a [Transition<R, P>], default_entry_state: &'a str) -> Self {
        Self {
            table,
            default_entry_state,
            entry_states: &[],
            produces_on_entering: &[],
            timeouts: &[],
            payloads: None,
            loom_id: "",
        }
    }

    /// The same loom, placing what arrives as `entry_states` says.
    #[must_use]
    pub fn entering(mut self, entry_states: &'a [EntryState]) -> Self {
        self.entry_states = entry_states;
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
    /// `upstream` is placed in: the entry state for that upstream and type,
    /// else the one for that upstream whatever the type, else the default.
    #[must_use]
    pub fn entry_state(&self, upstream: &str, record_type: &str) -> &'a str {
        let entry_for = |wanted: Option<&str>| {
            self.entry_states
                .iter()
                .find(|entry| entry.upstream == upstream && entry.record_type.as_deref() == wanted)
        };
        entry_for(Some(record_type))
            .or_else(|| entry_for(None))
            .map_or(self.default_entry_state, |entry| entry.state.as_str())
    }
}

/// The name of the loom that produced `envelope`: its `producedBy` up to the
/// first `::`, which is where a manifest's `id` puts the loom's name before
/// the instance.
fn producer(envelope: &Envelope) -> &str {
    let produced_by = envelope.produced_by.as_str();
    produced_by
        .split_once("::")
        .map_or(produced_by, |(name, _instance)| name)
}

/// An arriving envelope whose record this loom cannot read: it is not a JSON
/// object, or, set in its entry state and merged over the record held, it is
/// not a record of this loom's type.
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

/// What placing an arrival came to (`LOOM-entry`).
#[derive(Debug, Clone, PartialEq)]
pub enum Placement<R> {
    /// This very arrival has been placed on the record before. The record is
    /// as it was (`LOOM-arrival`).
    Seen(Held<R>),
    /// The record, in its entry state, which it entered now: a new record
    /// held under the arrival's ID, or the held record with the arriving
    /// fields merged over it.
    Placed(Held<R>),
}

/// **`LOOM-entry`.** Place `arrival` at the time `now`: on `held`, the record
/// it is about, or as a new record when the loom holds none.
///
/// The entry state is `loom`'s for the arrival's upstream and the envelope's
/// type. Nothing checks that a sender is who its envelope says:
/// authenticating senders is not this function's part.
///
/// - The same arrival again, one with the same `id`, `producedBy` and
///   `producedAt` as one placed on the record before, is
///   [`Placement::Seen`].
/// - An arrival about a held record is merged over it: a field the arriving
///   record does not carry keeps the loom's value, and the state becomes the
///   entry state.
/// - Any other arrival is a new record: its record, in the entry state, held
///   under the envelope's ID.
///
/// The state the sender wrote in the record is never read. A record placed
/// has entered its entry state at `now`, a held record placed again
/// included: being placed is entering.
///
/// # Errors
///
/// [`Unreadable`] when the arriving record is not a JSON object, or is not,
/// once merged and set in its entry state, a record of type `R`.
pub fn place<R, P>(
    loom: &Defined<'_, R, P>,
    held: Option<Held<R>>,
    arrival: &Arrival,
    now: u64,
) -> Result<Placement<R>, Unreadable>
where
    R: Stateful + Serialize + DeserializeOwned,
{
    let envelope = &arrival.envelope;
    let delivery = Delivery::of(envelope);
    let held = match held {
        Some(held) if held.placed.contains(&delivery) => return Ok(Placement::Seen(held)),
        held => held,
    };
    let unreadable = |cause: String| Unreadable {
        envelope: envelope.id.clone(),
        cause,
    };
    let Value::Object(arriving) = &envelope.record else {
        return Err(unreadable("the record is not an object".to_string()));
    };

    let upstream = arrival
        .upstream
        .as_deref()
        .unwrap_or_else(|| producer(envelope));
    let state = loom.entry_state(upstream, &envelope.envelope_type);

    // The held record's fields, then the arriving ones over them. A new
    // record starts from nothing.
    let mut fields = held
        .as_ref()
        .and_then(|held| serde_json::to_value(held.record()).ok())
        .and_then(|record| match record {
            Value::Object(fields) => Some(fields),
            _ => None,
        })
        .unwrap_or_default();
    fields.extend(arriving.clone());
    // The sender's state is overwritten before the record is read, so a
    // record sent with none is still a record, and set again after, for a
    // record type that keeps its state under another name.
    fields.insert("state".to_string(), Value::String(state.to_string()));
    let mut record: R = serde_json::from_value(Value::Object(fields))
        .map_err(|error| unreadable(error.to_string()))?;
    record.set_state(state.to_string());

    Ok(Placement::Placed(match held {
        Some(mut held) => {
            held.envelope.record = record;
            held.entered_at = now;
            held.placed.push(delivery);
            held
        }
        None => Held {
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
            placed: vec![delivery],
        },
    }))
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
    /// a timeout of its state opens, else never.
    pub wake: Option<u64>,
    /// Whether the record took a way out in this step.
    pub moved: bool,
}

/// The envelope of type `record_type` that `held` produces at `now`.
///
/// Its ID is `<record id>::<type>`, its `dependsOn` the record's own ID and
/// its `producedAt` is `now`. Its `record` is the loom's payload for the
/// type, of the record as it stands and of `now`, or the record itself when
/// the loom gives none.
fn envelope_of<R: Serialize, P>(
    loom: &Defined<'_, R, P>,
    record_type: &str,
    held: &Held<R>,
    now: u64,
) -> Envelope {
    let payload = loom.payloads.and_then(|payloads| payloads.of(record_type));
    let record = match payload {
        Some(payload) => payload(held.record(), now),
        // A record that was read from JSON is written as JSON.
        None => serde_json::to_value(held.record()).unwrap_or_default(),
    };
    Envelope {
        id: format!("{}::{record_type}", held.id()),
        envelope_type: record_type.to_string(),
        schema_version: SCHEMA_VERSION,
        produced_by: loom.loom_id.to_string(),
        produced_at: now,
        depends_on: vec![held.id().to_string()],
        record,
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

/// **`LOOM-ladder`.** Try the ways out of the state `held` is in, at `now`,
/// and take the first that is open; at most one.
///
/// A record that moves has entered its new state at `now`, and produces an
/// envelope for each effect the way out names, in declaration order, then
/// one for each record type the definition produces on entering that state.
/// A record with no way out open stays as it is, time of entry included,
/// which is not an error.
pub(crate) fn advance<R>(loom: &Defined<'_, R>, mut held: Held<R>, now: u64) -> RecordStep<R>
where
    R: Stateful + Serialize,
{
    let at = Times::at(now).entered(held.entered_at);
    let WayOut::Open {
        new_state, effects, ..
    } = way_out(loom.table, held.record(), &(), at)
    else {
        return RecordStep {
            wake: wake_of(loom, &held, now),
            held,
            produced: Vec::new(),
            moved: false,
        };
    };

    held.envelope.record.set_state(new_state.clone());
    held.entered_at = now;
    let entering = loom
        .produces_on_entering
        .iter()
        .filter(|produced| produced.on_entering == new_state)
        .map(|produced| produced.record_type.as_str());
    let produced = effects
        .iter()
        .map(String::as_str)
        .chain(entering)
        .map(|record_type| envelope_of(loom, record_type, &held, now))
        .collect();
    RecordStep {
        wake: wake_of(loom, &held, now),
        held,
        produced,
        moved: true,
    }
}

/// Place `arrival` and, when `may_move`, let the record take one way out.
pub(crate) fn arrive<R>(
    loom: &Defined<'_, R>,
    held: Option<Held<R>>,
    arrival: &Arrival,
    now: u64,
    may_move: bool,
) -> Result<RecordStep<R>, Unreadable>
where
    R: Stateful + Serialize + DeserializeOwned,
{
    match place(loom, held, arrival, now)? {
        Placement::Placed(held) if may_move => Ok(advance(loom, held, now)),
        Placement::Placed(held) | Placement::Seen(held) => Ok(RecordStep {
            wake: wake_of(loom, &held, now),
            held,
            produced: Vec::new(),
            moved: false,
        }),
    }
}

/// **`LOOM-step-record`.** Step one record at the time `now`.
///
/// `held` is the record and the time it entered its state, when the loom
/// holds it; `arrival` is what arrived about it, when something did. An
/// arrival is placed first ([`place`]): the record enters its entry state at
/// `now`. Then the record takes the first way out of its state that is open,
/// and at most one (`LOOM-ladder`). An arrival seen before changes nothing
/// and moves nothing (`LOOM-arrival`).
///
/// The answer is the record after, what it produced, and when it next needs
/// looking at. With neither a record nor an arrival there is nothing to
/// step, and the answer is `None`.
///
/// This function is strictly pure: the same four arguments give the same
/// answer, and nothing else is read or written.
///
/// # Errors
///
/// [`Unreadable`] when the arrival's record cannot be read; see [`place`].
pub fn step_record<R>(
    loom: &Defined<'_, R>,
    held: Option<Held<R>>,
    arrival: Option<&Arrival>,
    now: u64,
) -> Result<Option<RecordStep<R>>, Unreadable>
where
    R: Stateful + Serialize + DeserializeOwned,
{
    match (held, arrival) {
        (held, Some(arrival)) => arrive(loom, held, arrival, now, true).map(Some),
        (Some(held), None) => Ok(Some(advance(loom, held, now))),
        (None, None) => Ok(None),
    }
}
