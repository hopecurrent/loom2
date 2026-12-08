//! Definition — a loom written by state, as its diagram is drawn.
//!
//! Decision 0007: a definition names a state, then each way out of it with
//! its condition. The ways out of one state do not compete, so nobody reasons
//! about their order.
//!
//! ```
//! use loom_core::{Expr, Op};
//! use loom_server::construct::Loom;
//!
//! let lease_has_run_out = || Expr::compare(Op::Gt, Expr::Now, Expr::field("fence"));
//!
//! let definition = Loom::define("code")
//!     .enters_at("queued")
//!     .state("queued")
//!         .go("leased")
//!     .state("leased")
//!         .when(lease_has_run_out()).go("lost")
//!         .otherwise().go("running")
//!     .state("running")
//!         .when(lease_has_run_out()).go("lost").named("timeout")
//!     .enters("runner", "returned")
//!     .state("returned")
//!         .go("candidate")
//!     .consumes("work-item")
//!     .produces("candidate").on_entering("candidate");
//! # let _ = definition;
//! ```
//!
//! A condition is a [`loom_core::Expr`]. `when(e)` is `e`; `unless(e)` is the
//! negation of `e`; `otherwise()` is the negation of "any other way out of
//! this state is open"; a way out with no condition has no guard. All four
//! become plain expressions before a table is made, so the engine sees no
//! difference between them.
//!
//! [`Definition::parts`] yields what [`Loom::new`] validates, or every reason
//! the definition cannot be a loom (**`LOOM-construct`**).

use loom_core::{Expr, LoomManifest, Transition};
use serde::Serialize;

use crate::construct::{ConstructionError, EntryState, Loom, LoomParts, Produced};
use crate::engine::RecordSet;

/// The row field that matches every state or every event.
const ANY: &str = "*";

/// The condition of one way out, as it was written.
#[derive(Debug, Clone, PartialEq)]
enum Condition {
    /// No condition: the way out is always open.
    Always,
    /// `when(e)`: open when `e` holds.
    When(Expr),
    /// `unless(e)`: open when `e` does not hold.
    Unless(Expr),
    /// `otherwise()`: open when no other way out of the state is.
    Otherwise,
}

impl Condition {
    /// The expression that says when a way out written `when`, `unless` or
    /// with no condition is open; `None` for `otherwise`, which is said in
    /// terms of the other ways out.
    fn own_expr(&self) -> Option<Expr> {
        match self {
            // `All` of nothing passes for every record.
            Self::Always => Some(Expr::All(Vec::new())),
            Self::When(expr) => Some(expr.clone()),
            Self::Unless(expr) => Some(Expr::negate(expr.clone())),
            Self::Otherwise => None,
        }
    }
}

/// One way out of a state.
#[derive(Debug, Clone, PartialEq)]
struct WayOut {
    from: String,
    condition: Condition,
    to: String,
    event: Option<String>,
    effects: &'static [&'static str],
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
    /// negation, `otherwise` the negation of any sibling being open. An
    /// unnamed way out is named `from->to`.
    ///
    /// The manifest is derived: its `name` and `id` are the definition's
    /// name, its `consumes` and `produces` what the definition says. Its
    /// `gate` and `endpoint` are empty, and so are the parts' upstreams,
    /// records and declared effects: where a loom runs and what it is wired
    /// to are not part of what it is, and the caller fills them in.
    ///
    /// # Errors
    ///
    /// Every fault in the definition, not only the first: no default entry
    /// state; then, for each state in the order first written, more than one
    /// unconditioned way out and more than one `otherwise`; then each entry
    /// state the definition never mentions, the default first.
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

        let mut table: Vec<Transition<R, P, String>> = self
            .ways
            .iter()
            .enumerate()
            .map(|(index, way)| Transition {
                from: way.from.clone(),
                event: way.event(),
                guard: self.open_when(index).map(Expr::into_guard),
                to: Some(way.to.clone()),
                effects: way.effects,
            })
            .collect();
        table.push(Transition {
            from: ANY.to_string(),
            event: ANY.to_string(),
            guard: None,
            to: None,
            effects: &[],
        });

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
            records: RecordSet::new(),
            upstreams: Vec::new(),
            effects: Vec::new(),
            default_entry_state,
            entry_states: self.entry_states,
            produces_on_entering: self.produces,
        })
    }

    /// The expression that says when way out `index` is open; `None` when it
    /// has no condition, so its row has no guard.
    fn open_when(&self, index: usize) -> Option<Expr> {
        let way = self.ways.get(index)?;
        match &way.condition {
            Condition::Always => None,
            Condition::Otherwise => {
                let siblings = self
                    .ways
                    .iter()
                    .filter(|other| other.from == way.from)
                    .filter_map(|other| other.condition.own_expr())
                    .collect();
                Some(Expr::negate(Expr::Any(siblings)))
            }
            condition => condition.own_expr(),
        }
    }

    /// Every fault but a missing default entry state, in the order
    /// [`Definition::parts`] documents.
    fn faults(&self) -> Vec<ConstructionError> {
        let mut errors = Vec::new();

        let mut seen: Vec<&str> = Vec::new();
        for state in self.ways.iter().map(|way| way.from.as_str()) {
            if seen.contains(&state) {
                continue;
            }
            seen.push(state);

            let count = |wanted: &Condition| {
                self.ways
                    .iter()
                    .filter(|way| way.from == state && way.condition == *wanted)
                    .count()
            };
            if count(&Condition::Always) > 1 {
                errors.push(ConstructionError::TwoUnconditioned {
                    state: state.to_string(),
                });
            }
            if count(&Condition::Otherwise) > 1 {
                errors.push(ConstructionError::TwoOtherwise {
                    state: state.to_string(),
                });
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

    /// The next way out is open when no other way out of this state is.
    #[must_use]
    pub fn otherwise(self) -> Conditioned {
        self.conditioned(Condition::Otherwise)
    }

    /// A way out to `target` with no condition: it is always open.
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
    /// it is taken. An effect names code an adapter carries, so the names
    /// are written in source.
    #[must_use]
    pub fn effects(mut self, effects: &'static [&'static str]) -> Self {
        if let Some(way) = self.definition.ways.last_mut() {
            way.effects = effects;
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

/// A condition waiting for the way out it opens: `when`, `unless` or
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
            effects: &[],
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

/// A built table as rows that borrow their names from it.
///
/// A table held in a `static` can be read where a table written in source is
/// expected: each row here borrows the names of the row it stands for, and
/// its guard calls that row's guard.
#[must_use]
pub fn borrowed<R: 'static, P: 'static>(
    table: &'static [Transition<R, P, String>],
) -> Vec<Transition<R, P>> {
    table
        .iter()
        .map(|row| Transition {
            from: row.from.as_str(),
            event: row.event.as_str(),
            guard: row.guard.as_ref().map(|guard| -> loom_core::Guard<R, P> {
                Box::new(move |record, params, now| guard(record, params, now))
            }),
            to: row.to.as_deref(),
            effects: row.effects,
        })
        .collect()
}
