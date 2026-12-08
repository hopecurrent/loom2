//! Definition — a loom written by state, as its diagram is drawn.
//!
//! Decision 0007: a definition names a state, then each way out of it with
//! its condition. Decision 0008: the ways out of one state are a ladder, read
//! top to bottom as `if … else if … else` is, and the first that is open is
//! taken. The order in which the states are written means nothing.
//!
//! ```
//! use loom_engine::construct::Loom;
//! use loom_engine::define::minutes;
//!
//! let definition = Loom::define("code")
//!     .enters_at("queued")
//!     .state("queued")
//!         .go("leased")
//!     .state("leased")
//!         .after(minutes(1)).go("lost")
//!         .otherwise().go("running")
//!     .state("running")
//!         .after(minutes(1)).go("lost").named("timeout")
//!     .enters("runner", "returned")
//!     .state("returned")
//!         .go("candidate")
//!     .consumes("work-item")
//!     .produces("candidate").on_entering("candidate");
//! # let _ = definition;
//! ```
//!
//! A condition is a [`loom_core::Expr`]. `when(e)` is `e`; `unless(e)` is the
//! negation of `e`; a way out with no condition has no guard, and
//! `otherwise()` is exactly that, written so the last rung reads as one. A
//! way out written after an unconditioned one could never be taken, so it is
//! a [`ConstructionError`].
//!
//! Decision 0011: a timeout is one more way out. `after(d)` is the condition
//! that the record has been in the state for `d`, counted from the time of
//! entry the engine keeps for it. It is a rung like any other, tried where
//! it is written, and no state has to have one: a record in a state with no
//! timeout waits there until something else moves it.
//!
//! [`Definition::parts`] yields what [`Loom::new`] validates, or every reason
//! the definition cannot be a loom (**`LOOM-construct`**).

use std::time::Duration;

use loom_core::{Expr, LoomManifest, Op, Transition};
use serde::Serialize;

use crate::construct::{ConstructionError, EntryState, Loom, LoomParts, Produced, Timeout};
use crate::record::Payloads;

/// The row field that matches every state or every event.
const ANY: &str = "*";

/// `n` minutes, for [`State::after`]: `.after(minutes(1)).go("lost")`.
#[must_use]
pub const fn minutes(n: u64) -> Duration {
    Duration::from_secs(n.saturating_mul(60))
}

/// `n` days, for [`State::after`]: `.after(days(7)).go("counting")`.
#[must_use]
pub const fn days(n: u64) -> Duration {
    Duration::from_secs(n.saturating_mul(86_400))
}

/// The condition of one way out, as it was written.
#[derive(Debug, Clone, PartialEq)]
enum Condition {
    /// No condition, or `otherwise()`: the way out is always open.
    Always,
    /// `when(e)`: open when `e` holds.
    When(Expr),
    /// `unless(e)`: open when `e` does not hold.
    Unless(Expr),
    /// `after(d)`: open once the record has been in the state for `d`.
    After(Duration),
}

impl Condition {
    /// The expression that says when the way out is open; `None` when it has
    /// no condition, so its row has no guard.
    fn open_when(&self) -> Option<Expr> {
        match self {
            Self::Always => None,
            Self::When(expr) => Some(expr.clone()),
            Self::Unless(expr) => Some(Expr::negate(expr.clone())),
            Self::After(duration) => Some(Expr::compare(
                Op::Ge,
                Expr::SinceEntered,
                Expr::literal(millis(*duration)),
            )),
        }
    }
}

/// `duration` in whole milliseconds. One too long to count is the longest
/// that can be.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// One way out of a state.
#[derive(Debug, Clone, PartialEq)]
struct WayOut {
    from: String,
    condition: Condition,
    to: String,
    event: Option<String>,
    effects: Vec<String>,
}

impl WayOut {
    /// The row's name: the one it was given, or `from->to`.
    fn event(&self) -> String {
        self.event
            .clone()
            .unwrap_or_else(|| format!("{}->{}", self.from, self.to))
    }
}

/// A loom's definition, being written: its states and the ways out of each,
/// its entry states, and what it consumes and produces.
///
/// Nothing is checked while it is written. [`Definition::parts`] checks it
/// and yields the parts [`Loom::new`] validates.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Definition {
    name: String,
    default_entry: Option<String>,
    states: Vec<String>,
    ways: Vec<WayOut>,
    entry_states: Vec<EntryState>,
    consumes: Vec<String>,
    produces: Vec<Produced>,
}

impl Loom<()> {
    /// Begin the definition of the loom called `name`.
    ///
    /// The name becomes the manifest's `name`.
    #[must_use]
    pub fn define(name: impl Into<String>) -> Definition {
        Definition {
            name: name.into(),
            ..Definition::default()
        }
    }
}

impl Definition {
    /// The default entry state: where an arriving record is placed when no
    /// [`enters`](Self::enters) or [`enters_as`](Self::enters_as) says
    /// otherwise. Said twice, the last one stands.
    #[must_use]
    pub fn enters_at(mut self, state: impl Into<String>) -> Self {
        self.default_entry = Some(state.into());
        self
    }

    /// Open the state `name`: the ways out written next leave it.
    ///
    /// A state with no way out need not be opened. A state opened twice has
    /// the ways out of both.
    #[must_use]
    pub fn state(mut self, name: impl Into<String>) -> State<false> {
        let name = name.into();
        self.states.push(name.clone());
        State {
            definition: self,
            name,
        }
    }

    /// A record arriving from `upstream` is placed in `state`, whatever its
    /// type.
    #[must_use]
    pub fn enters(mut self, upstream: impl Into<String>, state: impl Into<String>) -> Self {
        self.entry_states.push(EntryState {
            upstream: upstream.into(),
            record_type: None,
            state: state.into(),
        });
        self
    }

    /// A record of type `record_type` arriving from `upstream` is placed in
    /// `state`.
    #[must_use]
    pub fn enters_as(
        mut self,
        upstream: impl Into<String>,
        record_type: impl Into<String>,
        state: impl Into<String>,
    ) -> Self {
        self.entry_states.push(EntryState {
            upstream: upstream.into(),
            record_type: Some(record_type.into()),
            state: state.into(),
        });
        self
    }

    /// The loom consumes records of type `record_type`; the manifest says so.
    #[must_use]
    pub fn consumes(mut self, record_type: impl Into<String>) -> Self {
        self.consumes.push(record_type.into());
        self
    }

    /// The loom produces records of type `record_type`; the manifest says
    /// so. [`Produces::on_entering`] names the state that produces one.
    #[must_use]
    pub fn produces(self, record_type: impl Into<String>) -> Produces {
        Produces {
            definition: self,
            record_type: record_type.into(),
        }
    }

    /// **`LOOM-construct`.** The parts [`Loom::new`] validates, for a loom
    /// whose record is `R`.
    ///
    /// The table has one row for each way out, in the order written, then the
    /// catch-all row that answers a named event no row allows. Every
    /// condition is a plain expression by now (**`LOOM-guard`**): `unless` a
    /// negation, `after` the time in the state compared to the duration in
    /// milliseconds, and a way out with no condition, `otherwise` included,
    /// a row with no guard. An unnamed way out is named `from->to`.
    ///
    /// The manifest is derived: its `name` and `id` are the definition's
    /// name, its `consumes` and `produces` what the definition says. Its
    /// `gate` and `endpoint` are empty, and so are the parts' upstreams,
    /// declared effects and payloads: where a loom runs and what it is wired
    /// to are not part of what it is, and the caller fills them in. Each
    /// `after` is also one of the parts' timeouts (**`LOOM-timeout`**).
    ///
    /// # Errors
    ///
    /// Every fault in the definition, not only the first: no default entry
    /// state; then each way out written after an unconditioned one of its
    /// state, in the order written; then each entry state the definition
    /// never mentions, the default first.
    pub fn parts<R, P>(self) -> Result<LoomParts<R, P>, Vec<ConstructionError>>
    where
        R: Serialize + 'static,
        P: 'static,
    {
        let mut errors = self.faults();
        let Some(default_entry_state) = self.default_entry.clone() else {
            errors.insert(0, ConstructionError::NoDefaultEntryState);
            return Err(errors);
        };
        if !errors.is_empty() {
            return Err(errors);
        }

        let mut table: Vec<Transition<R, P>> = self
            .ways
            .iter()
            .map(|way| Transition {
                from: way.from.clone(),
                event: way.event(),
                guard: way.condition.open_when().map(Expr::into_guard),
                to: Some(way.to.clone()),
                effects: way.effects.clone(),
            })
            .collect();
        table.push(Transition {
            from: ANY.to_string(),
            event: ANY.to_string(),
            guard: None,
            to: None,
            effects: Vec::new(),
        });

        // **`LOOM-timeout`.** Each `after` is also said as data, so a step
        // can answer when the way out opens without evaluating its guard.
        let timeouts = self
            .ways
            .iter()
            .filter_map(|way| match way.condition {
                Condition::After(duration) => Some(Timeout {
                    state: way.from.clone(),
                    after: millis(duration),
                }),
                _ => None,
            })
            .collect();

        let mut produces: Vec<String> = Vec::new();
        for produced in &self.produces {
            if !produces.contains(&produced.record_type) {
                produces.push(produced.record_type.clone());
            }
        }

        Ok(LoomParts {
            manifest: LoomManifest {
                name: self.name.clone(),
                id: self.name,
                consumes: self.consumes,
                produces,
                gate: String::new(),
                endpoint: String::new(),
            },
            table,
            upstreams: Vec::new(),
            effects: Vec::new(),
            default_entry_state,
            entry_states: self.entry_states,
            produces_on_entering: self.produces,
            timeouts,
            payloads: Payloads::new(),
        })
    }

    /// Every fault but a missing default entry state, in the order
    /// [`Definition::parts`] documents.
    fn faults(&self) -> Vec<ConstructionError> {
        let mut errors = Vec::new();

        // The states that already have a way out with no condition: nothing
        // written after it in that state is ever reached.
        let mut closed: Vec<&str> = Vec::new();
        for way in &self.ways {
            if closed.contains(&way.from.as_str()) {
                errors.push(ConstructionError::DeadWayOut {
                    state: way.from.clone(),
                    to: way.to.clone(),
                });
            } else if way.condition == Condition::Always {
                closed.push(&way.from);
            }
        }

        let entries = self
            .default_entry
            .iter()
            .chain(self.entry_states.iter().map(|entry| &entry.state));
        for state in entries {
            let mentioned =
                self.states.contains(state) || self.ways.iter().any(|way| way.to == *state);
            if !mentioned {
                errors.push(ConstructionError::UnknownEntryState {
                    state: state.clone(),
                });
            }
        }

        errors
    }
}

/// A state of a [`Definition`], open: each way out written here leaves it.
///
/// `WRITTEN` says whether a way out has just been written, which is when
/// [`named`](State::named) and [`effects`](State::effects) have one to apply
/// to. Everything a [`Definition`] offers is offered here too, and closes
/// the state.
#[derive(Debug, Clone, PartialEq)]
pub struct State<const WRITTEN: bool> {
    definition: Definition,
    name: String,
}

impl<const WRITTEN: bool> State<WRITTEN> {
    /// The next way out is open when `condition` holds.
    #[must_use]
    pub fn when(self, condition: Expr) -> Conditioned {
        self.conditioned(Condition::When(condition))
    }

    /// The next way out is open unless `condition` holds.
    #[must_use]
    pub fn unless(self, condition: Expr) -> Conditioned {
        self.conditioned(Condition::Unless(condition))
    }

    /// **`LOOM-timeout`.** The next way out is a timeout: open once the record
    /// has been in this state for `duration`, and not before.
    ///
    /// The time is counted from when the record entered the state, which the
    /// engine keeps: being placed here or moved here starts it again, and
    /// staying does not. It is a rung on the ladder like any other, so a way
    /// out written above it is tried first, and one written below it is
    /// taken while the time has not yet passed. Whole milliseconds count.
    #[must_use]
    pub fn after(self, duration: Duration) -> Conditioned {
        self.conditioned(Condition::After(duration))
    }

    /// The next way out has no condition: it is the last rung, taken when
    /// no way out written before it in this state is open. It reads as the
    /// `else` of the ladder and is the same as writing no condition at all,
    /// so nothing may be written after it in this state.
    #[must_use]
    pub fn otherwise(self) -> Conditioned {
        self.conditioned(Condition::Always)
    }

    /// A way out to `target` with no condition: it is always open, so it is
    /// the last way out of this state.
    #[must_use]
    pub fn go(self, target: impl Into<String>) -> State<true> {
        self.conditioned(Condition::Always).go(target)
    }

    fn conditioned(self, condition: Condition) -> Conditioned {
        Conditioned {
            definition: self.definition,
            state: self.name,
            condition,
        }
    }

    /// Close this state and set the default entry state; see
    /// [`Definition::enters_at`].
    #[must_use]
    pub fn enters_at(self, state: impl Into<String>) -> Definition {
        self.definition.enters_at(state)
    }

    /// Close this state and open the state `name`; see
    /// [`Definition::state`].
    #[must_use]
    pub fn state(self, name: impl Into<String>) -> State<false> {
        self.definition.state(name)
    }

    /// Close this state and record an entry state; see
    /// [`Definition::enters`].
    #[must_use]
    pub fn enters(self, upstream: impl Into<String>, state: impl Into<String>) -> Definition {
        self.definition.enters(upstream, state)
    }

    /// Close this state and record an entry state for one record type; see
    /// [`Definition::enters_as`].
    #[must_use]
    pub fn enters_as(
        self,
        upstream: impl Into<String>,
        record_type: impl Into<String>,
        state: impl Into<String>,
    ) -> Definition {
        self.definition.enters_as(upstream, record_type, state)
    }

    /// Close this state and record a consumed type; see
    /// [`Definition::consumes`].
    #[must_use]
    pub fn consumes(self, record_type: impl Into<String>) -> Definition {
        self.definition.consumes(record_type)
    }

    /// Close this state and record a produced type; see
    /// [`Definition::produces`].
    #[must_use]
    pub fn produces(self, record_type: impl Into<String>) -> Produces {
        self.definition.produces(record_type)
    }

    /// Close this state and yield the definition's parts; see
    /// [`Definition::parts`].
    ///
    /// # Errors
    ///
    /// Every fault in the definition, as [`Definition::parts`] says.
    pub fn parts<R, P>(self) -> Result<LoomParts<R, P>, Vec<ConstructionError>>
    where
        R: Serialize + 'static,
        P: 'static,
    {
        self.definition.parts()
    }
}

impl State<true> {
    /// Name the way out just written. The name is the row's event: it
    /// appears in results, and a `POST` may name it. Unnamed, a way out is
    /// `from->to`.
    #[must_use]
    pub fn named(mut self, event: impl Into<String>) -> Self {
        if let Some(way) = self.definition.ways.last_mut() {
            way.event = Some(event.into());
        }
        self
    }

    /// The effects of the way out just written, applied in this order after
    /// it is taken. An effect names code an adapter carries.
    #[must_use]
    pub fn effects<E: Into<String>>(mut self, effects: impl IntoIterator<Item = E>) -> Self {
        if let Some(way) = self.definition.ways.last_mut() {
            way.effects = effects.into_iter().map(Into::into).collect();
        }
        self
    }
}

impl<const WRITTEN: bool> From<State<WRITTEN>> for Definition {
    /// Close the state: the definition, with every way out written so far.
    fn from(state: State<WRITTEN>) -> Self {
        state.definition
    }
}

/// A condition waiting for the way out it opens: `when`, `unless`, `after` or
/// `otherwise` has been written, and [`go`](Conditioned::go) says where to.
#[derive(Debug, Clone, PartialEq)]
pub struct Conditioned {
    definition: Definition,
    state: String,
    condition: Condition,
}

impl Conditioned {
    /// The way out goes to `target`. A state no way out leaves need not be
    /// opened: going to it is enough to make it one.
    #[must_use]
    pub fn go(mut self, target: impl Into<String>) -> State<true> {
        self.definition.ways.push(WayOut {
            from: self.state.clone(),
            condition: self.condition,
            to: target.into(),
            event: None,
            effects: Vec::new(),
        });
        State {
            definition: self.definition,
            name: self.state,
        }
    }
}

/// A produced type waiting for the state that produces it.
#[derive(Debug, Clone, PartialEq)]
pub struct Produces {
    definition: Definition,
    record_type: String,
}

impl Produces {
    /// A record entering `state` produces one of the type just named.
    #[must_use]
    pub fn on_entering(mut self, state: impl Into<String>) -> Definition {
        self.definition.produces.push(Produced {
            record_type: self.record_type,
            on_entering: state.into(),
        });
        self.definition
    }
}
