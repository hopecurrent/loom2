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

use loom_core::{LoomManifest, Transition};

use crate::failure::FailureKind;
use crate::record::{Defined, Payloads};

/// The row field that matches every state or every event.
const ANY: &str = "*";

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
    /// The state an arriving record is placed in when no entry of
    /// `entry_states` says otherwise.
    pub default_entry_state: String,
    /// The entry states that are not the default, each for one upstream or
    /// for one upstream and record type.
    pub entry_states: Vec<EntryState>,
    /// The record types the loom produces, each with the state a record
    /// enters to produce it.
    pub produces_on_entering: Vec<Produced>,
    /// Each timeout of the table: a state, and how long a record is in it
    /// before a way out of it opens. A step answers its next wake time from
    /// these.
    pub timeouts: Vec<Timeout>,
    /// How the `record` of each produced envelope is built. A record type
    /// with no payload carries the record that produced it, as it stands.
    pub payloads: Payloads<R>,
}

impl<R, P> LoomParts<R, P> {
    /// What a step reads of these parts.
    #[must_use]
    pub fn defined(&self) -> Defined<'_, R, P> {
        Defined::new(&self.table, &self.default_entry_state)
            .entering(&self.entry_states)
            .producing(&self.produces_on_entering)
            .timing(&self.timeouts)
            .carrying(&self.payloads)
            .produced_by(&self.manifest.id)
    }
}

/// An entry state that is not the default: where a record arriving from
/// `upstream` is placed (decision 0006).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryState {
    /// The name of the upstream the record arrives from.
    pub upstream: String,
    /// The record type this entry is for; `None` is every type the upstream
    /// sends.
    pub record_type: Option<String>,
    /// The state the record is placed in.
    pub state: String,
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
    default_entry_state: String,
    entry_states: Vec<EntryState>,
    produces_on_entering: Vec<Produced>,
    timeouts: Vec<Timeout>,
    payloads: Payloads<R>,
}

impl<R, P> Loom<R, P> {
    /// Build a loom from its parts, or say every reason it cannot be built.
    ///
    /// **`LOOM-construct`.** Every fault is reported, not only the first:
    /// table faults in row order, then each entry state the table does not
    /// know, the default first, then the manifest's name and endpoint, then
    /// the upstreams in the order given. Construction does no IO: no clock, no
    /// socket, no fetch. An upstream's own manifest is not read here.
    ///
    /// The loom keeps each upstream without its trailing slash.
    ///
    /// **`LOOM-entry`.** An entry state must be a state the table has a row
    /// from, or a state some row leads to: a record placed anywhere else is
    /// in a state the loom does not have. What is produced on entering a
    /// state is kept as given.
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
            default_entry_state,
            entry_states,
            produces_on_entering,
            timeouts,
            payloads,
        } = parts;

        let mut errors = check_table(&table, &effects);
        check_entry_states(&table, &default_entry_state, &entry_states, &mut errors);
        check_manifest(&manifest, &mut errors);
        let upstreams = check_upstreams(&upstreams, &manifest, &mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            manifest,
            table,
            upstreams,
            effects,
            default_entry_state,
            entry_states,
            produces_on_entering,
            timeouts,
            payloads,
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

    /// The state an arriving record is placed in by default.
    #[must_use]
    pub fn default_entry_state(&self) -> &str {
        &self.default_entry_state
    }

    /// The entry states that are not the default.
    #[must_use]
    pub fn entry_states(&self) -> &[EntryState] {
        &self.entry_states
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

    /// What a step reads of this loom.
    #[must_use]
    pub fn defined(&self) -> Defined<'_, R, P> {
        Defined::new(&self.table, &self.default_entry_state)
            .entering(&self.entry_states)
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
            ("from", Some(transition.from.as_str())),
            ("event", Some(transition.event.as_str())),
            ("to", transition.to.as_deref()),
        ];
        for (field, value) in fields {
            if value == Some("") {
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

/// Add to `errors` each entry state that is neither the `from` nor the `to`
/// of a row of `table`, the default first, then the others as given. A table
/// with no rows has no states at all, which is one fault and is said once.
fn check_entry_states<R, P>(
    table: &[Transition<R, P>],
    default_entry_state: &str,
    entry_states: &[EntryState],
    errors: &mut Vec<ConstructionError>,
) {
    if table.is_empty() {
        return;
    }
    let known = |state: &str| {
        table
            .iter()
            .any(|row| row.from == state || row.to.as_deref() == Some(state))
    };
    let entries = std::iter::once(default_entry_state)
        .chain(entry_states.iter().map(|entry| entry.state.as_str()));
    for state in entries {
        if !known(state) {
            errors.push(ConstructionError::UnknownEntryState {
                state: state.to_string(),
            });
        }
    }
}

/// The earliest row that always wins over row `row`, if there is one: the same
/// `from` and `event`, neither `"*"`, and no guard on either row.
fn winning_row<R, P>(table: &[Transition<R, P>], row: usize) -> Option<usize> {
    let dead = table.get(row)?;
    if dead.guard.is_some() || dead.from == ANY || dead.event == ANY {
        return None;
    }

    table.iter().take(row).position(|earlier| {
        earlier.guard.is_none() && earlier.from == dead.from && earlier.event == dead.event
    })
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
    ///
    /// `to: None` is the catch-all row that answers with an error, and is
    /// legal; an empty `to` is `Some("")`.
    EmptyField {
        /// The row's index in the table.
        row: usize,
        /// Which field is empty: `"from"`, `"event"` or `"to"`.
        field: &'static str,
    },
    /// A row that can never match: an earlier row has the same `from` and
    /// `event`, neither is `"*"`, and neither row has a guard. The first match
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
    /// The definition names no default entry state, so an arriving record
    /// has nowhere to be placed.
    NoDefaultEntryState,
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
    /// mentions it, or no row of the table leaves it or leads to it.
    UnknownEntryState {
        /// The entry state, as the definition gives it.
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
            Self::NoDefaultEntryState => write!(f, "the definition has no default entry state"),
            Self::DeadWayOut { state, to } => write!(
                f,
                "state {state:?}: the way out to {to:?} can never be taken, it is written after a way out with no condition"
            ),
            Self::UnknownEntryState { state } => {
                write!(f, "entry state {state:?} is not a state the loom has")
            }
        }
    }
}

impl std::error::Error for ConstructionError {}
