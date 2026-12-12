//! Construction — a stol that cannot be one is not built.
//!
//! **`STOL-construct`.** A stol MUST NOT start when its table, manifest, or
//! effect set is internally inconsistent. It MUST report every inconsistency.
//!
//! Each way a weave can be wrong is one [`ConstructionError`] variant,
//! carrying what made it wrong. Every one is
//! [`FailureKind::Construction`]: there is no stol to carry on with.
//!
//! Everything here is pure: no network, no filesystem, no clock.

use std::fmt;

use serde::{Deserialize, Serialize};
use stol_core::{Exited, StolManifest, Transition};

use crate::carry::Carry;
use crate::failure::FailureKind;
use crate::record::Defined;

/// Everything a stol is built from, as plain data.
///
/// Nothing here is checked: any value can be written down. [`Stol::new`] is
/// what decides whether the parts make a stol.
pub struct StolParts<R, P = ()> {
    /// The stol's public declaration. It is an input, checked against the
    /// rest; construction does not derive it.
    pub manifest: StolManifest,
    /// The transitions the stol allows, in order; first match wins.
    pub table: Vec<Transition<R, P>>,
    /// **`STOL-start`.** The start: the state a record that comes in is
    /// placed in when nothing places it elsewhere (decision 0018, point 2).
    pub start: String,
    /// Every state the stol has, each once: the start, each state the
    /// weave opens, and each state a way out goes to.
    pub states: Vec<String>,
    /// Each timeout of the table: a state, and how long a record is in it
    /// before a way out of it opens. A step returns its next wake time from
    /// these.
    pub timeouts: Vec<Timeout>,
    /// Each state's command, at most one for a state (`STOL-verb`).
    pub commands: Vec<Command>,
    /// What the stol's events carry of a record (decision 0039).
    pub carry: Carry,
}

impl<R, P> StolParts<R, P> {
    /// What a step reads of these parts.
    #[must_use]
    pub fn defined(&self) -> Defined<'_, R, P> {
        Defined::new(&self.table)
            .commanding(&self.commands)
            .starting(&self.start)
            .timing(&self.timeouts)
            .carrying(&self.carry)
    }
}

/// **`STOL-verb`.** How a state's command is run: the three verbs differ only
/// in what is done with what comes back. What comes back is never a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// The record is left as it was; the ways out may test how the command
    /// ended.
    Run,
    /// The record is replaced by what the command printed, on exit status 0
    /// only (`STOL-take`); the ways out may test how the command ended and
    /// the new record.
    Take,
    /// The record is left as it was; the ways out may test how the command
    /// ended and what it printed, for one try only (`STOL-query`).
    Query,
}

/// **`STOL-verb`.** A state's command: the state it is run in, its verb, and
/// its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// The state whose command this is. A record that enters it starts it.
    pub state: String,
    /// How the command is run.
    pub verb: Verb,
    /// The line the weave gives, kept as written. What a host does
    /// with it is the host's: the engine never reads it.
    pub line: Line,
}

/// **`STOL-verb`.** A command as the weave writes it (decision 0020,
/// point 7): a string, the line to run, or a list, the program and each
/// argument. Written in a document as itself: `"./check --strict"` or
/// `["./check", "--strict"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Line {
    /// A string: the line to run, as a command line.
    String(String),
    /// A list: the program, then each argument. Its first item is looked
    /// up as a name is, and it is never handed to `sh -c`: nothing in it is
    /// split or quoted. It is never empty when read from a document.
    List(Vec<String>),
}

impl From<&str> for Line {
    fn from(line: &str) -> Self {
        Self::String(line.to_string())
    }
}

impl From<String> for Line {
    fn from(line: String) -> Self {
        Self::String(line)
    }
}

impl<'de> Deserialize<'de> for Line {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, SeqAccess, Visitor};

        struct StringOrList;

        impl<'de> Visitor<'de> for StringOrList {
            type Value = Line;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    f,
                    "a command: a string, the line to run, or a list of strings, the program and each argument"
                )
            }

            fn visit_str<E: Error>(self, line: &str) -> Result<Line, E> {
                Ok(Line::String(line.to_string()))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Line, A::Error> {
                let mut list = Vec::new();
                while let Some(item) = seq.next_element::<serde_json::Value>()? {
                    let serde_json::Value::String(item) = item else {
                        return Err(A::Error::custom(format!(
                            "a command's list holds strings, the program and each argument, not {item}"
                        )));
                    };
                    list.push(item);
                }
                if list.is_empty() {
                    return Err(A::Error::custom(
                        "a command's list is empty: it holds the program, then each argument",
                    ));
                }
                Ok(Line::List(list))
            }
        }

        deserializer.deserialize_any(StringOrList)
    }
}

/// A timeout: a way out of `state` that opens once a record has been in the
/// state for `after` milliseconds (decision 0011).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeout {
    /// The state the way out leaves.
    pub state: String,
    /// How long a record is in the state before the way out opens, in
    /// milliseconds.
    pub after: u64,
}

/// A stol whose parts have been checked against each other.
///
/// Every field is private and [`Stol::new`] is the only way to obtain one, so
/// a `Stol` that exists has passed every check.
pub struct Stol<R, P = ()> {
    manifest: StolManifest,
    table: Vec<Transition<R, P>>,
    start: String,
    states: Vec<String>,
    timeouts: Vec<Timeout>,
    commands: Vec<Command>,
    carry: Carry,
}

impl<R, P> Stol<R, P> {
    /// Build a stol from its parts, or say every reason it cannot be built.
    ///
    /// **`STOL-construct`.** Every fault is reported, not only the first:
    /// table faults in row order, then each state given more than one
    /// command, then each way out after a command out of a state with none
    /// (`STOL-verb`), then each way out after a command that can never be
    /// taken (`STOL-exit`), in row order, then each way out of a state with
    /// a command that is neither after it nor its timeout, in row order,
    /// then the manifest's name and endpoint. Construction does no IO: no
    /// clock, no socket, no fetch.
    ///
    /// A weave says which states it has and which is the start; see
    /// [`Weave::parts`](crate::define::Weave::parts).
    ///
    /// # Errors
    ///
    /// One [`ConstructionError`] for each fault found, in the order above.
    pub fn new(parts: StolParts<R, P>) -> Result<Self, Vec<ConstructionError>> {
        let StolParts {
            manifest,
            table,
            start,
            states,
            timeouts,
            commands,
            carry,
        } = parts;

        let mut errors = check_table_and_commands(&table, &commands, &timeouts);
        check_manifest(&manifest, &mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            manifest,
            table,
            start,
            states,
            timeouts,
            commands,
            carry,
        })
    }

    /// The stol's public declaration.
    #[must_use]
    pub fn manifest(&self) -> &StolManifest {
        &self.manifest
    }

    /// The transitions the stol allows, in order.
    #[must_use]
    pub fn table(&self) -> &[Transition<R, P>] {
        &self.table
    }

    /// **`STOL-start`.** The start: where a record that comes in is placed
    /// when nothing places it elsewhere.
    #[must_use]
    pub fn start(&self) -> &str {
        &self.start
    }

    /// Every state the stol has, as its parts give them.
    #[must_use]
    pub fn states(&self) -> &[String] {
        &self.states
    }

    /// Each timeout of the table: a state, and how long a record is in it
    /// before a way out of it opens.
    #[must_use]
    pub fn timeouts(&self) -> &[Timeout] {
        &self.timeouts
    }

    /// **`STOL-verb`.** Each state's command, at most one for a state.
    #[must_use]
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// **`STOL-verb`.** The command of `state`, when it has one.
    #[must_use]
    pub fn command(&self, state: &str) -> Option<&Command> {
        self.commands.iter().find(|command| command.state == state)
    }

    /// What the stol's events carry of a record, as its weave says
    /// (decision 0039).
    #[must_use]
    pub fn carry(&self) -> &Carry {
        &self.carry
    }

    /// What a step reads of this stol.
    #[must_use]
    pub fn defined(&self) -> Defined<'_, R, P> {
        Defined::new(&self.table)
            .commanding(&self.commands)
            .starting(&self.start)
            .timing(&self.timeouts)
            .carrying(&self.carry)
    }
}

/// **`STOL-construct`.** Every fault of the table and the commands, in the
/// order [`Stol::new`] documents: the table's, then the commands', then each
/// way out beside a command. Everything but the manifest, whose address is
/// the caller's: [`Weave::parts`](crate::define::Weave::parts)
/// runs this too, so a weave with faults of its own says these as well.
pub(crate) fn check_table_and_commands<R, P>(
    table: &[Transition<R, P>],
    commands: &[Command],
    timeouts: &[Timeout],
) -> Vec<ConstructionError> {
    let mut errors = check_table(table);
    check_commands(commands, table, &mut errors);
    check_beside_commands(commands, table, timeouts, &mut errors);
    errors
}

/// Every fault in `table`, in row order; within a row: empty fields, then
/// a dead row.
fn check_table<R, P>(table: &[Transition<R, P>]) -> Vec<ConstructionError> {
    let mut errors = Vec::new();

    if table.is_empty() {
        errors.push(ConstructionError::EmptyTable);
    }

    for (row, transition) in table.iter().enumerate() {
        let fields = [
            ("from", transition.from.as_str()),
            ("event", transition.event.as_str()),
            ("to", transition.to.as_str()),
        ];
        for (field, value) in fields {
            if value.is_empty() {
                errors.push(ConstructionError::EmptyField { row, field });
            }
        }

        if let Some(first) = winning_row(table, row) {
            errors.push(ConstructionError::DeadRow { row, first });
        }
    }

    errors
}

/// The earliest row that always wins over row `row`, if there is one: the same
/// `from` and `event`, and no guard on either row. A way out after a command
/// is not a row this finds dead: which of those can never be taken is
/// [`ConstructionError::DeadAfterCommand`]'s to say.
fn winning_row<R, P>(table: &[Transition<R, P>], row: usize) -> Option<usize> {
    let dead = table.get(row)?;
    if dead.guard.is_some() || dead.exited.is_some() {
        return None;
    }

    table.iter().take(row).position(|earlier| {
        earlier.guard.is_none()
            && earlier.exited.is_none()
            && earlier.from == dead.from
            && earlier.event == dead.event
    })
}

/// **`STOL-verb`.** Add the commands' faults to `errors`: each state given
/// more than one command, once, in the order first named; then each way out
/// after a command out of a state that has none, in row order; then each way
/// out after a command that can never be taken, in row order.
fn check_commands<R, P>(
    commands: &[Command],
    table: &[Transition<R, P>],
    errors: &mut Vec<ConstructionError>,
) {
    let mut twice: Vec<&str> = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let state = command.state.as_str();
        let again = commands
            .iter()
            .skip(index + 1)
            .any(|later| later.state == state);
        if again && !twice.contains(&state) {
            twice.push(state);
        }
    }
    errors.extend(
        twice
            .into_iter()
            .map(|state| ConstructionError::TwoCommands {
                state: state.to_string(),
            }),
    );

    for (index, row) in table.iter().enumerate() {
        let commanded = commands.iter().any(|command| command.state == row.from);
        if row.exited.is_some() && !commanded {
            errors.push(ConstructionError::NoCommand {
                row: index,
                state: row.from.clone(),
                to: row.to.clone(),
            });
        }
    }

    // **`STOL-exit`.** The completed ways out of a state are a ladder, and so
    // are the failed ones (decision 0008): one written after a way out of
    // the same ending with no condition is never reached.
    for (index, row) in table.iter().enumerate() {
        let Some(exited) = row.exited else {
            continue;
        };
        let commanded = commands.iter().any(|command| command.state == row.from);
        let closed = table.iter().take(index).any(|earlier| {
            earlier.from == row.from && earlier.exited == Some(exited) && earlier.guard.is_none()
        });
        if commanded && closed {
            errors.push(ConstructionError::DeadAfterCommand {
                row: index,
                state: row.from.clone(),
                exited,
                to: row.to.clone(),
            });
        }
    }
}

/// **`STOL-exit`.** Add to `errors`, in row order, each way out of a state
/// with a command that is not after the command and is not its timeout:
/// only `completed`, `failed` and `after` may leave such a state (decision
/// 0021), for any other could take the record away before its command ends.
///
/// The parts say a timeout by its state alone, and its way out is a row with
/// a guard and no ending, as a `when` is. So in a state with a command, as
/// many guarded rows with no ending as the state has timeouts are read as
/// its timeouts, the last ones written; every other row with no ending is
/// refused.
fn check_beside_commands<R, P>(
    commands: &[Command],
    table: &[Transition<R, P>],
    timeouts: &[Timeout],
    errors: &mut Vec<ConstructionError>,
) {
    let beside = |row: &Transition<R, P>| {
        row.exited.is_none() && commands.iter().any(|command| command.state == row.from)
    };
    for (index, row) in table.iter().enumerate() {
        if !beside(row) {
            continue;
        }
        let timed = timeouts
            .iter()
            .filter(|timeout| timeout.state == row.from)
            .count();
        let later = table
            .iter()
            .skip(index + 1)
            .filter(|later| later.from == row.from && later.guard.is_some() && beside(later))
            .count();
        if row.guard.is_none() || later >= timed {
            errors.push(ConstructionError::BesideCommand {
                row: index,
                state: row.from.clone(),
                to: row.to.clone(),
            });
        }
    }
}

/// Add the manifest's own faults to `errors`: its name, then its endpoint.
fn check_manifest(manifest: &StolManifest, errors: &mut Vec<ConstructionError>) {
    let name = &manifest.name;
    let named = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !named {
        errors.push(ConstructionError::InvalidName { name: name.clone() });
    }

    let endpoint = &manifest.endpoint;
    if !is_http(endpoint) || endpoint.ends_with('/') {
        errors.push(ConstructionError::InvalidEndpoint {
            endpoint: endpoint.clone(),
        });
    }
}

/// Whether `url` names an http or https address.
fn is_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// One reason a stol cannot be built.
///
/// A row is named by its index in the table, counted from zero, so a reason
/// points at the row that has to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructionError {
    /// The table has no rows, so no record could ever move.
    EmptyTable,
    /// A row's `from`, `event` or `to` is the empty string.
    EmptyField {
        /// The row's index in the table.
        row: usize,
        /// Which field is empty: `"from"`, `"event"` or `"to"`.
        field: &'static str,
    },
    /// A row that can never match: an earlier row has the same `from` and
    /// `event`, and neither row has a guard. The first match
    /// wins, so this row is dead.
    DeadRow {
        /// The dead row's index in the table.
        row: usize,
        /// The index of the earlier row that always wins.
        first: usize,
    },
    /// The manifest's `name` is empty, or is not `[a-z0-9-]+`.
    InvalidName {
        /// The name, as the manifest gives it.
        name: String,
    },
    /// The manifest's `endpoint` is not an http(s) URL, or ends in `/`.
    InvalidEndpoint {
        /// The endpoint, as the manifest gives it.
        endpoint: String,
    },
    /// **`STOL-start`.** The weave names no start, so a record that
    /// comes in has nowhere to be placed.
    NoStart,
    /// A way out is written after a way out of the same state that has no
    /// condition. The ways out of a state are a ladder and the unconditioned
    /// one is always open, so this one can never be taken (decision 0008).
    DeadWayOut {
        /// The way out's index in the table: its row.
        row: usize,
        /// The state the way out leaves.
        state: String,
        /// The state the way out goes to.
        to: String,
    },
    /// **`STOL-start`.** The start is a state the stol does not have: the
    /// weave never opens it and no way out leads to it.
    UnknownStart {
        /// The start, as the weave gives it.
        state: String,
    },
    /// **`STOL-verb`.** A state is given more than one command. A state has
    /// at most one: two commands are two states.
    TwoCommands {
        /// The state given more than one command.
        state: String,
    },
    /// **`STOL-verb`.** A way out after a command leaves a state that has no
    /// command, so there is nothing for it to be after.
    NoCommand {
        /// The way out's index in the table: its row.
        row: usize,
        /// The state the way out leaves.
        state: String,
        /// The state the way out goes to.
        to: String,
    },
    /// **`STOL-exit`.** A way out after a command is written after one of
    /// the same ending, out of the same state, that has no condition. The
    /// completed ways out are a ladder, as are the failed ones, and the
    /// unconditioned one is always open, so this one can never be taken
    /// (decision 0008).
    DeadAfterCommand {
        /// The way out's index in the table: its row.
        row: usize,
        /// The state the way out leaves.
        state: String,
        /// The ending the way out is after.
        exited: Exited,
        /// The state the way out goes to.
        to: String,
    },
    /// **`STOL-exit`.** A way out of a state with a command is not after
    /// the command, and is not the state's timeout. Only `completed`, `failed`
    /// and `after` may leave a state with a command: any other could take
    /// the record away before its command ends.
    BesideCommand {
        /// The way out's index in the table: its row.
        row: usize,
        /// The state the way out leaves.
        state: String,
        /// The state the way out goes to.
        to: String,
    },
    /// **`STOL-say`.** A way out says a name the weave's `says` does not
    /// define, or says `trace`, which the stol says itself (decision 0046,
    /// point 5).
    UnknownSay {
        /// The way out's index in the table: its row.
        row: usize,
        /// The state the way out leaves.
        state: String,
        /// The state the way out goes to.
        to: String,
        /// The name it says.
        say: String,
    },
}

impl ConstructionError {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Construction
    }
}

impl fmt::Display for ConstructionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTable => write!(f, "the table has no rows"),
            Self::EmptyField { row, field } => write!(f, "row {row}: `{field}` is empty"),
            Self::DeadRow { row, first } => write!(
                f,
                "row {row}: never matches, row {first} has the same `from` and `event` and no guard"
            ),
            Self::InvalidName { name } => {
                write!(f, "manifest name {name:?} is empty or is not [a-z0-9-]+")
            }
            Self::InvalidEndpoint { endpoint } => write!(
                f,
                "manifest endpoint {endpoint:?} is not an http or https URL, or ends in `/`"
            ),
            Self::NoStart => write!(f, "the weave names no start"),
            Self::DeadWayOut { state, to, .. } => write!(
                f,
                "state {state:?}: the way out to {to:?} can never be taken, it is written after a way out with no condition"
            ),
            Self::UnknownStart { state } => {
                write!(f, "the start {state:?} is not a state the stol has")
            }
            Self::TwoCommands { state } => write!(
                f,
                "state {state:?} has more than one command; a state has at most one, and two commands are two states"
            ),
            Self::NoCommand { state, to, .. } => write!(
                f,
                "state {state:?}: a way out to {to:?} is after a command, and the state has none"
            ),
            Self::DeadAfterCommand {
                state, exited, to, ..
            } => {
                let ending = match exited {
                    Exited::Completed => "completed",
                    Exited::Failed => "failed",
                };
                write!(
                    f,
                    "state {state:?}: the {ending} way out to {to:?} can never be taken: it is written after one with no condition"
                )
            }
            Self::BesideCommand { state, to, .. } => write!(
                f,
                "state {state:?} has a command, and its way out to {to:?} is not after it: only completed, failed and after may leave a state with a command"
            ),
            Self::UnknownSay { state, to, say, .. } if say == crate::define::TRACE => write!(
                f,
                "state {state:?}: the way out to {to:?} says \"trace\", which the stol says itself; a way out says a name of its own, defined under `says`"
            ),
            Self::UnknownSay { state, to, say, .. } => write!(
                f,
                "state {state:?}: the way out to {to:?} says {say:?}, which `says` does not define; define it at the top, as in \"says\": {{ {say:?}: [] }}"
            ),
        }
    }
}

impl std::error::Error for ConstructionError {}
