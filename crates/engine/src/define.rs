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
//!         .after(minutes(1)).go("lost")
//!     .state("returned")
//!         .go("candidate");
//! # let _ = definition;
//! ```
//!
//! A condition is a [`loom_core::Expr`]. `when(e)` is `e`; a way out with no
//! condition has no guard, and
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
//!         .completed("landing").when(Expr::field("green"))
//!         .completed("queued")
//!         .failed("queued")
//!         .after(minutes(30)).go("queued");
//! # let _ = definition;
//! ```
//!
//! Decision 0011: a timeout is one more way out. `after(d)` is the condition
//! that the record has been in the state for `d`, counted from the time of
//! entry the engine keeps for it, and not an expression: an expression reads
//! no time (decision 0019). It is a rung like any other, tried where
//! it is written, and no state has to have one: a record in a state with no
//! timeout waits there until something else moves it.
//!
//! A definition names its start with `start` (decision 0018, point 2): the
//! state a record that comes in is placed in, and the only state a
//! definition must have (**`LOOM-start`**). It names no upstream and no
//! sender, and no other state a record may come in at: a sender may name
//! any state the loom has (decision 0020, point 8), and a record sent to none
//! is placed at the start. So one definition runs unchanged wherever its
//! records come from (**`LOOM-entry`**).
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
//!   "weavecode": 1,
//!   "start": "queued",
//!   "state": {
//!     "queued": { "move": [{ "go": "leased" }] },
//!     "leased": {
//!       "move": [
//!         { "after": "1m", "go": "lost" },
//!         { "otherwise": "running" }
//!       ]
//!     },
//!     "running": { "move": [{ "after": "1m", "go": "lost" }] },
//!     "returned": { "move": [{ "when": { "field": "green" }, "go": "candidate" }] }
//!   }
//! }
//! ```
//!
//! - `weavecode` says the version of weavecode the draft is written in,
//!   `1`, at the top (decision 0025, point 12). A draft without it is an
//!   error that says to write it, and so is any version but `1`. A
//!   definition is written with it.
//! - `state` names each state (decision 0020). A state is one object, and
//!   its ways out are one list under `move`, top rung first; a state with
//!   none is written `{}`. A way out has `go`, the state it goes to, and at
//!   most one of `when` and `after`, or else it is `otherwise`, which holds
//!   the state it goes to in place of `go` (decision 0021). `when` holds an
//!   expression, written as [`loom_core::Expr`] documents. A way out with no
//!   condition is the same as `otherwise`.
//! - A state may have one command, a key of the state beside `move`:
//!   `run`, `take` or `query` (decision 0020, points 4 and 7). It holds a
//!   string, the line to run, or a list, the program and each argument:
//!   `"run": ["./check", "--strict"]`. The ways out after it are `completed`
//!   and `failed`, each holding the state it goes to in place of `go`
//!   (decision 0021), and each may have `when` beside it; beside them only
//!   `after` may stand. `"completed": true`, and `go` beside `completed` or
//!   `failed`, are errors that say what is written in their place. So is
//!   `passed`, the word for `completed` before decision 0023. A state
//!   with two commands, or a command that is not a string or a list of
//!   strings, is an error that names the state. The command is written
//!   first:
//!
//!   ```json
//!   "checking": {
//!     "run": "./check",
//!     "move": [
//!       { "completed": "landing", "when": { "eq": ["size", 3] } },
//!       { "completed": "queued" },
//!       { "failed": "queued" },
//!       { "after": "30m", "go": "queued" }
//!     ]
//!   }
//!   ```
//! - A way out runs nothing: `run` written on a way out is an error that
//!   says so, and that a state has a command (decision 0018).
//! - A length of time is a whole number and a unit: `ms`, `s`, `m`, `h` or
//!   `d`.
//! - `start` names the start, at the top of the document (decision 0020,
//!   point 2). There is one, and no list of other states a record may come
//!   in at. A document names no upstream: the host binds each source and
//!   record type to a state, or leaves it to the start. `entries` is an
//!   error that says `start` is written in its place.
//! - The document names no loom: `"loom"` is an error that says the host
//!   names it.
//! - A key the document does not know is an error, as is a way out with two
//!   conditions. Everything else that can be wrong with a definition is a
//!   [`ConstructionError`] when it is built.

use std::time::Duration;

use loom_core::{Exited, Expr, Guard, LoomManifest, Times, Transition};
use serde::{Deserialize, Serialize};

use crate::construct::{
    Command, ConstructionError, Line, LoomParts, Timeout, Verb, check_table_and_commands,
};

mod document;

pub use document::{read_duration, write_duration};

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
    /// `after(d)`: open once the record has been in the state for `d`.
    After(Duration),
    /// **`LOOM-exit`.** `completed` or `failed`: open once the state's command
    /// ended so, and, with a guard, when the guard holds too (R1).
    Exit(Exited, Option<Expr>),
}

impl Condition {
    /// The guard that says when the way out is open; `None` when it has no
    /// condition, so its row has no guard. `after` is open by the record's
    /// time of entry, which the guard is handed; every other condition is
    /// its expression.
    fn open_when<R: Serialize + 'static, P: 'static>(&self) -> Option<Guard<R, P>> {
        match self {
            Self::Always => None,
            Self::When(expr) | Self::Exit(_, Some(expr)) => Some(expr.clone().into_guard()),
            Self::Exit(_, None) => None,
            Self::After(duration) => {
                let after = millis(*duration);
                Some(Box::new(
                    move |_: &R, _: Option<&serde_json::Value>, _: &P, at: Times| {
                        (at.in_state() < after)
                            .then(|| format!("in the state for {}ms of {after}ms", at.in_state()))
                    },
                ))
            }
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
}

impl WayOut {
    /// The row's name, which the build gives: `from->to`.
    fn event(&self) -> String {
        format!("{}->{}", self.from, self.to)
    }
}

/// A loom's definition, being written: its start, its states and the ways
/// out of each.
///
/// Nothing is checked while it is written. [`Definition::parts`] checks it
/// and yields the parts [`Loom::new`](crate::construct::Loom::new) validates.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(try_from = "document::Document", into = "document::Document")]
pub struct Definition {
    /// **`LOOM-start`.** The start; empty until it is named.
    start: String,
    states: Vec<String>,
    ways: Vec<WayOut>,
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
    /// no `"weavecode": 1`, a key the document does not know, a way out with
    /// two conditions, a state with two commands, a command that is not a
    /// string or a list of strings, a length of time that is not one.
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

    /// **`LOOM-construct`.** The parts [`Loom::new`](crate::construct::Loom::new) validates, for the loom
    /// called `name` whose record is `R`.
    ///
    /// The table has one row for each way out, in the order written. Every
    /// `when` is its expression (**`LOOM-guard`**), `after` the time in the
    /// state compared to the duration in milliseconds, and a way out with no
    /// condition, `otherwise` included, a row with no guard. A way out after
    /// a command, `completed` or `failed`, is a row with `exited` set, and its
    /// `when`, if it has one, is its guard (**`LOOM-exit`**). Each row is
    /// named `from->to`.
    ///
    /// The manifest is derived: its `name` and `id` are `name`, the name the
    /// loom is started with. Its `endpoint` is empty:
    /// where a loom runs is not part of what it is, and the caller fills it
    /// in. Each `after` is also one of
    /// the parts' timeouts (**`LOOM-timeout`**). Each state's command is one of the parts' commands (**`LOOM-verb`**).
    ///
    /// # Errors
    ///
    /// Every fault in the definition, not only the first: no start;
    /// then each way out written after an unconditioned one of its state,
    /// in the order written, ways out after a command aside; then a start
    /// that is not a state the definition opens or a way out goes to. When
    /// there is any of these, the faults of the table and the commands
    /// follow them, as [`Loom::new`](crate::construct::Loom::new) says them,
    /// a dead way out not said again as a dead row. When there is none,
    /// those are [`Loom::new`](crate::construct::Loom::new)'s to say.
    pub fn parts<R, P>(self, name: &str) -> Result<LoomParts<R, P>, Vec<ConstructionError>>
    where
        R: Serialize + 'static,
        P: 'static,
    {
        let table: Vec<Transition<R, P>> = self
            .ways
            .iter()
            .map(|way| Transition {
                from: way.from.clone(),
                event: way.event(),
                guard: way.condition.open_when(),
                to: way.to.clone(),
                exited: way.condition.exited(),
                timeout: matches!(way.condition, Condition::After(_)),
            })
            .collect();

        // **`LOOM-timeout`.** Each `after` is also said as data, so a step
        // can result when the way out opens without evaluating its guard.
        let timeouts: Vec<Timeout> = self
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

        let mut states: Vec<String> = Vec::new();
        let named = std::iter::once(&self.start).chain(&self.states);
        for state in named.chain(self.ways.iter().map(|way| &way.to)) {
            if !states.contains(state) {
                states.push(state.clone());
            }
        }

        // **`LOOM-construct`.** A draft with faults of its own still has its
        // table and its commands checked, by the code `Loom::new` runs, so
        // every fault is said at once: its own first. A dead way out is not
        // said again as a dead row: one fault, one place.
        let mut errors = self.faults();
        if self.start.is_empty() {
            errors.insert(0, ConstructionError::NoStart);
        }
        if !errors.is_empty() {
            let dead: Vec<usize> = errors
                .iter()
                .filter_map(|error| match error {
                    ConstructionError::DeadWayOut { row, .. } => Some(*row),
                    _ => None,
                })
                .collect();
            let rows = check_table_and_commands(&table, &self.commands, &timeouts);
            errors.extend(rows.into_iter().filter(|error| {
                !matches!(error, ConstructionError::DeadRow { row, .. } if dead.contains(row))
            }));
            return Err(errors);
        }

        Ok(LoomParts {
            manifest: LoomManifest {
                name: name.to_string(),
                id: name.to_string(),
                endpoint: String::new(),
            },
            table,
            start: self.start,
            states,
            timeouts,
            commands: self.commands,
        })
    }

    /// Each way out whose state it goes to is not a key under `state`, as
    /// `(row, from, to)`, in the order written: its row as
    /// [`Definition::parts`] numbers them, the state it leaves and the state
    /// it goes to. The start is no exception. Such a state is made a state
    /// with no way out, which the host does not refuse: `check` warns of it.
    /// A way out to no state, `""`, is not listed: that is a fault already.
    pub(crate) fn unwritten(&self) -> Vec<(usize, &str, &str)> {
        self.ways
            .iter()
            .enumerate()
            .filter(|(_, way)| !way.to.is_empty() && !self.states.contains(&way.to))
            .map(|(row, way)| (row, way.from.as_str(), way.to.as_str()))
            .collect()
    }

    /// Each state written under `state` that is not the start and that no
    /// way out of another state goes to, in the order written. A way out of
    /// a state to itself does not bring a record in, so it does not count.
    /// Only a post that names such a state places a record there
    /// (`LOOM-side-channel`): `check` warns of it, for it may be meant.
    pub(crate) fn reached_only_by_a_post(&self) -> Vec<&str> {
        self.states
            .iter()
            .filter(|state| **state != self.start)
            .filter(|state| {
                !self
                    .ways
                    .iter()
                    .any(|way| way.to == **state && way.from != **state)
            })
            .map(String::as_str)
            .collect()
    }

    /// Every fault but having no start, in the order
    /// [`Definition::parts`] documents.
    fn faults(&self) -> Vec<ConstructionError> {
        let mut errors = Vec::new();

        // The states that already have a way out with no condition: nothing
        // written after it in that state is ever reached. Which way out
        // after a command is never reached is `Loom::new`'s to say.
        let mut closed: Vec<&str> = Vec::new();
        for (row, way) in self
            .ways
            .iter()
            .enumerate()
            .filter(|(_, way)| way.condition.exited().is_none())
        {
            if closed.contains(&way.from.as_str()) {
                errors.push(ConstructionError::DeadWayOut {
                    row,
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

        errors
    }
}

/// A state of a [`Definition`], open: each way out written here leaves it.
///
/// `WRITTEN` says whether a way out has been written, after which the
/// state's command can no longer be. Everything a [`Definition`] offers is
/// offered here too, and closes the state.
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

    /// **`LOOM-exit`.** `{ "completed": target }`: a way out after the state's
    /// command, to `target`, taken when the command's exit status was 0. A
    /// [`when`](Exit::when) may follow it (R1).
    #[must_use]
    pub fn completed(self, target: impl Into<String>) -> Exit {
        self.exit(Exited::Completed, target)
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
    /// list, the program and each argument.
    #[must_use]
    pub fn run(self, line: impl Into<Line>) -> Self {
        self.command(Verb::Run, line.into())
    }

    /// **`LOOM-verb`.** `"take": line`: the state's command, whose output
    /// replaces the record when it completed (**`LOOM-take`**). `line` is as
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

impl<const WRITTEN: bool> From<State<WRITTEN>> for Definition {
    /// Close the state: the definition, with every way out written so far.
    fn from(state: State<WRITTEN>) -> Self {
        state.definition
    }
}

/// **`LOOM-exit`.** A way out after the state's command, just written:
/// `completed` or `failed`, holding the state it goes to. A
/// [`when`](Exit::when) may follow it, as `when` stands beside it in the
/// document; anything else written closes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Exit {
    state: State<true>,
}

impl Exit {
    /// `"when": condition` beside `completed` or `failed`: the way out just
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

    /// The next way out after the command; see [`State::completed`].
    #[must_use]
    pub fn completed(self, target: impl Into<String>) -> Self {
        self.state.completed(target)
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

/// A condition waiting for the way out it opens: `when` or `after` has
/// been written, and [`go`](Conditioned::go) says where to.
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
        });
        State {
            definition: self.definition,
            name: self.state,
        }
    }
}
