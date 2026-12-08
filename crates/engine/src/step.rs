//! The one call into the engine: `step` (decision 0013).
//!
//! **`LOOM-step`.** [`Engine::step`] is given what arrived and the time now.
//! It answers what was produced, an answer for each arrival, and the time at
//! which it next needs to be called. It does no input or output and reads no
//! clock: polling upstreams, serving requests, keeping time and carrying out
//! what was produced belong to the host. It reads and writes records only
//! through the [`Store`] it was built with.
//!
//! Stepping a loom is [`step_record`](crate::record::step_record) applied to each record that has
//! something arriving or whose wake time has passed. Records do not interact
//! (decision 0009), so nothing else is needed.
//!
//! **`LOOM-ladder`.** A record takes at most one transition in a step. A
//! record that could take another at once is saved with `now` as its wake
//! time, so the step answers `now` and the host calls again: a step always
//! ends, and a chain of open ways out is walked one step at a time.

use std::collections::HashSet;

use loom_core::{Envelope, Stateful};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::construct::Loom;
use crate::record::{Arrival, RecordStep, Unreadable, advance, arrive};
use crate::store::Store;

/// The engine's answer to one arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The arrival was placed, or had been placed before.
    Accepted,
    /// The gate's error: the loom does not consume records of the arrival's
    /// type. Nothing is held for it.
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
    /// An answer for each arrival, in the order the arrivals were given.
    pub answers: Vec<Answer>,
    /// When `step` next needs to be called, in Unix milliseconds: the
    /// earliest wake time among the loom's records. `None` when no record
    /// needs looking at until something arrives.
    pub wake: Option<u64>,
}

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
    /// the loom's records; answer what was produced and when to wake next.
    ///
    /// Each arrival is answered, in order. One of a type the loom does not
    /// consume is [`Answer::Refused`] with the gate's error; one whose
    /// record cannot be read is [`Answer::Unreadable`]; neither costs the
    /// step the arrivals beside it (`LOOM-weave-reverify`). Any other is
    /// placed on the record it is about, or as a new record (`LOOM-entry`),
    /// and that record takes the first open way out of its state
    /// (`LOOM-ladder`). Then every record whose wake time has passed, and
    /// that nothing arrived for, takes its first open way out.
    ///
    /// No record takes more than one transition in a step: a second arrival
    /// about a record already stepped is placed, and the record moves on
    /// the next step.
    ///
    /// What a record produced is appended to the store before the record is
    /// saved. A host stopped between the two finds the record where it was
    /// and steps it again, which produces the same envelopes again: nothing
    /// produced is lost, and an envelope produced twice has one ID.
    ///
    /// `arrivals` may be empty: that is a timer.
    ///
    /// # Errors
    ///
    /// The store's error, when it could not be read or written. What was
    /// saved before the failure stays saved; the rest is as it was, and the
    /// next step takes it again.
    pub fn step(&mut self, arrivals: &[Arrival], now: u64) -> Result<Stepped, S::Error> {
        let loom = self.loom.defined();
        let consumes = &self.loom.manifest().consumes;
        let mut produced = Vec::new();
        let mut answers = Vec::with_capacity(arrivals.len());
        // The records stepped so far: each has had its one try.
        let mut stepped: HashSet<String> = HashSet::new();

        for arrival in arrivals {
            let record_type = &arrival.envelope.envelope_type;
            if !consumes.contains(record_type) {
                answers.push(Answer::Refused {
                    reason: format!("no transition from {record_type:?} on event {record_type:?}"),
                });
                continue;
            }
            let held = self.store.about(&arrival.envelope)?;
            let first = !held
                .as_ref()
                .is_some_and(|held| stepped.contains(held.id()));
            // What `step_record` does with an arrival; a record already
            // stepped is placed and not moved again.
            match arrive(&loom, held, arrival, now, first) {
                Ok(step) => {
                    stepped.insert(step.held.id().to_string());
                    produced.extend(kept(&mut self.store, step)?);
                    answers.push(Answer::Accepted);
                }
                Err(unreadable) => answers.push(Answer::Unreadable(unreadable)),
            }
        }

        for held in self.store.due(now)? {
            if stepped.contains(held.id()) {
                continue;
            }
            produced.extend(kept(&mut self.store, advance(&loom, held, now))?);
        }

        Ok(Stepped {
            produced,
            answers,
            wake: self.store.next_wake()?,
        })
    }
}

/// Append what `step` produced to `store`, then save its record with its
/// wake time. Answers with the envelopes as they were appended.
fn kept<R, S: Store<R>>(store: &mut S, step: RecordStep<R>) -> Result<Vec<Envelope>, S::Error> {
    let produced = if step.produced.is_empty() {
        Vec::new()
    } else {
        store.append(step.produced)?
    };
    store.save(step.held, step.wake)?;
    Ok(produced)
}
