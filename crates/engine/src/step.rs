//! The one call into the engine: `step` (decision 0013).
//!
//! **`LOOM-step`.** [`Engine::step`] is given what arrived, how each command
//! it started ended, and the time now. It returns what was produced, the
//! commands to start, an outcome for each arrival, and the time at which it
//! next needs to be called. It does no input or output and reads no
//! clock: polling upstreams, serving requests, keeping time and carrying out
//! what was produced belong to the host. It reads and writes records only
//! through the [`Store`] it was built with.
//!
//! Stepping a loom is [`step_record`] applied to each record that arrived,
//! to the record each one names, and to each record whose wake time has
//! passed. All of it, as decision 0014 writes it:
//!
//! ```c
//! void arrive(Record in, Time now) {
//!     if (store.has(in.id)) return;            // the same record again
//!
//!     in.state      = bound(in.source, in.type) or start;
//!     in.entered_at = now;
//!     store.put(in);
//!     move(&in, NULL, now);
//!
//!     Record *named = store.get(in.names);
//!     if (named) move(named, &in, now);
//! }
//! ```
//!
//! **`LOOM-arrival`.** An arrival whose ID is already held is the same
//! record again: nothing is placed, nothing is stepped, and it is shown to
//! no record.
//!
//! **`LOOM-input`.** The one place two records touch is here: an arrival is
//! routed to the record it names, which is one lookup by key, and that
//! record is stepped once with the arrival as its input. Nothing is copied
//! from one to the other.
//!
//! **`LOOM-ladder`.** A record takes at most one transition each time its
//! ways out are tried. A record that could take another at once is saved
//! with `now` as its wake time, so the step returns `now` and the host calls
//! again: a step always ends, and a chain of open ways out is walked one
//! step at a time.

use std::collections::HashSet;
use std::fmt;

use loom_core::{Envelope, Exited, Input, Stateful};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::construct::{Loom, Source, Verb};
use crate::record::{
    Arrival, RecordStep, Unreadable, Unwritable, came_back, place, step_after, step_record, taken,
    wake_of,
};
use crate::store::Store;

pub use crate::record::Started;

/// **`LOOM-exit`.** What the host says of a command it started: which one,
/// by its number, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// The command's number: the `number` of its [`Started`]. The loom
    /// handed it out and reads it back; the host only passes it on. The
    /// ending counts for the stay that started the command, and for no
    /// other.
    pub number: u64,
    /// How the command ended, as [`serve::exited`](crate::serve::exited)
    /// reads its exit: passed on status 0, failed on any other end.
    pub exited: Exited,
    /// What the command printed on its standard output. Read by `take` and
    /// `query` only; it may be empty.
    pub printed: Vec<u8>,
}

/// What the engine made of one arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The arrival is held: it was placed as a record of its own, or a
    /// record of its ID was held already and nothing happened.
    Accepted,
    /// The gate's error: the loom does not receive records of the arrival's
    /// type from its source (`LOOM-entry`), or it was sent to a state the
    /// loom does not have (`LOOM-side-channel`). Nothing is held for it.
    Refused {
        /// Why the gate refused it.
        reason: String,
    },
    /// The arrival's record is one this loom cannot read. Nothing is held
    /// for it.
    Unreadable(Unreadable),
}

/// What one step came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Stepped {
    /// The envelopes produced, as the store appended them: for each record
    /// that moved, one for each effect its way out names, then one for each
    /// record type the definition produces on entering the new state.
    pub produced: Vec<Envelope>,
    /// **`LOOM-verb`** / **`LOOM-effects`.** The commands the host is to
    /// start, in the order the records entered their states: one for each
    /// record that moved into a state with a command, or was placed in one.
    /// None is a record, and none is kept. Each has a number the store has
    /// not handed out before, which the host passes back in its [`Ended`].
    pub started: Vec<Started>,
    /// An outcome for each arrival, in the order the arrivals were given.
    pub outcomes: Vec<Outcome>,
    /// **`LOOM-gone`.** For each record that is gone in this step, the
    /// state it left, in the order the endings were given: its command
    /// ended a way with no way out written, or none open. Nothing else of
    /// it is said or kept; this is for the host's log.
    pub gone: Vec<String>,
    /// When `step` next needs to be called, in Unix milliseconds: the
    /// earliest wake time among the loom's records. `None` when no record
    /// needs looking at until something arrives.
    pub wake: Option<u64>,
}

/// Why a step failed: nothing of it after the failure is kept, and the
/// next step takes it again.
#[derive(Debug)]
pub enum StepError<E> {
    /// The store could not be read or written.
    Store(E),
    /// A record that moved cannot be written as JSON, so what it produces
    /// cannot be either.
    Unwritable(Unwritable),
}

impl<E: fmt::Display> fmt::Display for StepError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(f, "record store: {error}"),
            Self::Unwritable(unwritable) => write!(f, "{unwritable}"),
        }
    }
}

impl<E: std::error::Error> std::error::Error for StepError<E> {}

/// A loom that can be stepped: a validated definition and the store its
/// records live in.
pub struct Engine<R, S> {
    loom: Loom<R>,
    store: S,
}

impl<R, S> Engine<R, S>
where
    R: Stateful + Serialize + DeserializeOwned,
    S: Store<R>,
{
    /// The engine for `loom`, keeping its records in `store`.
    pub fn new(loom: Loom<R>, store: S) -> Self {
        Self { loom, store }
    }

    /// The loom being stepped.
    pub fn loom(&self) -> &Loom<R> {
        &self.loom
    }

    /// The store the loom's records live in.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// The store, given back.
    pub fn into_store(self) -> S {
        self.store
    }

    /// **`LOOM-step`.** Take what arrived and the time now; place and move
    /// the loom's records; return what was produced and when to wake next.
    ///
    /// Each arrival gets an outcome, in order. One of a type the loom does not
    /// consume is [`Outcome::Refused`] with the gate's error, unless it is a
    /// leaf's result that the run of its effect declares, or the failure of
    /// that effect: a declared result is received whether or not it is
    /// consumed ([`Loom::declares_result`]). A leaf's result the host
    /// binds to no state is accepted and is not held: it is the input to
    /// the record it names, and nothing more. One whose record cannot be
    /// read is [`Outcome::Unreadable`]. None costs the step the arrivals
    /// beside it (`LOOM-weave-reverify`).
    ///
    /// **`LOOM-side-channel`.** An arrival sent to a state the loom does
    /// not have ([`Arrival::state`]) is [`Outcome::Refused`] with a reason
    /// that names the state, and nothing is held for it.
    ///
    /// Any other arrival whose ID is not held already is placed as a record
    /// of its own: in the state its sender named, when it named one; else
    /// in the state the host binds its source and type to, or, posted or
    /// polled and bound to none, at the start (`LOOM-entry`, `LOOM-start`).
    /// It takes the first open way out of that state (`LOOM-ladder`). Then, when it names a
    /// held record, that record's ways out are tried once with the arrival
    /// as the input (`LOOM-input`). An arrival whose ID is held already
    /// does none of this (`LOOM-arrival`).
    ///
    /// **`LOOM-failed`. Only the host makes a failure.** The input is
    /// handed to the guards with the leaf it came from, when it came from
    /// one ([`Input`]), and `failed(effect)` holds only for the failure the
    /// leaf of that effect gave. A record of type `<effect>-failed` that was
    /// posted or polled is an ordinary record of that type: it is received
    /// as any other, by what the loom consumes and the host binds, and
    /// `failed` does not see it.
    ///
    /// **`LOOM-result-input`. A leaf's result is the input only in the stay
    /// that ran its effect.** It is shown to the record it names only while
    /// that record's present stay was begun by the way out that produced
    /// the effect envelope the result names: the envelope's ID is one of
    /// [`Held::ran`](crate::Held::ran). The ID carries the record and the
    /// stay it left to run the effect, so no time is compared. A record
    /// that has moved since, because of this result or anything else, is in
    /// another stay: a result from an earlier run of the effect, also one
    /// that turns up after the record left and came back within the same
    /// millisecond, and a repeat of a result that moved it, are accepted
    /// and shown to nothing. A bound result is held either way. A record
    /// that leaves a state and runs the same effect out of it again, all
    /// within the millisecond it entered that state, produces the same
    /// effect envelope again, under the same ID: that is one effect, not
    /// two, and its result is the input to the stay it began last.
    ///
    /// A result that opens no way out leaves the record where it was, in
    /// the same stay, and nothing about it is kept (`LOOM-input`). So the
    /// same result again, unbound and so not held, is shown again: to the
    /// same record, in the same state, with the same input. That changes
    /// nothing unless a way out also reads the time, which may have opened
    /// since. A bound result is held, so its repeat is the same record
    /// again and is shown to nothing (`LOOM-arrival`).
    ///
    /// Then every record whose wake time has passed, and that has not
    /// arrived or moved in this step, takes its first open way out, with no
    /// input.
    ///
    /// An arrival is saved as it was placed before it is moved, and what a
    /// record produced is appended to the store before the record is saved
    /// where it moved to. A host stopped between the two finds the record
    /// where it was and steps it again, which produces the same envelopes
    /// again: nothing produced is lost, and an envelope produced twice has
    /// one ID, which is made of the record's ID and the time it entered the
    /// state it left, and not of the time now.
    ///
    /// **`LOOM-verb`.** A record that enters a state with a command, by a
    /// move or by being placed, starts it: [`Stepped::started`] says which,
    /// for the host to run. Nothing is run here. The command is given a
    /// number by the store ([`Store::number`]), kept with the record as
    /// [`Held::command`](crate::Held::command) for as long as it stays: the
    /// number is the loom's, and the host only passes it back. A record
    /// that moves drops its number, and entering a state with a command
    /// takes a new one.
    ///
    /// `ended` is what the host says of each command a step started that
    /// has ended since (`LOOM-exit`). After the arrivals, each, in order, is
    /// shown to the record whose present command has its number
    /// ([`Store::commanded`]): the record takes its first open way out by
    /// [`way_out_after`](loom_core::way_out_after), and moves, produces and
    /// starts as any move does. With `run` and `query` the record is
    /// otherwise as it was.
    ///
    /// **`LOOM-query`.** With `query`, a command that passed has printed
    /// one JSON object ([`Ended::printed`]): what came back. It is handed
    /// to the ways out of the record's state for this one try, so a
    /// condition may read it, and then it is gone: nothing of it is written
    /// to the record, the store or what the step returns, and the next try,
    /// by the timer or by an arrival, has none. A command that passed and
    /// printed nothing that reads as one JSON object counts as failed. Of a
    /// command that failed nothing printed is read.
    ///
    /// **`LOOM-take`.** With `take`, a command that passed has printed the
    /// whole record ([`Ended::printed`]): it is read as an arriving record
    /// is, its state set to the one the record is in, and replaces the
    /// record, which keeps the ID it is held under and its command's
    /// number. The ways out are then tried with the record as it now
    /// stands. A
    /// command that passed and printed nothing that reads as one JSON
    /// object did not do what `take` says: it counts as failed, and the
    /// record is as it was. Of a command that failed nothing printed is
    /// read. An ending
    /// whose number no record holds, because its record has left the stay
    /// that started the command, even within the same millisecond, or is
    /// not held, is shown to nothing and changes nothing.
    ///
    /// **`LOOM-gone`.** A record told its command ended, that takes no way
    /// out, has nowhere to go: no way out is written for that ending, or
    /// none written is open (decision 0018 point 10). It is let go from
    /// the store ([`Store::forget`]): it is not held, nothing is produced
    /// or started for it, and nothing of it is kept, its ID and its
    /// command's number included. [`Stepped::gone`] names the state it
    /// left. Only such a record is gone: one in a state with no command
    /// and no way out is held there.
    ///
    /// `arrivals` may be empty: that is a timer.
    ///
    /// # Errors
    ///
    /// [`StepError::Store`], the store's error, when it could not be read
    /// or written. [`StepError::Unwritable`] when a record that moved
    /// cannot be written as JSON: nothing of that record is saved or
    /// appended, and an arrival that cannot be written is not held. What
    /// was saved before the failure stays saved; the rest is as it was, and
    /// the next step takes it again.
    pub fn step(
        &mut self,
        arrivals: &[Arrival],
        ended: &[Ended],
        now: u64,
    ) -> Result<Stepped, StepError<S::Error>> {
        let loom = self.loom.defined();
        let consumes = &self.loom.manifest().consumes;
        let mut produced = Vec::new();
        let mut started = Vec::new();
        let mut outcomes = Vec::with_capacity(arrivals.len());
        let mut gone = Vec::new();
        // The records that arrived, moved, or were told their command
        // ended in this step: the timer does not try them again.
        let mut stepped: HashSet<String> = HashSet::new();

        for arrival in arrivals {
            let envelope = &arrival.envelope;
            let record_type = &envelope.envelope_type;
            let declared_result = match &arrival.source {
                Source::Leaf(effect) => self.loom.declares_result(effect, record_type),
                Source::Posted | Source::Upstream(_) => false,
            };
            if !declared_result && !consumes.contains(record_type) {
                outcomes.push(Outcome::Refused {
                    reason: format!(
                        "this loom does not consume {record_type:?} records: it consumes {consumes:?}"
                    ),
                });
                continue;
            }
            // A state the sender names is placed in only when the loom has
            // it; else the arrival is refused, and nothing is held.
            if let Some(named) = &arrival.state
                && !self.loom.states().contains(named)
            {
                outcomes.push(Outcome::Refused {
                    reason: format!("{named:?} is not a state the loom has"),
                });
                continue;
            }
            if self.store.holds(&envelope.id).map_err(StepError::Store)? {
                outcomes.push(Outcome::Accepted);
                continue;
            }
            // Sent to a state, a record is placed there. Bound to no state,
            // a posted or polled record is placed at the start, and a
            // leaf's result is not placed.
            let state = match &arrival.state {
                Some(named) => Some(named.as_str()),
                None => loom.entry_state(&arrival.source, record_type),
            };
            let from_leaf = matches!(arrival.source, Source::Leaf(_));
            let named = self.store.named(envelope).map_err(StepError::Store)?;
            // A leaf's result is the input only within the stay that ran
            // its effect: the stay whose entering produced the effect
            // envelope it names. One that comes after the record has moved,
            // a repeat or a result from an earlier stay, is shown to nothing.
            let names = named.as_ref().map(|held| held.id().to_string());
            let input_to = named.filter(|held| {
                !from_leaf || envelope.depends_on.iter().any(|id| held.ran.contains(id))
            });

            if let Some(state) = state {
                let names = names.as_deref();
                // Placed twice, which is reading it twice: once to be saved
                // and once to be stepped.
                let placed = || place(envelope, state, names, now);
                let (mut as_placed, mut held) = match (placed(), placed()) {
                    (Ok(as_placed), Ok(held)) => (as_placed, held),
                    (Err(unreadable), _) | (_, Err(unreadable)) => {
                        outcomes.push(Outcome::Unreadable(unreadable));
                        continue;
                    }
                };
                stepped.insert(envelope.id.clone());
                // Being placed is entering: an entry state with a command
                // starts it, whether or not the record moves on at once.
                let began = Started::of(&loom, state, &as_placed).map_err(StepError::Unwritable)?;
                if let Some(mut began) = began {
                    began.number = self.store.number().map_err(StepError::Store)?;
                    as_placed.command = Some(began.number);
                    held.command = Some(began.number);
                    started.push(began);
                }
                // Held from here, as it was placed: stopped after this, the
                // host finds the record in its entry state, entered at `now`.
                // Stepped before it is saved, so a record that cannot be
                // written is not held either.
                let step = step_record(&loom, held, None, now).map_err(StepError::Unwritable)?;
                let wake = wake_of(&loom, &as_placed, now);
                self.store.save(as_placed, wake).map_err(StepError::Store)?;
                if step.moved {
                    let (envelopes, began) =
                        append_and_save(&mut self.store, step).map_err(StepError::Store)?;
                    produced.extend(envelopes);
                    started.extend(began);
                }
            }

            if let Some(named) = input_to {
                // Which leaf gave it is said by where it came from, and by
                // nothing it carries: only the host makes a failure.
                let input = match &arrival.source {
                    Source::Leaf(effect) => Input::from_leaf(envelope, effect),
                    Source::Posted | Source::Upstream(_) => Input::new(envelope),
                };
                let step =
                    step_record(&loom, named, Some(input), now).map_err(StepError::Unwritable)?;
                // A record no input moved is as it was: there is nothing to
                // save.
                if step.moved {
                    stepped.insert(step.held.id().to_string());
                    let (envelopes, began) =
                        append_and_save(&mut self.store, step).map_err(StepError::Store)?;
                    produced.extend(envelopes);
                    started.extend(began);
                }
            }
            outcomes.push(Outcome::Accepted);
        }

        for end in ended {
            // An ending counts only for the stay that started the command:
            // a record that has left it dropped the number, so no record is
            // found, and the ending is shown to nothing.
            let Some(mut held) = self.store.commanded(end.number).map_err(StepError::Store)? else {
                continue;
            };
            stepped.insert(held.id().to_string());
            let mut exited = end.exited;
            let verb = loom
                .commands
                .iter()
                .find(|command| command.state == held.record().state())
                .map(|command| command.verb);
            let mut replaced = false;
            // What a `query` brought back, for this one try only.
            let mut brought = None;
            if exited == Exited::Passed {
                match verb {
                    Some(Verb::Take) => match taken(&held, &end.printed) {
                        Some(record) => {
                            held.envelope.record = record;
                            replaced = true;
                        }
                        None => exited = Exited::Failed,
                    },
                    Some(Verb::Query) => match came_back(&end.printed) {
                        Some(json) => brought = Some(json),
                        None => exited = Exited::Failed,
                    },
                    Some(Verb::Run) | None => {}
                }
            }
            let step = step_after(&loom, held, exited, brought.as_ref(), now)
                .map_err(StepError::Unwritable)?;
            // Nowhere to go: the record is let go, and nothing of it is
            // kept, the record `take` printed included.
            if step.gone {
                self.store
                    .forget(step.held.id())
                    .map_err(StepError::Store)?;
                gone.push(step.held.record().state().to_string());
                continue;
            }
            // A record no exit moved or replaced is as it was: there is
            // nothing to save.
            if step.moved || replaced {
                let (envelopes, began) =
                    append_and_save(&mut self.store, step).map_err(StepError::Store)?;
                produced.extend(envelopes);
                started.extend(began);
            }
        }

        for held in self.store.due(now).map_err(StepError::Store)? {
            if stepped.contains(held.id()) {
                continue;
            }
            let (envelopes, began) = append_and_save(
                &mut self.store,
                step_record(&loom, held, None, now).map_err(StepError::Unwritable)?,
            )
            .map_err(StepError::Store)?;
            produced.extend(envelopes);
            started.extend(began);
        }

        Ok(Stepped {
            produced,
            started,
            outcomes,
            gone,
            wake: self.store.next_wake().map_err(StepError::Store)?,
        })
    }
}

/// Give the command `step` started, if any, a number from `store`, kept on
/// the record too; append what it produced to `store`, then save its record
/// with its wake time. Replies with the envelopes as they were appended,
/// and the command the step started, which is not appended.
fn append_and_save<R, S: Store<R>>(
    store: &mut S,
    mut step: RecordStep<R>,
) -> Result<(Vec<Envelope>, Option<Started>), S::Error> {
    if let Some(started) = &mut step.started {
        started.number = store.number()?;
        step.held.command = Some(started.number);
    }
    let produced = if step.produced.is_empty() {
        Vec::new()
    } else {
        store.append(step.produced)?
    };
    store.save(step.held, step.wake)?;
    Ok((produced, step.started))
}
