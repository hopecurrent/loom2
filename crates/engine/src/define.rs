//! Definition — a loom written by state, as its diagram is drawn.
//!
//! Decision 0007: a definition names a state, then each way out of it with
//! its condition. Decision 0008: the ways out of one state are a ladder, read
//! top to bottom as `if … else if … else` is, and the first that is open is
//! taken. The order in which the states are written means nothing.
//!
//! ```
//! use loom_engine::define::{Definition, minutes};
//!
//! let definition = Definition::new()
//!     .start("queued")
//!     .state("queued")
//!         .go("leased")
//!     .state("leased")
//!         .after(minutes(1)).go("lost")
//!         .otherwise("running")
//!     .state("running")
//!         .after(minutes(1)).go("lost").named("timeout")
//!     .state("returned")
//!         .go("candidate")
//!     .consumes("work-item")
//!     .produces("candidate").on_entering("candidate");
//! # let _ = definition;
//! ```
//!
//! A condition is a [`loom_core::Expr`]. `when(e)` is `e`; `unless(e)` is the
//! negation of `e`; a way out with no condition has no guard, and
//! `otherwise(state)` is exactly that, written so the last rung reads as
//! one. A way out written after an unconditioned one could never be taken,
//! so it is a [`ConstructionError`].
//!
//! A state's command and the ways out after it are written as the document
//! writes them, one call for each key (**`LOOM-verb`**, **`LOOM-exit`**):
//!
//! ```
//! use loom_engine::define::{Definition, minutes};
//! use loom_core::Expr;
//!
//! let definition = Definition::new()
//!     .start("checking")
//!     .state("checking")
//!         .run("./check")
//!         .passed("landing").when(Expr::field("green"))
//!         .passed("queued")
//!         .failed("queued")
//!         .after(minutes(30)).go("queued");
//! # let _ = definition;
//! ```
//!
//! Decision 0011: a timeout is one more way out. `after(d)` is the condition
//! that the record has been in the state for `d`, counted from the time of
//! entry the engine keeps for it. It is a rung like any other, tried where
//! it is written, and no state has to have one: a record in a state with no
//! timeout waits there until something else moves it.
//!
//! A definition names its start with `start` (decision 0018, point 2): the
//! state a record that comes in is placed in, and the only state a
//! definition must have (**`LOOM-start`**). It names no upstream and no
//! sender, and no other state a record may come in at: a sender may name
//! any state the loom has (decision 0020, point 8). Which source and record
//! type is placed in which state is the host's to say
//! ([`crate::construct::Binding`]); one bound to none is placed at the
//! start. So one definition runs unchanged wherever its records come from
//! (**`LOOM-entry`**).
//!
//! [`Definition::parts`] yields what [`Loom::new`](crate::construct::Loom::new) validates, or every reason
//! the definition cannot be a loom (**`LOOM-construct`**).
//!
//! A definition has no name (decision 0020): nothing in it refers to one.
//! The loom is named where it is started, and [`Definition::parts`] is
//! handed that name.
//!
//! # A definition is data
//!
//! Decision 0003: the builder above and one JSON document are two spellings
//! of one thing. [`Definition::to_json`] writes the document and
//! [`Definition::from_json`] reads it; a definition read is the definition
//! that was built, and goes through the same [`Definition::parts`] and
//! [`Loom::new`](crate::construct::Loom::new), with the same errors. The document is written by state,
//! in the builder's words:
//!
//! ```json
//! {
//!   "start": "queued",
//!   "gate": "tests green",
//!   "state": {
//!     "queued": { "move": [{ "go": "leased" }] },
//!     "leased": {
//!       "move": [
//!         { "after": "1m", "go": "lost" },
//!         { "otherwise": "running" }
//!       ]
//!     },
//!     "running": { "move": [{ "after": "1m", "go": "lost", "named": "timeout" }] },
//!     "returned": {
//!       "move": [
//!         {
//!           "when": { "field": "green" },
//!           "go": "candidate",
//!           "run": [{ "effect": "tell", "results": [] }]
//!         }
//!       ]
//!     }
//!   },
//!   "consumes": ["work-item"],
//!   "produces": [
//!     {
//!       "record": "lease",
//!       "on_entering": "leased",
//!       "carries": {
//!         "fields": ["id"],
//!         "set": { "kind": "lease" },
//!         "entered_at_plus": { "lease_expiry": "1m" }
//!       }
//!     }
//!   ]
//! }
//! ```
//!
//! - `state` names each state (decision 0020). A state is one object, and
//!   its ways out are one list under `move`, top rung first; a state with
//!   none is written `{}`. A way out has `go`, the state it goes to, and at
//!   most one of `when`, `unless` and `after`, or else it is `otherwise`,
//!   which holds the state it goes to in place of `go` (decision 0021). It
//!   may have `named` and `run`. `when` and `unless` hold an expression,
//!   written as [`loom_core::Expr`] documents. A way out with no condition
//!   is the same as `otherwise`.
//! - A state may have one command, a key of the state beside `move`:
//!   `run`, `take` or `query` (decision 0020, points 4 and 7). It holds a
//!   string, the line to run, or a list, the program and each argument:
//!   `"run": ["./check", "--strict"]`. The ways out after it are `passed`
//!   and `failed`, each holding the state it goes to in place of `go`
//!   (decision 0021), and each may have `when` beside it; beside them only
//!   `after` may stand. `"passed": true`, and `go` beside `passed` or
//!   `failed`, are errors that say what is written in their place. A state
//!   with two commands, or a command that is not a string or a list of
//!   strings, is an error that names the state. The command is written
//!   first:
//!
//!   ```json
//!   "checking": {
//!     "run": "./check",
//!     "move": [
//!       { "passed": "landing", "when": { "eq": ["size", 3] } },
//!       { "passed": "queued" },
//!       { "failed": "queued" },
//!       { "after": "30m", "go": "queued" }
//!     ]
//!   }
//!   ```
//! - `run` in a way out lists the effects it runs, each with the results its
//!   command may give: `{ "effect": "check", "results": ["checked"] }`.
//!   Both keys are written, `"results": []` for an effect not waited for.
//!   A run may carry its command as a shell command line,
//!   `"sh": "./check"` (decision 0017).
//! - A length of time is a whole number and a unit: `ms`, `s`, `m`, `h` or
//!   `d`.
//! - `start` names the start, at the top of the document (decision 0020,
//!   point 2). There is one, and no list of other states a record may come
//!   in at. A document names no upstream: the host binds each source and
//!   record type to a state, or leaves it to the start. `entries` is an
//!   error that says `start` is written in its place.
//! - `carries` says what a produced record holds: see [`Carries`]. Without
//!   it the produced record is the record that produced it, as it stands.
//! - The document names no loom: `"loom"` is an error that says the host
//!   names it.
//! - A key the document does not know is an error, as is a way out with two
//!   conditions. Everything else that can be wrong with a definition is a
//!   [`ConstructionError`] when it is built.

use std::collections::BTreeMap;
use std::time::Duration;

use loom_core::{Exited, Expr, LoomManifest, Op, Transition};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::construct::{Command, ConstructionError, Line, LoomParts, Produced, Run, Timeout, Verb};
use crate::record::Payloads;

mod document;

pub use document::{read_duration, write_duration};

/// What a produced record holds, said as data (decision 0003).
///
/// Three things, and no more: fields copied from the record that produced
/// it, fixed values, and times counted from the moment the record entered
/// the state that produces. A `lease` is the work item's `id` and
/// `red_tests`, and a `lease_expiry` one lease after it was claimed:
///
/// ```
/// use loom_engine::define::{Carries, minutes};
///
/// let lease = Carries::fields(["id", "red_tests"])
///     .entered_at_plus("lease_expiry", minutes(1));
/// # let _ = lease;
/// ```
///
/// A payload that needs more than this is a Rust function, given to the
/// parts as [`Payloads`]; it is then not part of the definition.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carries {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    set: Map<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    entered_at_plus: BTreeMap<String, document::Span>,
}

impl Carries {
    /// A produced record that holds each of `fields` of the record that
    /// produced it. A field that record does not have is left out.
    #[must_use]
    pub fn fields<F: Into<String>>(fields: impl IntoIterator<Item = F>) -> Self {
        Self {
            fields: fields.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// The same, and the field `name` with the fixed value `value`. A fixed
    /// value stands over a copied field of the same name.
    #[must_use]
    pub fn set(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.set.insert(name.into(), value.into());
        self
    }

    /// The same, and the field `name` holding the time, in Unix
    /// milliseconds, `duration` after the record entered the state that
    /// produces. It stands over a copied or fixed field of the same name.
    #[must_use]
    pub fn entered_at_plus(mut self, name: impl Into<String>, duration: Duration) -> Self {
        self.entered_at_plus
            .insert(name.into(), document::Span(duration));
        self
    }

    /// The produced record, for `record` read as JSON, which entered the
    /// state that produces at `entered_at`.
    #[must_use]
    pub fn of(&self, record: &Value, entered_at: u64) -> Value {
        let mut produced = Map::new();
        for name in &self.fields {
            if let Some(value) = record.get(name) {
                produced.insert(name.clone(), value.clone());
            }
        }
        produced.extend(self.set.clone());
        for (name, span) in &self.entered_at_plus {
            let at = entered_at.saturating_add(millis(span.0));
            produced.insert(name.clone(), Value::from(at));
        }
        Value::Object(produced)
    }
}

/// **`LOOM-input`.** The condition that a record of type `record_type`
/// arrived, naming this one: `.when(arrived("work-result")).go("checking")`.
///
/// A way out with this condition listens: it is open only in the step that
/// shows the record such an input, and never by the clock.
#[must_use]
pub fn arrived(record_type: impl Into<String>) -> Expr {
    Expr::arrived(record_type)
}

/// **`LOOM-input`.** The condition that the command of the effect `effect`
/// broke: it crashed, printed something unreadable or ran out of time, and
/// the host's record of that arrived, naming this one:
/// `.when(failed("check")).go("queued")` (decision 0016).
///
/// Like [`arrived`], a way out with this condition listens.
#[must_use]
pub fn failed(effect: impl Into<String>) -> Expr {
    Expr::failed(effect)
}

/// **`LOOM-input`.** The input's field `name`. As a condition by itself it
/// holds when the field is `true`:
/// `.when(arrived("checked").and(input("green")))`.
#[must_use]
pub fn input(name: impl Into<String>) -> Expr {
    Expr::input(name)
}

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
    /// No condition, or `otherwise(state)`: the way out is always open.
    Always,
    /// `when(e)`: open when `e` holds.
    When(Expr),
    /// `unless(e)`: open when `e` does not hold.
    Unless(Expr),
    /// `after(d)`: open once the record has been in the state for `d`.
    After(Duration),
    /// **`LOOM-exit`.** `passed` or `failed`: open once the state's command
    /// ended so, and, with a guard, when the guard holds too (R1).
    Exit(Exited, Option<Expr>),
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
            Self::Exit(_, guard) => guard.clone(),
        }
    }

    /// How the state's command ended, for a way out after it; `None` for
    /// every other.
    const fn exited(&self) -> Option<Exited> {
        match self {
            Self::Exit(exited, _) => Some(*exited),
            _ => None,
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
    runs: Vec<Run>,
}

impl WayOut {
    /// The row's name: the one it was given, or `from->to`.
    fn event(&self) -> String {
        self.event
            .clone()
            .unwrap_or_else(|| format!("{}->{}", self.from, self.to))
    }
}

/// A loom's definition, being written: its start, its states and the ways
/// out of each, and what it consumes and produces.
///
/// Nothing is checked while it is written. [`Definition::parts`] checks it
/// and yields the parts [`Loom::new`](crate::construct::Loom::new) validates.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(try_from = "document::Document", into = "document::Document")]
pub struct Definition {
    gate: String,
    /// **`LOOM-start`.** The start; empty until it is named.
    start: String,
    states: Vec<String>,
    ways: Vec<WayOut>,
    consumes: Vec<String>,
    produces: Vec<Produced>,
    /// What each produced record type carries, for the types that say.
    carries: Vec<(String, Carries)>,
    /// **`LOOM-verb`.** Each state's command, in the order written.
    commands: Vec<Command>,
}

impl Definition {
    /// Begin a definition. It has no name: the loom is named where it is
    /// started, and [`Definition::parts`] is handed the name.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The definition the JSON document `json` writes; see the
    /// [module](self) for the document.
    ///
    /// Reading checks only that the document is one. Whether the definition
    /// is a loom is for [`Definition::parts`] and [`Loom::new`](crate::construct::Loom::new) to say, as
    /// it is for a definition built in Rust.
    ///
    /// # Errors
    ///
    /// What is wrong with the document and where: JSON that does not parse,
    /// a key the document does not know, a way out with two conditions, a
    /// state with two commands, a command that is not a string or a list of
    /// strings, a length of time that is not one.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// The definition as its JSON document, laid out to be read: what fits
    /// on a line is on one, so a short way out reads as a line.
    #[must_use]
    pub fn to_json(&self) -> String {
        // The document holds strings, lists and JSON values: it is written.
        document::laid_out(&serde_json::to_string(self).unwrap_or_default())
    }

    /// The loom's gate in words, for its manifest. Said twice, the last one
    /// stands.
    #[must_use]
    pub fn gate(mut self, words: impl Into<String>) -> Self {
        self.gate = words.into();
        self
    }

    /// **`LOOM-start`.** `"start": state`: where a record that comes in is
    /// placed when nothing places it elsewhere. A definition has one start:
    /// said twice, the last one stands. Which source and record type is
    /// placed in another state is the host's to say, not the definition's.
    #[must_use]
    pub fn start(mut self, state: impl Into<String>) -> Self {
        self.start = state.into();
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
            carries: None,
        }
    }

    /// **`LOOM-construct`.** The parts [`Loom::new`](crate::construct::Loom::new) validates, for the loom
    /// called `name` whose record is `R`.
    ///
    /// The table has one row for each way out, in the order written. Every
    /// condition is a plain expression by now (**`LOOM-guard`**): `unless` a
    /// negation, `after` the time in the state compared to the duration in
    /// milliseconds, and a way out with no condition, `otherwise` included,
    /// a row with no guard. A way out after a command, `passed` or
    /// `failed`, is a row with `exited` set, and its `when`, if it has one,
    /// is its guard (**`LOOM-exit`**). An unnamed way out is named
    /// `from->to`.
    ///
    /// The manifest is derived: its `name` and `id` are `name`, the name the
    /// loom is started with, its `consumes` and `produces` what the definition says. Its
    /// `gate` is the definition's words, or empty when it gives none. Its
    /// `endpoint` is empty, and so are the parts' upstreams, bindings and
    /// declared effects: where a loom runs, what it is wired to and where
    /// its records come from are not part of what it is, and the caller
    /// fills them in. Each `after` is also one of
    /// the parts' timeouts (**`LOOM-timeout`**), and each [`Carries`] the
    /// payload of its record type. Each [`State::run`] is one of the parts'
    /// runs, with its results, and its effect is one of its row's effects.
    /// Each state's command is one of the parts' commands (**`LOOM-verb`**).
    ///
    /// # Errors
    ///
    /// Every fault in the definition, not only the first: no start;
    /// then each way out written after an unconditioned one of its state,
    /// in the order written, ways out after a command aside; then a start
    /// that is not a state the definition opens or a way out goes to; then, for each run that declares
    /// results, in the order written, each result the state it leads to
    /// does not wait for and a failure of its effect that state does not
    /// handle (decision 0016); then each run of an effect that declares
    /// results other than the first run of the same effect does; then each
    /// arrival a condition waits for that nothing can cause, in the order
    /// written. A fault said twice is reported once.
    ///
    /// A way out waits for what a `when` condition holds on: an
    /// [`arrived`] or a [`failed`] by itself or inside `all` or `any`. One
    /// under a `not`, or an `unless`, does not wait for it. Something can
    /// cause an arrival of a record type when a run declares it as an
    /// result or the definition consumes it, and a failure of an effect
    /// when a way out runs the effect.
    pub fn parts<R, P>(self, name: &str) -> Result<LoomParts<R, P>, Vec<ConstructionError>>
    where
        R: Serialize + 'static,
        P: 'static,
    {
        let mut errors = self.faults();
        if self.start.is_empty() {
            errors.insert(0, ConstructionError::NoStart);
        }
        if !errors.is_empty() {
            return Err(errors);
        }

        let table: Vec<Transition<R, P>> = self
            .ways
            .iter()
            .map(|way| Transition {
                from: way.from.clone(),
                event: way.event(),
                guard: way.condition.open_when().map(Expr::into_guard),
                to: way.to.clone(),
                effects: way.runs.iter().map(|run| run.effect.clone()).collect(),
                exited: way.condition.exited(),
            })
            .collect();

        // **`LOOM-timeout`.** Each `after` is also said as data, so a step
        // can result when the way out opens without evaluating its guard.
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

        let runs = self
            .ways
            .iter()
            .flat_map(|way| way.runs.iter().cloned())
            .collect();

        let mut states: Vec<String> = Vec::new();
        let named = std::iter::once(&self.start).chain(&self.states);
        for state in named.chain(self.ways.iter().map(|way| &way.to)) {
            if !states.contains(state) {
                states.push(state.clone());
            }
        }

        let mut payloads = Payloads::new();
        for (record_type, carries) in self.carries {
            payloads = payloads.with(record_type, move |record: &R, entered_at| {
                serde_json::to_value(record)
                    .map(|value| carries.of(&value, entered_at))
                    .map_err(|error| error.to_string())
            });
        }

        Ok(LoomParts {
            manifest: LoomManifest {
                name: name.to_string(),
                id: name.to_string(),
                consumes: self.consumes,
                produces,
                gate: self.gate,
                endpoint: String::new(),
            },
            table,
            upstreams: Vec::new(),
            effects: Vec::new(),
            start: self.start,
            states,
            bindings: Vec::new(),
            produces_on_entering: self.produces,
            timeouts,
            payloads,
            runs,
            commands: self.commands,
        })
    }

    /// Every fault but having no start, in the order
    /// [`Definition::parts`] documents.
    fn faults(&self) -> Vec<ConstructionError> {
        let mut errors = Vec::new();

        // The states that already have a way out with no condition: nothing
        // written after it in that state is ever reached. Which way out
        // after a command is never reached is `Loom::new`'s to say.
        let mut closed: Vec<&str> = Vec::new();
        for way in self
            .ways
            .iter()
            .filter(|way| way.condition.exited().is_none())
        {
            if closed.contains(&way.from.as_str()) {
                errors.push(ConstructionError::DeadWayOut {
                    state: way.from.clone(),
                    to: way.to.clone(),
                });
            } else if way.condition == Condition::Always {
                closed.push(&way.from);
            }
        }

        let start = &self.start;
        let mentioned = self.states.contains(start) || self.ways.iter().any(|way| way.to == *start);
        if !start.is_empty() && !mentioned {
            errors.push(ConstructionError::UnknownStart {
                state: start.clone(),
            });
        }

        let mut once = |error: ConstructionError| {
            if !errors.contains(&error) {
                errors.push(error);
            }
        };
        for way in &self.ways {
            for run in way.runs.iter().filter(|run| !run.results.is_empty()) {
                let waited = self.waited_for(&way.to);
                for result in &run.results {
                    if !waited.arrivals.contains(&result.as_str()) {
                        once(ConstructionError::ResultNotWaitedFor {
                            state: way.to.clone(),
                            effect: run.effect.clone(),
                            result: result.clone(),
                        });
                    }
                }
                if !waited.failures.contains(&run.effect.as_str()) {
                    once(ConstructionError::FailureNotHandled {
                        state: way.to.clone(),
                        effect: run.effect.clone(),
                    });
                }
            }
        }

        let runs = || self.ways.iter().flat_map(|way| way.runs.iter());
        for (index, run) in runs().enumerate() {
            let first = runs().take(index).find(|first| first.effect == run.effect);
            if let Some(first) = first.filter(|first| first.results != run.results) {
                once(ConstructionError::RunsDisagree {
                    effect: run.effect.clone(),
                    first: first.results.clone(),
                    other: run.results.clone(),
                });
            }
        }
        for way in &self.ways {
            let mut named = Waits::default();
            match &way.condition {
                Condition::When(expr)
                | Condition::Unless(expr)
                | Condition::Exit(_, Some(expr)) => named.add(expr, false),
                Condition::Always | Condition::After(_) | Condition::Exit(_, None) => {}
            }
            for record_type in named.arrivals {
                let caused = self.consumes.iter().any(|consumed| consumed == record_type)
                    || runs().any(|run| run.results.iter().any(|result| result == record_type));
                if !caused {
                    once(ConstructionError::NothingCausesArrival {
                        state: way.from.clone(),
                        record_type: record_type.to_string(),
                    });
                }
            }
            for effect in named.failures {
                if !runs().any(|run| run.effect == effect) {
                    once(ConstructionError::NoWayOutRunsEffect {
                        state: way.from.clone(),
                        effect: effect.to_string(),
                    });
                }
            }
        }

        errors
    }

    /// What the ways out of `state` wait for: what each `when` holds on.
    fn waited_for(&self, state: &str) -> Waits<'_> {
        let mut waits = Waits::default();
        for way in self.ways.iter().filter(|way| way.from == state) {
            if let Condition::When(expr) = &way.condition {
                waits.add(expr, true);
            }
        }
        waits
    }
}

/// The arrivals a condition names: the record types of its `arrived` and
/// the effects of its `failed`.
#[derive(Default)]
struct Waits<'a> {
    arrivals: Vec<&'a str>,
    failures: Vec<&'a str>,
}

impl<'a> Waits<'a> {
    /// Add what `expr` names. With `holding`, only what it holds on: by
    /// itself or inside `all` or `any`, and not under a `not`.
    fn add(&mut self, expr: &'a Expr, holding: bool) {
        match expr {
            Expr::Arrived(record_type) => self.arrivals.push(record_type),
            Expr::Failed(effect) => self.failures.push(effect),
            Expr::All(parts) | Expr::Any(parts) => {
                for part in parts {
                    self.add(part, holding);
                }
            }
            Expr::Not(inner) if !holding => self.add(inner, holding),
            // A value, a comparison of values, or a `not` that is not held
            // on: no arrival is waited for here.
            _ => {}
        }
    }
}

/// A state of a [`Definition`], open: each way out written here leaves it.
///
/// `WRITTEN` says whether a way out has just been written, which is when
/// [`named`](State::named) and [`run`](State::run) have one to apply to. Everything a [`Definition`] offers is offered here too, and closes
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

    /// `{ "otherwise": target }`: a way out to `target` with no condition,
    /// the last rung, taken when no way out written before it in this state
    /// is open. It reads as the `else` of the ladder and holds the state it
    /// goes to (decision 0021), so nothing may be written after it in this
    /// state.
    #[must_use]
    pub fn otherwise(self, target: impl Into<String>) -> State<true> {
        self.conditioned(Condition::Always).go(target)
    }

    /// **`LOOM-exit`.** `{ "passed": target }`: a way out after the state's
    /// command, to `target`, taken when the command's exit status was 0. A
    /// [`when`](Exit::when) may follow it (R1).
    #[must_use]
    pub fn passed(self, target: impl Into<String>) -> Exit {
        self.exit(Exited::Passed, target)
    }

    /// **`LOOM-exit`.** `{ "failed": target }`: a way out after the state's
    /// command, to `target`, taken when the command ended any other way. A
    /// [`when`](Exit::when) may follow it (R1).
    #[must_use]
    pub fn failed(self, target: impl Into<String>) -> Exit {
        self.exit(Exited::Failed, target)
    }

    fn exit(self, exited: Exited, target: impl Into<String>) -> Exit {
        let state = self.conditioned(Condition::Exit(exited, None)).go(target);
        Exit { state }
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

    /// Close this state and name the start; see [`Definition::start`].
    #[must_use]
    pub fn start(self, state: impl Into<String>) -> Definition {
        self.definition.start(state)
    }

    /// Close this state and open the state `name`; see
    /// [`Definition::state`].
    #[must_use]
    pub fn state(self, name: impl Into<String>) -> State<false> {
        self.definition.state(name)
    }

    /// Close this state and say the gate in words; see
    /// [`Definition::gate`].
    #[must_use]
    pub fn gate(self, words: impl Into<String>) -> Definition {
        self.definition.gate(words)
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
    pub fn parts<R, P>(self, name: &str) -> Result<LoomParts<R, P>, Vec<ConstructionError>>
    where
        R: Serialize + 'static,
        P: 'static,
    {
        self.definition.parts(name)
    }
}

impl State<false> {
    /// **`LOOM-verb`.** `"run": line`: the state's command, run with the
    /// record left as it was. `line` is a string, the line to run, or a
    /// list, the program and each argument. This is the state's command;
    /// the way out's run, `.go(…).run(effect, [results])`, is another call.
    #[must_use]
    pub fn run(self, line: impl Into<Line>) -> Self {
        self.command(Verb::Run, line.into())
    }

    /// **`LOOM-verb`.** `"take": line`: the state's command, whose output
    /// replaces the record when it passed (**`LOOM-take`**). `line` is as
    /// for [`run`](State::run).
    #[must_use]
    pub fn take(self, line: impl Into<Line>) -> Self {
        self.command(Verb::Take, line.into())
    }

    /// **`LOOM-verb`.** `"query": line`: the state's command, whose output
    /// the ways out after it may read, for one try (**`LOOM-query`**).
    /// `line` is as for [`run`](State::run).
    #[must_use]
    pub fn query(self, line: impl Into<Line>) -> Self {
        self.command(Verb::Query, line.into())
    }

    fn command(mut self, verb: Verb, line: Line) -> Self {
        self.definition.commands.push(Command {
            state: self.name.clone(),
            verb,
            line,
        });
        self
    }
}

/// **`LOOM-verb`.** A list, the program and each argument, as a command is
/// written in a document: `.run(["./check", "--strict"])`.
impl<const N: usize> From<[&str; N]> for Line {
    fn from(list: [&str; N]) -> Self {
        Self::List(list.into_iter().map(str::to_string).collect())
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

    /// The way out just written runs the effect `effect`, whose command may
    /// reply with each of `results` (decision 0016):
    /// `.go("checking").run("check", ["checked"])`. Written again, the way
    /// out runs each effect, in the order written, after it is taken.
    ///
    /// Each result is a record type that arrives naming the record that ran
    /// the effect, so the state the way out leads to listens for each, and
    /// for [`failed`] of the effect. With no results, `.run("tell", [])`,
    /// the effect is not waited for.
    #[must_use]
    pub fn run<'a>(
        mut self,
        effect: impl Into<String>,
        results: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        if let Some(way) = self.definition.ways.last_mut() {
            way.runs.push(Run {
                effect: effect.into(),
                results: results.into_iter().map(str::to_string).collect(),
                sh: None,
            });
        }
        self
    }

    /// The run just written carries its command, a shell command line:
    /// `.run("check", ["green", "red"]).sh("./check")` (decision 0017).
    /// The host runs it for the effect when its host document names no
    /// command; one the host document names stands over this. Written with
    /// no run before it on the way out, it says nothing.
    #[must_use]
    pub fn sh(mut self, command: impl Into<String>) -> Self {
        if let Some(run) = self
            .definition
            .ways
            .last_mut()
            .and_then(|way| way.runs.last_mut())
        {
            run.sh = Some(command.into());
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

/// **`LOOM-exit`.** A way out after the state's command, just written:
/// `passed` or `failed`, holding the state it goes to. A
/// [`when`](Exit::when) may follow it, as `when` stands beside it in the
/// document; anything else written closes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Exit {
    state: State<true>,
}

impl Exit {
    /// `"when": condition` beside `passed` or `failed`: the way out just
    /// written is open only when `condition` holds too (R1).
    #[must_use]
    pub fn when(mut self, condition: Expr) -> State<true> {
        // An `Exit` is made only by writing a way out after the command, so
        // the last way out is always one: the `else` is never taken.
        if let Some(WayOut {
            condition: Condition::Exit(_, guard),
            ..
        }) = self.state.definition.ways.last_mut()
        {
            *guard = Some(condition);
        }
        self.state
    }

    /// The next way out after the command; see [`State::passed`].
    #[must_use]
    pub fn passed(self, target: impl Into<String>) -> Self {
        self.state.passed(target)
    }

    /// The next way out after the command; see [`State::failed`].
    #[must_use]
    pub fn failed(self, target: impl Into<String>) -> Self {
        self.state.failed(target)
    }

    /// The next way out is a timeout; see [`State::after`].
    #[must_use]
    pub fn after(self, duration: Duration) -> Conditioned {
        self.state.after(duration)
    }

    /// Close this state and open the state `name`; see
    /// [`Definition::state`].
    #[must_use]
    pub fn state(self, name: impl Into<String>) -> State<false> {
        self.state.state(name)
    }
}

impl From<Exit> for Definition {
    /// Close the state: the definition, with every way out written so far.
    fn from(exit: Exit) -> Self {
        exit.state.definition
    }
}

/// A condition waiting for the way out it opens: `when`, `unless` or
/// `after` has been written, and [`go`](Conditioned::go) says where to.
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
            runs: Vec::new(),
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
    carries: Option<Carries>,
}

impl Produces {
    /// The record produced holds what `carries` says, not the whole record
    /// that produced it. What a record type carries is said once: said
    /// again for the same type, the first stands.
    #[must_use]
    pub fn carrying(mut self, carries: Carries) -> Self {
        self.carries = Some(carries);
        self
    }

    /// A record entering `state` produces one of the type just named.
    #[must_use]
    pub fn on_entering(mut self, state: impl Into<String>) -> Definition {
        if let Some(carries) = self.carries {
            self.definition
                .carries
                .push((self.record_type.clone(), carries));
        }
        self.definition.produces.push(Produced {
            record_type: self.record_type,
            on_entering: state.into(),
        });
        self.definition
    }
}
