//! The one call into the engine: `step` (decision 0013).
//!
//! **`STOL-step`.** [`Engine::step`] is given what arrived, how each command
//! it started ended, and the time now. It returns the commands to start, an
//! outcome for each arrival, and the time at which it next needs to be
//! called. It does no input or output and reads no clock: serving
//! requests, keeping time and running commands belong to the host.
//! **`STOL-no-produce`.** Nothing is produced. It reads and writes records only
//! through the [`Store`] it was built with.
//!
//! Stepping a stol is [`step_record`] applied to each record that arrived,
//! and to each record whose wake time has passed. All of it, as decision 0014 writes it:
//!
//! ```c
//! void arrive(Record in, Time now) {
//!     in.state      = sent_to or start;
//!     in.entered_at = now;
//!     id = store.put(in);                      // the store hands out the ID
//!     move(&in, NULL, now);
//! }
//! ```
//!
//! **`STOL-arrival`.** The engine reads nothing of the post a record
//! came in (decision 0019, point 3): every arrival it is given is a record
//! of its own, held under an ID the store hands out. A record sent twice is
//! dropped by the host before `step` (R16).
//!
//! **`STOL-entry`.** An arrival is placed as a record of its own, and
//! nothing else happens because it arrived: no held record is stepped
//! because another names it (decision 0019).
//!
//! **`STOL-ladder`.** A record takes at most one transition each time its
//! ways out are tried. A record that could take another at once is saved
//! with `now` as its wake time, so the step returns `now` and the host calls
//! again: a step always ends, and a chain of open ways out is walked one
//! step at a time.

use std::collections::HashSet;
use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use stol_core::{Exited, Opened};

use crate::carry::{self, Carried, Carry};
use crate::construct::{Line, Stol, Verb};
use crate::record::{
    Arrival, Entry, Held, RecordStep, Unreadable, Unwritable, came_back, merged, place, step_after,
    step_record, taken, wake_of,
};
use crate::store::Store;

pub use crate::record::Started;

/// **`STOL-exit`.** What the host says of a command it started: which one,
/// by its number, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// The command's number: the `number` of its [`Started`]. The stol
    /// handed it out and reads it back; the host only passes it on. The
    /// ending counts for the stay that started the command, and for no
    /// other.
    pub number: u64,
    /// How the command ended, as the host's `serve::exited`
    /// reads its exit: completed on status 0, failed on any other end.
    pub exited: Exited,
    /// What the command printed on its standard output. Read by `take` and
    /// `query` only; it may be empty.
    pub printed: Vec<u8>,
    /// What the host says of how the command ended, for the record's log:
    /// nothing of it moves a record.
    pub ending: Ending,
}

/// What a host says of how a command ended, for the record's log
/// (decisions 0024 and 0025, point 5). The engine has no stderr and keeps
/// no time limit: what it knows of these, it is told. [`Ending::default`]
/// says nothing: no exit, no stderr, not cut, not timed out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ending {
    /// The command's exit status, when it exited with one.
    pub exit: Option<i32>,
    /// The kept end of what the command wrote on its stderr, as the host
    /// cut it ([`Ending::stderr`]); none when the host has none to say.
    pub stderr: Option<String>,
    /// Whether the command wrote more on its stderr than was kept.
    pub cut: bool,
    /// Whether the host killed the command at its time limit: the log
    /// says `TimedOut` where the way out taken is the one for `Failed`.
    pub timed_out: bool,
}

impl Ending {
    /// The same ending, with the end of `stderr` kept, `keep` bytes at
    /// most, cut as the host's events cut it ([`kept_end`]): the log and
    /// the events say the same thing.
    #[must_use]
    pub fn stderr(mut self, stderr: &[u8], keep: usize) -> Self {
        self.stderr = Some(kept_end(stderr, keep));
        self.cut = stderr.len() > keep;
        self
    }
}

/// What a stderr that was cut starts with (decision 0025, point 5: "an
/// entry that was cut says so").
pub const CUT: &str = "[cut]\n";

/// The end of `stderr` that is kept, `keep` bytes at most, as text, its
/// trailing white space trimmed. When more was written, the kept end starts
/// with [`CUT`], and a character cut in two is dropped (decision 0025,
/// point 5).
#[must_use]
pub fn kept_end(stderr: &[u8], keep: usize) -> String {
    let from = stderr.len().saturating_sub(keep);
    let mut tail = stderr.get(from..).unwrap_or_default();
    if from == 0 {
        return String::from_utf8_lossy(tail).trim_end().to_string();
    }
    // A byte that continues a character begins `10`.
    while let Some((first, rest)) = tail.split_first()
        && first & 0b1100_0000 == 0b1000_0000
    {
        tail = rest;
    }
    format!("{CUT}{}", String::from_utf8_lossy(tail).trim_end())
}

/// What the engine made of one arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The arrival is held: it was placed as a record of its own, under the
    /// ID the store handed out, which this carries for the host to tell the
    /// sender.
    Accepted(String),
    /// The gate's error: the arrival was sent to a state the stol does not
    /// have (`STOL-side-channel`). Nothing is held for it.
    Refused {
        /// Why the gate refused it.
        reason: String,
    },
    /// The arrival's record is one this stol cannot read. Nothing is held
    /// for it.
    Unreadable(Unreadable),
}

/// Why something happened to a record, as one reason (decision 0025): what
/// a host says beside each event. Written on the wire as the variant's name,
/// `"Completed"`, `"TimedOut"` and so on.
///
/// A move's reason is one of `Completed`, `Failed`, `TimedOut`, `When`,
/// `Otherwise` and `After`; `Posted` and `Refused` are an arrival's,
/// `Gone` is a record's that is let go, `Patched` is a patch's in the
/// record's log, and `Deleted` is a record's that was deleted (decision
/// 0044).
///
/// A command's time limit is the host's to keep, and the host reports a
/// command that ran out of time as [`Exited::Failed`]. A host that knows
/// the command it ended ran out of time says so in [`Ending::timed_out`],
/// and the engine says `TimedOut` in place of the `Failed` of that
/// record's move, in [`Stepped::moved`] and in the record's log alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    /// A record arrived and is held.
    Posted,
    /// A record arrived and was refused.
    Refused,
    /// The state's command completed, and a way out after it was taken.
    /// Written `completed` in weavecode.
    Completed,
    /// The state's command failed, and a way out after it was taken.
    Failed,
    /// The state's command ran out of time: said of a move when the host
    /// told the engine so.
    TimedOut,
    /// A way out written `when` was taken: its condition held.
    When,
    /// A way out with no condition, written `otherwise`, was taken.
    Otherwise,
    /// A timeout, written `after`, was taken.
    After,
    /// The record's command ended with no way out open, and it is let go.
    Gone,
    /// A patch was laid over the record (`PATCH /records/{id}`): said in
    /// the record's log, and of no move.
    Patched,
    /// The record was deleted (`DELETE /records/{id}`): it is gone, and
    /// was not let go by a command's ending.
    Deleted,
}

impl From<Opened> for Reason {
    fn from(opened: Opened) -> Self {
        match opened {
            Opened::Completed => Self::Completed,
            Opened::Failed => Self::Failed,
            Opened::When => Self::When,
            Opened::Otherwise => Self::Otherwise,
            Opened::After => Self::After,
        }
    }
}

/// One move a step made (decision 0025): a record took a way out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The ID the record is held under.
    pub id: String,
    /// The state it left.
    pub from: String,
    /// The state it entered.
    pub to: String,
    /// Why the way out was open, as the record's log says it: `TimedOut`
    /// for the way out after `Failed` when the host said its command ran
    /// out of time ([`Ending::timed_out`]); never a reason that is not a
    /// move's.
    pub reason: Reason,
    /// The fields `says.trace` names that the record has, as it stands
    /// after the move: after a `take` (decision 0039, point 7; decision
    /// 0046, point 9). Empty when it names none.
    pub record: Carried,
    /// What the way out says, when it says something (decision 0046).
    pub said: Option<Said>,
}

/// **`STOL-say`.** What a way out said when a record took it (decision
/// 0046, point 10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// The name, as `says` defines it.
    pub name: String,
    /// The fields the name is said with that the record has, as it stands
    /// after the move. Empty when it names none.
    pub record: Carried,
}

/// **`STOL-gone`.** A record a step let go (decision 0025).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gone {
    /// The ID the record was held under. It is not held any longer.
    pub id: String,
    /// The state it left.
    pub from: String,
    /// Why it is gone: [`Reason::Gone`] for a record let go, its command
    /// ended with no way out open; [`Reason::Deleted`] for one deleted.
    pub reason: Reason,
    /// The fields the weave names at its top that the record had as it was
    /// let go, after a `take` (decision 0039).
    pub record: Carried,
}

/// An ending a step showed to a record: the command's number, and the
/// fields the weave names at its top that the record has as the step
/// left it, after a `take`, so the event that says the command ended
/// carries them (decision 0039, point 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The command's number, as its [`Ended`] said it.
    pub number: u64,
    /// The named fields of its record, as the step left it.
    pub record: Carried,
}

/// What one step came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Stepped {
    /// **`STOL-verb`** / **`STOL-effects`.** The commands the host is to
    /// start, in the order the records entered their states: one for each
    /// record that moved into a state with a command, or was placed in one.
    /// None is a record, and none is kept. Each has a number the store has
    /// not handed out before, which the host passes back in its [`Ended`].
    pub started: Vec<Started>,
    /// An outcome for each arrival, in the order the arrivals were given.
    pub outcomes: Vec<Outcome>,
    /// Every move the step made, in the order it made them: an arrival's
    /// first move, then each move after a command ended, then each move of
    /// a record whose wake time had passed (decision 0025).
    pub moved: Vec<Moved>,
    /// **`STOL-gone`.** For each record that is gone in this step, its ID
    /// and the state it left, in the order the endings were given: its
    /// command ended a way with no way out written, or none open. Nothing
    /// else of it is said or kept.
    pub gone: Vec<Gone>,
    /// Each ending shown to a record, in the order the endings were given,
    /// with the named fields of its record as the step left it. An ending
    /// shown to nothing is not here.
    pub shown: Vec<Shown>,
    /// When `step` next needs to be called, in Unix milliseconds: the
    /// earliest wake time among the stol's records. `None` when no record
    /// needs looking at until something arrives.
    pub wake: Option<u64>,
}

/// Why a step failed: nothing of it after the failure is kept, and the
/// next step takes it again.
#[derive(Debug)]
pub enum StepError<E> {
    /// The store could not be read or written.
    Store(E),
    /// A record that moved cannot be written as JSON, so the command of the
    /// state it entered cannot be handed it.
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

/// A stol that can be stepped: a validated weave and the store its
/// records live in.
pub struct Engine<R, S> {
    stol: Stol<R>,
    store: S,
}

impl<R, S> Engine<R, S>
where
    R: Serialize + DeserializeOwned,
    S: Store<R>,
{
    /// The engine for `stol`, keeping its records in `store`.
    pub fn new(stol: Stol<R>, store: S) -> Self {
        Self { stol, store }
    }

    /// The stol being stepped.
    pub fn stol(&self) -> &Stol<R> {
        &self.stol
    }

    /// The store the stol's records live in.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// The store, to change what a host keeps beside the records in it.
    pub fn store_mut(&mut self) -> &mut S {
        &mut self.store
    }

    /// The store, given back.
    pub fn into_store(self) -> S {
        self.store
    }

    /// **`STOL-step`.** Take what arrived and the time now; place and move
    /// the stol's records; return the commands to start and when to wake
    /// next.
    ///
    /// Each arrival gets an outcome, in order. One whose record cannot be
    /// read is [`Outcome::Unreadable`]. None costs the step the arrivals
    /// beside it (`STOL-weave-reverify`).
    ///
    /// **`STOL-side-channel`.** An arrival sent to a state the stol does
    /// not have ([`Arrival::state`]) is [`Outcome::Refused`] with a reason
    /// that names the state, and nothing is held for it.
    ///
    /// Any other arrival is placed as a record of its own, under an ID the
    /// store hands out ([`Store::id`]): in the state its sender named, when
    /// it named one; else at the start (`STOL-entry`, `STOL-start`). It
    /// takes the first open way out of that state (`STOL-ladder`), and
    /// nothing else happens because it arrived. Nothing is read to know it
    /// arrived before: that is the host's (`STOL-arrival`).
    ///
    /// Then every record whose wake time has passed, and that has not
    /// arrived or moved in this step, takes its first open way out.
    ///
    /// An arrival is saved as it was placed before it is moved. A host
    /// stopped between the two finds the record where it was placed and
    /// steps it again.
    ///
    /// **`STOL-verb`.** A record that enters a state with a command, by a
    /// move or by being placed, starts it: [`Stepped::started`] says which,
    /// for the host to run. Nothing is run here. The command is given a
    /// number by the store ([`Store::number`]), kept with the record as
    /// [`Held::command`](crate::Held::command) for as long as it stays: the
    /// number is the stol's, and the host only passes it back. A record
    /// that moves drops its number, and entering a state with a command
    /// takes a new one.
    ///
    /// `ended` is what the host says of each command a step started that
    /// has ended since (`STOL-exit`). After the arrivals, each, in order, is
    /// shown to the record whose present command has its number
    /// ([`Store::commanded`]): the record takes its first open way out by
    /// [`way_out_after`](stol_core::way_out_after), and moves and starts as
    /// any move does. With `run` and `query` the record is
    /// otherwise as it was.
    ///
    /// **`STOL-query`.** With `query`, a command that completed has printed
    /// one JSON object ([`Ended::printed`]): what came back. It is handed
    /// to the ways out of the record's state for this one try, so a
    /// condition may read it, and then it is gone: nothing of it is written
    /// to the record, the store or what the step returns, and the next try,
    /// by the timer or by an arrival, has none. A command that completed and
    /// printed nothing that reads as one JSON object counts as failed. Of a
    /// command that failed nothing printed is read.
    ///
    /// **`STOL-take`.** With `take`, a command that completed has printed the
    /// whole record ([`Ended::printed`]): it is read as an arriving record
    /// is, and replaces the record, which keeps the ID it is held under,
    /// the state it is in and its command's number: what a command prints
    /// cannot move a record (decision 0025, point 8). The ways out are then tried with the record as it now
    /// stands. A
    /// command that completed and printed nothing that reads as one JSON
    /// object did not do what `take` says: it counts as failed, and the
    /// record is as it was. Of a command that failed nothing printed is
    /// read. An ending
    /// whose number no record holds, because its record has left the stay
    /// that started the command, even within the same millisecond, or is
    /// not held, is shown to nothing and changes nothing.
    ///
    /// **`STOL-gone`.** A record told its command ended, that takes no way
    /// out, has nowhere to go: no way out is written for that ending, or
    /// none written is open (decision 0018 point 10). It is let go from
    /// the store ([`Store::forget`]): it is not held, nothing is started
    /// for it, and nothing of it is kept, its ID and its
    /// command's number included. [`Stepped::gone`] names it and the state
    /// it left. Only such a record is gone: one in a state with no command
    /// and no way out is held there.
    ///
    /// Every move a record makes, by its arrival, after its command, or by
    /// the timer, is said in [`Stepped::moved`] with why its way out was
    /// open (decision 0025). Being placed is not a move, and neither is a
    /// `take` that replaced a record that stays.
    ///
    /// **The record's log** (decisions 0024 and 0025, points 5 and 6).
    /// Being placed and every move are also written, in order, in the log
    /// of the record ([`Held::log`](crate::Held::log)), each with the time
    /// of the step: being placed as `Posted` with no `from`, a move with
    /// its `from`, `to` and reason. A move after a command ended also
    /// carries that command's line and what the host said of its ending
    /// ([`Ended::ending`]): its exit, the kept end of its stderr and
    /// whether that was cut; and `TimedOut` in place of `Failed` when the
    /// host killed it at its limit. A record let go takes its log with it.
    ///
    /// `arrivals` may be empty: that is a timer.
    ///
    /// # Errors
    ///
    /// [`StepError::Store`], the store's error, when it could not be read
    /// or written. [`StepError::Unwritable`] when a record that moved
    /// cannot be written as JSON: nothing of that record is saved, and an
    /// arrival that cannot be written is not held. What
    /// was saved before the failure stays saved; the rest is as it was, and
    /// the next step takes it again.
    pub fn step(
        &mut self,
        arrivals: &[Arrival],
        ended: &[Ended],
        now: u64,
    ) -> Result<Stepped, StepError<S::Error>> {
        let stol = self.stol.defined();
        let mut started = Vec::new();
        let mut outcomes = Vec::with_capacity(arrivals.len());
        let mut gone = Vec::new();
        let mut moved = Vec::new();
        let mut shown = Vec::new();
        // The records that arrived, moved, or were told their command
        // ended in this step: the timer does not try them again.
        let mut stepped: HashSet<String> = HashSet::new();

        for arrival in arrivals {
            // A state the sender names is placed in only when the stol has
            // it; else the arrival is refused, and nothing is held.
            if let Some(named) = &arrival.state
                && !self.stol.states().contains(named)
            {
                outcomes.push(Outcome::Refused {
                    reason: no_such_state(named),
                });
                continue;
            }
            // Sent to a state, a record is placed there; sent to none, it is
            // placed at the start.
            let state = arrival.state.as_deref().unwrap_or(self.stol.start());
            // Placed twice, which is reading it twice: once to be saved
            // and once to be stepped.
            let placed = || place::<R>(&arrival.record);
            let (as_placed, held) = match (placed(), placed()) {
                (Ok(as_placed), Ok(held)) => (as_placed, held),
                (Err(unreadable), _) | (_, Err(unreadable)) => {
                    outcomes.push(Outcome::Unreadable(unreadable));
                    continue;
                }
            };
            let id = self.store.id().map_err(StepError::Store)?;
            let mut as_placed = Held::new(id.clone(), state, as_placed, now);
            let mut held = Held::new(id.clone(), state, held, now);
            // Being placed is the log's first entry, on both: the one
            // saved as placed, and the one stepped and saved after it.
            as_placed.log.push(Entry::posted(state, now));
            held.log.push(Entry::posted(state, now));
            stepped.insert(id.clone());
            // Being placed is entering: an entry state with a command
            // starts it, whether or not the record moves on at once.
            let began = Started::of(&stol, state, &as_placed).map_err(StepError::Unwritable)?;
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
            let mut step = step_record(&stol, held, now).map_err(StepError::Unwritable)?;
            let wake = wake_of(&stol, &as_placed, now);
            self.store.save(as_placed, wake).map_err(StepError::Store)?;
            if step.moved {
                moved.extend(Moved::logged(state, &mut step, stol.carry, now, None));
                started.extend(save(&mut self.store, step).map_err(StepError::Store)?);
            }
            outcomes.push(Outcome::Accepted(id));
        }

        for end in ended {
            // An ending counts only for the stay that started the command:
            // a record that has left it dropped the number, so no record is
            // found, and the ending is shown to nothing.
            let Some(mut held) = self.store.commanded(end.number).map_err(StepError::Store)? else {
                continue;
            };
            stepped.insert(held.id().to_string());
            let from = held.state.clone();
            let mut exited = end.exited;
            let command = stol
                .commands
                .iter()
                .find(|command| command.state == held.state);
            let verb = command.map(|command| command.verb);
            let line = command.map(|command| written(&command.line));
            let mut replaced = false;
            // What a `query` brought back, for this one try only.
            let mut brought = None;
            if exited == Exited::Completed {
                match verb {
                    Some(Verb::Take) => match taken(&end.printed) {
                        Some(record) => {
                            held.record = record;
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
            let mut step = step_after(&stol, held, exited, brought.as_ref(), now)
                .map_err(StepError::Unwritable)?;
            let record = stol.carry.of(step.held.record(), &[]);
            shown.push(Shown {
                number: end.number,
                record: record.clone(),
            });
            // Nowhere to go: the record is let go, and nothing of it is
            // kept, the record `take` printed and its log included: the log
            // goes when the record goes (decision 0024).
            if step.gone {
                self.store
                    .forget(step.held.id())
                    .map_err(StepError::Store)?;
                gone.push(Gone {
                    id: step.held.id().to_string(),
                    from,
                    reason: Reason::Gone,
                    record,
                });
                continue;
            }
            let ran = Ran {
                line,
                ending: &end.ending,
            };
            moved.extend(Moved::logged(&from, &mut step, stol.carry, now, Some(ran)));
            // A record no exit moved or replaced is as it was: there is
            // nothing to save.
            if step.moved || replaced {
                started.extend(save(&mut self.store, step).map_err(StepError::Store)?);
            }
        }

        for held in self.store.due(now).map_err(StepError::Store)? {
            if stepped.contains(held.id()) {
                continue;
            }
            let from = held.state.clone();
            let mut step = step_record(&stol, held, now).map_err(StepError::Unwritable)?;
            moved.extend(Moved::logged(&from, &mut step, stol.carry, now, None));
            started.extend(save(&mut self.store, step).map_err(StepError::Store)?);
        }

        Ok(Stepped {
            started,
            outcomes,
            moved,
            gone,
            shown,
            wake: self.store.next_wake().map_err(StepError::Store)?,
        })
    }

    /// **`STOL-patch`.** Lay `patch` over the record `held`, a record this
    /// engine's store holds, as a JSON Merge Patch (RFC 7396), and try the
    /// ways out of its state again at the time `now`, with the record as
    /// it now is (decision 0044).
    ///
    /// A patch changes fields and nothing beside the record: the ID it is
    /// held under, the state it is in and since when stay as they were. The
    /// record reaches another state only by a way out the weave writes,
    /// which this takes when one is open now: the first, and at most one
    /// (`STOL-ladder`), as any step does, starting the command of a state
    /// it enters (`STOL-verb`). No other record is looked at.
    ///
    /// The record's log gains an entry for the patch
    /// ([`Reason::Patched`]), and one for the move when there is one. The
    /// record is saved, moved or not.
    ///
    /// The inner error is a record that, patched, is not one this stol can
    /// read: nothing is changed.
    ///
    /// # Errors
    ///
    /// As [`Engine::step`].
    pub fn patch(
        &mut self,
        mut held: Held<R>,
        patch: &serde_json::Map<String, serde_json::Value>,
        now: u64,
    ) -> Result<Result<Stepped, Unreadable>, StepError<S::Error>> {
        let stol = self.stol.defined();
        let before = serde_json::to_value(held.record()).map_err(|error| {
            StepError::Unwritable(Unwritable {
                record: held.id().to_string(),
                cause: error.to_string(),
            })
        })?;
        held.record = match place::<R>(&merged(before, patch)) {
            Ok(record) => record,
            Err(unreadable) => return Ok(Err(unreadable)),
        };
        let from = held.state.clone();
        held.log.push(Entry::patched(&from, now));
        let mut step = step_record(&stol, held, now).map_err(StepError::Unwritable)?;
        let moved = Moved::logged(&from, &mut step, stol.carry, now, None);
        let started = save(&mut self.store, step).map_err(StepError::Store)?;
        Ok(Ok(Stepped {
            started: started.into_iter().collect(),
            moved: moved.into_iter().collect(),
            ..self.nothing_else()?
        }))
    }

    /// **`STOL-delete`.** The record `held`, a record this engine's store
    /// holds, is no longer held (decision 0044): it is forgotten as a
    /// record let go is ([`Store::forget`]), its log with it, and
    /// [`Stepped::gone`] names it, with [`Reason::Deleted`].
    ///
    /// # Errors
    ///
    /// [`StepError::Store`] when the store could not let it go.
    pub fn delete(&mut self, held: &Held<R>) -> Result<Stepped, StepError<S::Error>> {
        self.store.forget(held.id()).map_err(StepError::Store)?;
        let gone = Gone {
            id: held.id().to_string(),
            from: held.state.clone(),
            reason: Reason::Deleted,
            record: self.stol.defined().carry.of(held.record(), &[]),
        };
        Ok(Stepped {
            gone: vec![gone],
            ..self.nothing_else()?
        })
    }

    /// A step that did nothing, with when the stol next needs stepping.
    fn nothing_else(&self) -> Result<Stepped, StepError<S::Error>> {
        Ok(Stepped {
            started: Vec::new(),
            outcomes: Vec::new(),
            moved: Vec::new(),
            gone: Vec::new(),
            shown: Vec::new(),
            wake: self.store.next_wake().map_err(StepError::Store)?,
        })
    }
}

/// **`STOL-side-channel`.** Why a state named from outside is refused when
/// the stol has no such state: said of a post sent to it, and of a list of
/// records asked for by it.
#[must_use]
pub fn no_such_state(named: &str) -> String {
    format!("{named:?} is not a state the stol has")
}

/// The command whose ending a move came after: its line as written, when
/// the state left has one, and what the host said of how it ended.
struct Ran<'a> {
    line: Option<String>,
    ending: &'a Ending,
}

impl Moved {
    /// The move `step` made out of `from` at `now`, when it made one, also
    /// written in the log of the record it moved (decision 0025, point 6),
    /// with the command it came after, when it `ran` one. It carries what
    /// `carry` names of the record as it stands after the move, and the
    /// way out's `say` (decision 0046).
    fn logged<R: Serialize>(
        from: &str,
        step: &mut RecordStep<R>,
        carry: &Carry,
        now: u64,
        ran: Option<Ran<'_>>,
    ) -> Option<Self> {
        let mut reason = Reason::from(step.reason?);
        // The way out after `Failed`, taken because the host killed the
        // command at its limit: the move and its entry say `TimedOut`.
        if ran.as_ref().is_some_and(|ran| ran.ending.timed_out) && reason == Reason::Failed {
            reason = Reason::TimedOut;
        }
        let said = step.row.and_then(|row| carry.way(row)).map(|say| Said {
            name: say.name.clone(),
            record: carry::NOTHING.of(step.held.record(), &say.fields),
        });
        let moved = Self {
            id: step.held.id().to_string(),
            from: from.to_string(),
            to: step.held.state.clone(),
            reason,
            record: carry.of(step.held.record(), &[]),
            said,
        };
        let mut entry = Entry {
            at: now,
            from: Some(moved.from.clone()),
            to: moved.to.clone(),
            reason,
            command: None,
            exit: None,
            stderr: None,
            cut: false,
        };
        if let Some(Ran { line, ending }) = ran {
            entry.command = line;
            entry.exit = ending.exit;
            entry.stderr.clone_from(&ending.stderr);
            entry.cut = ending.cut;
        }
        step.held.log.push(entry);
        Some(moved)
    }
}

/// A command line as one string, as the host's events write it: a line as
/// it is written, a list its items with a space between.
fn written(line: &Line) -> String {
    match line {
        Line::String(line) => line.clone(),
        Line::List(list) => list.join(" "),
    }
}

/// Give the command `step` started, if any, a number from `store`, kept on
/// the record too, then save its record with its wake time. Replies with
/// the command the step started, which is not saved.
fn save<R, S: Store<R>>(
    store: &mut S,
    mut step: RecordStep<R>,
) -> Result<Option<Started>, S::Error> {
    if let Some(started) = &mut step.started {
        started.number = store.number()?;
        step.held.command = Some(started.number);
    }
    store.save(step.held, step.wake)?;
    Ok(step.started)
}
