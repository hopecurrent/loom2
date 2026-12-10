//! Construction — a loom that cannot be one is not built.
//!
//! **`LOOM-construct`.** A loom MUST NOT start when its table, manifest, or
//! effect set is internally inconsistent. It MUST report every inconsistency.
//!
//! Each way a definition can be wrong is one [`ConstructionError`] variant,
//! carrying what made it wrong. Every one is
//! [`FailureKind::Construction`]: there is no loom to carry on with.
//!
//! Everything here is pure: no network, no filesystem, no clock.

use std::fmt;

use loom_core::{Exited, LoomManifest, Transition, failure_type};
use serde::{Deserialize, Serialize};

use crate::failure::FailureKind;
use crate::record::{Defined, Payloads};

/// Everything a loom is built from, as plain data.
///
/// Nothing here is checked: any value can be written down. [`Loom::new`] is
/// what decides whether the parts make a loom.
pub struct LoomParts<R, P = ()> {
    /// The loom's public declaration. It is an input, checked against the
    /// rest; construction does not derive it.
    pub manifest: LoomManifest,
    /// The transitions the loom allows, in order; first match wins.
    pub table: Vec<Transition<R, P>>,
    /// The address of each upstream the loom polls.
    pub upstreams: Vec<String>,
    /// The name of every effect the loom's adapters declare.
    pub effects: Vec<String>,
    /// **`LOOM-start`.** The start: the state a record that comes in is
    /// placed in when nothing places it elsewhere (decision 0018, point 2).
    pub start: String,
    /// Every state the loom has, each once: the start, each state the
    /// definition opens, and each state a way out goes to.
    pub states: Vec<String>,
    /// **`LOOM-entry`.** Where the host places what arrives: one state for
    /// each source and record type it binds. A definition gives none: where
    /// a loom's records come from is not part of what it is, and the host
    /// fills these in. A posted or polled record bound to no state is
    /// placed at the start.
    pub bindings: Vec<Binding>,
    /// The record types the loom produces, each with the state a record
    /// enters to produce it.
    pub produces_on_entering: Vec<Produced>,
    /// Each timeout of the table: a state, and how long a record is in it
    /// before a way out of it opens. A step returns its next wake time from
    /// these.
    pub timeouts: Vec<Timeout>,
    /// How the `record` of each produced envelope is built. A record type
    /// with no payload carries the record that produced it, as it stands.
    pub payloads: Payloads<R>,
    /// Each effect a way out runs, with the results its command may give,
    /// in the order the ways out are written (decision 0016).
    pub runs: Vec<Run>,
    /// Each state's command, at most one for a state (`LOOM-verb`).
    pub commands: Vec<Command>,
}

impl<R, P> LoomParts<R, P> {
    /// What a step reads of these parts.
    #[must_use]
    pub fn defined(&self) -> Defined<'_, R, P> {
        Defined::new(&self.table)
            .commanding(&self.commands)
            .starting(&self.start)
            .bound(&self.bindings)
            .producing(&self.produces_on_entering)
            .timing(&self.timeouts)
            .carrying(&self.payloads)
            .produced_by(&self.manifest.id)
    }
}

/// Where a record arrives from, as the host knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// It was posted to the loom: handed in by whoever sent it.
    Posted,
    /// It was polled from the upstream at this address, with no trailing
    /// slash.
    Upstream(String),
    /// It is the result of the leaf the host binds to the effect of this
    /// name.
    Leaf(String),
}

impl Source {
    /// The upstream at `address`, without its trailing slash.
    #[must_use]
    pub fn upstream(address: &str) -> Self {
        Self::Upstream(address.trim_end_matches('/').to_string())
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Posted => write!(f, "posted"),
            Self::Upstream(address) => write!(f, "upstream {address:?}"),
            Self::Leaf(effect) => write!(f, "leaf {effect:?}"),
        }
    }
}

/// **`LOOM-entry`.** One thing a host says about where records are placed:
/// a record of `record_type` arriving from `source` is placed in `state`.
///
/// A posted or polled record of a type no binding names is placed at the
/// start (decision 0020, point 8). A leaf's result no binding names is not
/// placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Where the record arrives from.
    pub source: Source,
    /// The record type the binding is for.
    pub record_type: String,
    /// The state the record is placed in: any state the loom has.
    pub state: String,
}

impl Binding {
    /// A posted record of `record_type` is placed in `state`.
    #[must_use]
    pub fn posted(record_type: impl Into<String>, state: impl Into<String>) -> Self {
        Self {
            source: Source::Posted,
            record_type: record_type.into(),
            state: state.into(),
        }
    }

    /// A record of `record_type` polled from the upstream at `address` is
    /// placed in `state`.
    #[must_use]
    pub fn upstream(
        address: &str,
        record_type: impl Into<String>,
        state: impl Into<String>,
    ) -> Self {
        Self {
            source: Source::upstream(address),
            record_type: record_type.into(),
            state: state.into(),
        }
    }

    /// A record of `record_type` given by the leaf of `effect` is placed
    /// in `state`.
    #[must_use]
    pub fn leaf(
        effect: impl Into<String>,
        record_type: impl Into<String>,
        state: impl Into<String>,
    ) -> Self {
        Self {
            source: Source::Leaf(effect.into()),
            record_type: record_type.into(),
            state: state.into(),
        }
    }
}

/// The address of each upstream `bindings` name, once each, in the order
/// first named.
#[must_use]
pub fn bound_upstreams(bindings: &[Binding]) -> Vec<String> {
    let mut upstreams: Vec<String> = Vec::new();
    for binding in bindings {
        if let Source::Upstream(address) = &binding.source
            && !upstreams.contains(address)
        {
            upstreams.push(address.clone());
        }
    }
    upstreams
}

/// A record type the loom produces, and the state a record enters to produce
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Produced {
    /// The record type produced.
    pub record_type: String,
    /// The state whose entry produces it.
    pub on_entering: String,
}

/// An effect a way out runs, and the results its command may give (decision
/// 0016). Each result is a record type that arrives naming the record that
/// ran the effect. An effect with no results is not waited for.
///
/// In a definition's JSON document it is written
/// `{ "effect": "land", "results": ["landed", "refused"] }`, and a run that
/// carries its command `{ "effect": "check", "results": ["green", "red"],
/// "sh": "./check" }` (decision 0017).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// The effect's name.
    pub effect: String,
    /// The record types the effect's command may reply with.
    pub results: Vec<String>,
    /// The command the run carries, a shell command line: the effect's
    /// command when the host document names none (decision 0017).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sh: Option<String>,
}

/// **`LOOM-verb`.** How a state's command is run: the three verbs differ only
/// in what is done with what comes back. What comes back is never a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// The record is left as it was; the ways out may test how the command
    /// ended.
    Run,
    /// The record is replaced by what the command printed, on exit status 0
    /// only (`LOOM-take`); the ways out may test how the command ended and
    /// the new record.
    Take,
    /// The record is left as it was; the ways out may test how the command
    /// ended and what it printed, for one try only (`LOOM-query`).
    Query,
}

/// **`LOOM-verb`.** A state's command: the state it is run in, its verb, and
/// its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// The state whose command this is. A record that enters it starts it.
    pub state: String,
    /// How the command is run.
    pub verb: Verb,
    /// The line the definition gives, kept as written. What a host does
    /// with it is the host's: the engine never reads it.
    pub line: Line,
}

/// **`LOOM-verb`.** A command as the definition writes it (decision 0020,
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

/// A loom whose parts have been checked against each other.
///
/// Every field is private and [`Loom::new`] is the only way to obtain one, so
/// a `Loom` that exists has passed every check.
pub struct Loom<R, P = ()> {
    manifest: LoomManifest,
    table: Vec<Transition<R, P>>,
    upstreams: Vec<String>,
    effects: Vec<String>,
    start: String,
    states: Vec<String>,
    bindings: Vec<Binding>,
    produces_on_entering: Vec<Produced>,
    timeouts: Vec<Timeout>,
    payloads: Payloads<R>,
    runs: Vec<Run>,
    commands: Vec<Command>,
}

impl<R, P> Loom<R, P> {
    /// Build a loom from its parts, or say every reason it cannot be built.
    ///
    /// **`LOOM-construct`.** Every fault is reported, not only the first:
    /// table faults in row order, then each state given more than one
    /// command, then each way out after a command out of a state with none
    /// (`LOOM-verb`), then each way out after a command that can never be
    /// taken (`LOOM-exit`), in row order, then each way out of a state with
    /// a command that is neither after it nor its timeout, in row order,
    /// then the manifest's name and endpoint,
    /// then the upstreams in the order given, then the bindings in the
    /// order given. Construction does no IO: no clock, no socket, no fetch.
    /// An upstream's own manifest is not read here.
    ///
    /// The loom keeps each upstream without its trailing slash.
    ///
    /// **`LOOM-entry`.** A binding places what arrives in a state, and that
    /// state must be one the loom has, the start or one of its states: a
    /// binding to any other is a fault, which names the binding and the
    /// state. A bound state need not be one a row leaves or leads to: a
    /// record that arrives may be parked where it is placed. A definition
    /// says which states it has and which is the start; see
    /// [`Definition::parts`](crate::define::Definition::parts). What is
    /// produced on entering a state is kept as given.
    ///
    /// The loom keeps an upstream a binding names without its trailing
    /// slash, as it keeps each upstream.
    ///
    /// # Errors
    ///
    /// One [`ConstructionError`] for each fault found, in the order above.
    pub fn new(parts: LoomParts<R, P>) -> Result<Self, Vec<ConstructionError>> {
        let LoomParts {
            manifest,
            table,
            upstreams,
            effects,
            start,
            states,
            bindings,
            produces_on_entering,
            timeouts,
            payloads,
            runs,
            commands,
        } = parts;

        let mut errors = check_table(&table, &effects);
        check_commands(&commands, &table, &mut errors);
        check_beside_commands(&commands, &table, &timeouts, &mut errors);
        check_manifest(&manifest, &mut errors);
        let upstreams = check_upstreams(&upstreams, &manifest, &mut errors);
        let bindings = check_bindings(bindings, &start, &states, &mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            manifest,
            table,
            upstreams,
            effects,
            start,
            states,
            bindings,
            produces_on_entering,
            timeouts,
            payloads,
            runs,
            commands,
        })
    }

    /// The loom's public declaration.
    #[must_use]
    pub fn manifest(&self) -> &LoomManifest {
        &self.manifest
    }

    /// The transitions the loom allows, in order.
    #[must_use]
    pub fn table(&self) -> &[Transition<R, P>] {
        &self.table
    }

    /// The address of each upstream the loom polls.
    #[must_use]
    pub fn upstreams(&self) -> &[String] {
        &self.upstreams
    }

    /// The name of every effect the loom's adapters declare.
    #[must_use]
    pub fn effects(&self) -> &[String] {
        &self.effects
    }

    /// **`LOOM-start`.** The start: where a record that comes in is placed
    /// when nothing places it elsewhere.
    #[must_use]
    pub fn start(&self) -> &str {
        &self.start
    }

    /// Every state the loom has, as its parts give them.
    #[must_use]
    pub fn states(&self) -> &[String] {
        &self.states
    }

    /// Where the host places what arrives: a state for each source and
    /// record type it binds.
    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The record types bound for `source`, in the order bound: for an
    /// upstream, the types it is polled for.
    pub fn bound_types<'a>(&'a self, source: &'a Source) -> impl Iterator<Item = &'a str> {
        self.bindings
            .iter()
            .filter(move |binding| binding.source == *source)
            .map(|binding| binding.record_type.as_str())
    }

    /// The record types the loom produces, each with the state a record
    /// enters to produce it.
    #[must_use]
    pub fn produces_on_entering(&self) -> &[Produced] {
        &self.produces_on_entering
    }

    /// Each timeout of the table: a state, and how long a record is in it
    /// before a way out of it opens.
    #[must_use]
    pub fn timeouts(&self) -> &[Timeout] {
        &self.timeouts
    }

    /// Each effect a way out runs, with the results its command may give,
    /// in the order the ways out are written.
    #[must_use]
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// The results the run of `effect` declares, in the order written: the
    /// ones its command may give, and the order its exit status picks them
    /// in. Empty when the run declares none, or no way out runs `effect`.
    /// Every way out that runs an effect declares the same results
    /// ([`ConstructionError::RunsDisagree`]).
    #[must_use]
    pub fn results(&self, effect: &str) -> &[String] {
        self.runs
            .iter()
            .find(|run| run.effect == effect)
            .map_or(&[], |run| run.results.as_slice())
    }

    /// **`LOOM-entry`.** Whether a record of `record_type` given by the
    /// leaf of `effect` is one the loom receives: a result the run of
    /// `effect` declares, or the host's record that its command broke. A
    /// declared result need not be consumed: the manifest's `consumes` says
    /// what other looms may send.
    #[must_use]
    pub fn declares_result(&self, effect: &str, record_type: &str) -> bool {
        self.runs.iter().any(|run| run.effect == effect)
            && (self
                .results(effect)
                .iter()
                .any(|result| result == record_type)
                || record_type == failure_type(effect))
    }

    /// **`LOOM-verb`.** Each state's command, at most one for a state.
    #[must_use]
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// **`LOOM-verb`.** The command of `state`, when it has one.
    #[must_use]
    pub fn command(&self, state: &str) -> Option<&Command> {
        self.commands.iter().find(|command| command.state == state)
    }

    /// What a step reads of this loom.
    #[must_use]
    pub fn defined(&self) -> Defined<'_, R, P> {
        Defined::new(&self.table)
            .commanding(&self.commands)
            .starting(&self.start)
            .bound(&self.bindings)
            .producing(&self.produces_on_entering)
            .timing(&self.timeouts)
            .carrying(&self.payloads)
            .produced_by(&self.manifest.id)
    }
}

/// Every fault in `table`, in row order; within a row: empty fields, a dead
/// row, then undeclared effects in declaration order.
fn check_table<R, P>(table: &[Transition<R, P>], effects: &[String]) -> Vec<ConstructionError> {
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

        for effect in &transition.effects {
            if !effects.contains(effect) {
                errors.push(ConstructionError::UnknownEffect {
                    row,
                    effect: effect.clone(),
                });
            }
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

/// **`LOOM-verb`.** Add the commands' faults to `errors`: each state given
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

    for row in table {
        let commanded = commands.iter().any(|command| command.state == row.from);
        if row.exited.is_some() && !commanded {
            errors.push(ConstructionError::NoCommand {
                state: row.from.clone(),
                to: row.to.clone(),
            });
        }
    }

    // **`LOOM-exit`.** The passed ways out of a state are a ladder, and so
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
                state: row.from.clone(),
                exited,
                to: row.to.clone(),
            });
        }
    }
}

/// **`LOOM-exit`.** Add to `errors`, in row order, each way out of a state
/// with a command that is not after the command and is not its timeout:
/// only `passed`, `failed` and `after` may leave such a state (decision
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
                state: row.from.clone(),
                to: row.to.clone(),
            });
        }
    }
}

/// Add the manifest's own faults to `errors`: its name, then its endpoint.
fn check_manifest(manifest: &LoomManifest, errors: &mut Vec<ConstructionError>) {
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

/// Add the upstreams' faults to `errors`, in the order the upstreams are
/// given, and return the endpoints that are sound, without a trailing slash.
///
/// A loom that consumes a type and has no upstream is sound: the first loom in
/// a weave takes its records by `POST /records`.
fn check_upstreams(
    upstreams: &[String],
    manifest: &LoomManifest,
    errors: &mut Vec<ConstructionError>,
) -> Vec<String> {
    let mut endpoints: Vec<String> = Vec::with_capacity(upstreams.len());

    for url in upstreams {
        match upstream_endpoint(url) {
            Ok(endpoint) if endpoints.contains(&endpoint) => {
                errors.push(ConstructionError::DuplicateUpstream { url: endpoint });
            }
            Ok(endpoint) => endpoints.push(endpoint),
            Err(error) => errors.push(error),
        }
    }

    if let (Some(upstream), true) = (upstreams.first(), manifest.consumes.is_empty()) {
        errors.push(ConstructionError::UpstreamWithoutConsumes {
            upstream: upstream.clone(),
        });
    }

    endpoints
}

/// Add to `errors` each binding to a state that is neither `start` nor one
/// of `states`, in the order the bindings are given, and return the
/// bindings with each upstream's address without a trailing slash.
fn check_bindings(
    bindings: Vec<Binding>,
    start: &str,
    states: &[String],
    errors: &mut Vec<ConstructionError>,
) -> Vec<Binding> {
    bindings
        .into_iter()
        .map(|mut binding| {
            if let Source::Upstream(address) = &binding.source {
                binding.source = Source::upstream(address);
            }
            if binding.state != start && !states.contains(&binding.state) {
                errors.push(ConstructionError::NotAnEntryState {
                    source: binding.source.clone(),
                    record_type: binding.record_type.clone(),
                    state: binding.state.clone(),
                });
            }
            binding
        })
        .collect()
}

/// Register the endpoints this loom polls.
///
/// An upstream is an http(s) endpoint; its manifest is read from
/// `<endpoint>/.well-known/loom.json`, so discovery needs no central list
/// (`LOOM-weave-no-orchestrator`). Returns the endpoints in argument order,
/// without a trailing slash.
///
/// # Errors
///
/// [`ConstructionError::InvalidUpstream`] for the first URL that is not
/// http(s).
pub fn register_upstreams(urls: &[String]) -> Result<Vec<String>, ConstructionError> {
    urls.iter().map(|url| upstream_endpoint(url)).collect()
}

/// One upstream's endpoint, without a trailing slash.
fn upstream_endpoint(url: &str) -> Result<String, ConstructionError> {
    if is_http(url) {
        Ok(url.trim_end_matches('/').to_string())
    } else {
        Err(ConstructionError::InvalidUpstream {
            url: url.to_string(),
        })
    }
}

/// Whether `url` names an http or https address.
fn is_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// One reason a loom cannot be built.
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
    /// A row names an effect no adapter declares.
    UnknownEffect {
        /// The row's index in the table.
        row: usize,
        /// The effect's name, as the row declares it.
        effect: String,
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
    /// An upstream is not an http(s) URL, so no manifest can be read from it.
    InvalidUpstream {
        /// The upstream, as it was given.
        url: String,
    },
    /// The same upstream is registered twice.
    DuplicateUpstream {
        /// The repeated upstream, without a trailing slash.
        url: String,
    },
    /// An upstream is registered, and the manifest consumes nothing, so there
    /// is nothing to poll it for.
    UpstreamWithoutConsumes {
        /// The first upstream registered.
        upstream: String,
    },
    /// The definition names no entry state, so an arriving record has
    /// nowhere to be placed.
    NoEntryState,
    /// A way out is written after a way out of the same state that has no
    /// condition. The ways out of a state are a ladder and the unconditioned
    /// one is always open, so this one can never be taken (decision 0008).
    DeadWayOut {
        /// The state the way out leaves.
        state: String,
        /// The state the way out goes to.
        to: String,
    },
    /// An entry state is one the loom does not have: the definition never
    /// opens it and no way out leads to it.
    UnknownEntryState {
        /// The entry state, as the definition gives it.
        state: String,
    },
    /// A way out runs an effect into `state`, declaring `result` as one of
    /// its results, and no way out of `state` waits for that result to
    /// arrive (decision 0016). A record there would never hear it.
    ResultNotWaitedFor {
        /// The state the way out that runs the effect leads to.
        state: String,
        /// The effect run.
        effect: String,
        /// The result no way out of `state` waits for.
        result: String,
    },
    /// A way out runs an effect into `state`, declaring results, and no way
    /// out of `state` waits for `failed` of the effect (decision 0016). A
    /// record there would not move when the effect's command broke.
    FailureNotHandled {
        /// The state the way out that runs the effect leads to.
        state: String,
        /// The effect whose failure is not handled.
        effect: String,
    },
    /// A way out of `state` waits for a record of `record_type` to arrive,
    /// and nothing can cause one: no run declares it as a result and the
    /// definition does not consume it.
    NothingCausesArrival {
        /// The state the way out leaves.
        state: String,
        /// The record type waited for.
        record_type: String,
    },
    /// Two ways out run the same effect and declare different results. The
    /// host reads a command's result against one list, and its exit status
    /// picks by position in it, so an effect's results are said the same
    /// wherever it is run.
    RunsDisagree {
        /// The effect run.
        effect: String,
        /// The results the first way out that runs it declares.
        first: Vec<String>,
        /// The results a later way out declares.
        other: Vec<String>,
    },
    /// A way out of `state` waits for `failed` of an effect no way out
    /// runs, so it can never fail.
    NoWayOutRunsEffect {
        /// The state the way out leaves.
        state: String,
        /// The effect named.
        effect: String,
    },
    /// **`LOOM-verb`.** A state is given more than one command. A state has
    /// at most one: two commands are two states.
    TwoCommands {
        /// The state given more than one command.
        state: String,
    },
    /// **`LOOM-verb`.** A way out after a command leaves a state that has no
    /// command, so there is nothing for it to be after.
    NoCommand {
        /// The state the way out leaves.
        state: String,
        /// The state the way out goes to.
        to: String,
    },
    /// **`LOOM-exit`.** A way out after a command is written after one of
    /// the same ending, out of the same state, that has no condition. The
    /// passed ways out are a ladder, as are the failed ones, and the
    /// unconditioned one is always open, so this one can never be taken
    /// (decision 0008).
    DeadAfterCommand {
        /// The state the way out leaves.
        state: String,
        /// The ending the way out is after.
        exited: Exited,
        /// The state the way out goes to.
        to: String,
    },
    /// **`LOOM-exit`.** A way out of a state with a command is not after
    /// the command, and is not the state's timeout. Only `passed`, `failed`
    /// and `after` may leave a state with a command: any other could take
    /// the record away before its command ends.
    BesideCommand {
        /// The state the way out leaves.
        state: String,
        /// The state the way out goes to.
        to: String,
    },
    /// The host binds a source and record type to a state the loom does not
    /// have.
    NotAnEntryState {
        /// Where the bound records arrive from.
        source: Source,
        /// The record type bound.
        record_type: String,
        /// The state it is bound to.
        state: String,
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
            Self::UnknownEffect { row, effect } => {
                write!(f, "row {row}: no adapter declares effect {effect:?}")
            }
            Self::InvalidName { name } => {
                write!(f, "manifest name {name:?} is empty or is not [a-z0-9-]+")
            }
            Self::InvalidEndpoint { endpoint } => write!(
                f,
                "manifest endpoint {endpoint:?} is not an http or https URL, or ends in `/`"
            ),
            Self::InvalidUpstream { url } => {
                write!(f, "upstream {url:?} is not an http or https URL")
            }
            Self::DuplicateUpstream { url } => write!(f, "upstream {url:?} is registered twice"),
            Self::UpstreamWithoutConsumes { upstream } => write!(
                f,
                "upstream {upstream:?} is registered but the manifest consumes nothing"
            ),
            Self::NoEntryState => write!(f, "the definition names no entry state"),
            Self::DeadWayOut { state, to } => write!(
                f,
                "state {state:?}: the way out to {to:?} can never be taken, it is written after a way out with no condition"
            ),
            Self::UnknownEntryState { state } => {
                write!(f, "entry state {state:?} is not a state the loom has")
            }
            Self::ResultNotWaitedFor {
                state,
                effect,
                result,
            } => write!(
                f,
                "state {state:?}: a way out into it runs {effect:?}, which may result {result:?}, and no way out of {state:?} waits for it; add `when(arrived({result:?}))` there, or take {result:?} off the results of {effect:?}"
            ),
            Self::FailureNotHandled { state, effect } => write!(
                f,
                "state {state:?}: a way out into it runs {effect:?}, and no way out of {state:?} waits for `failed({effect:?})`; add one there, so a record is not left waiting when the command of {effect:?} breaks"
            ),
            Self::NothingCausesArrival { state, record_type } => write!(
                f,
                "state {state:?}: a way out waits for {record_type:?} to arrive, and nothing can cause one; declare {record_type:?} as a result of a run, or say the definition consumes it"
            ),
            Self::RunsDisagree {
                effect,
                first,
                other,
            } => write!(
                f,
                "effect {effect:?} is run declaring {first:?}, and run again declaring {other:?}; an effect's results are the same wherever it is run"
            ),
            Self::NoWayOutRunsEffect { state, effect } => write!(
                f,
                "state {state:?}: a way out waits for `failed({effect:?})`, and no way out runs {effect:?}; run it, or name the effect that is run"
            ),
            Self::TwoCommands { state } => write!(
                f,
                "state {state:?} has more than one command; a state has at most one, and two commands are two states"
            ),
            Self::NoCommand { state, to } => write!(
                f,
                "state {state:?}: a way out to {to:?} is after a command, and the state has none"
            ),
            Self::DeadAfterCommand { state, exited, to } => {
                let ending = match exited {
                    Exited::Passed => "passed",
                    Exited::Failed => "failed",
                };
                write!(
                    f,
                    "state {state:?}: the {ending} way out to {to:?} can never be taken: it is written after one with no condition"
                )
            }
            Self::BesideCommand { state, to } => write!(
                f,
                "state {state:?} has a command, and its way out to {to:?} is not after it: only passed, failed and after may leave a state with a command"
            ),
            Self::NotAnEntryState {
                source,
                record_type,
                state,
            } => write!(
                f,
                "{source}: {record_type:?} records are bound to {state:?}, which is not a state the loom has"
            ),
        }
    }
}

impl std::error::Error for ConstructionError {}
