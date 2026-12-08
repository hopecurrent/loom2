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

use crate::engine::RecordSet;
use crate::failure::FailureKind;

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
    /// The records the loom starts with.
    pub records: RecordSet<R>,
    /// The address of each upstream the loom polls.
    pub upstreams: Vec<String>,
    /// The name of every effect the loom's adapters declare.
    pub effects: Vec<String>,
}

/// A loom whose parts have been checked against each other.
///
/// Every field is private and [`Loom::new`] is the only way to obtain one, so
/// a `Loom` that exists has passed every check.
pub struct Loom<R, P = ()> {
    manifest: LoomManifest,
    table: Vec<Transition<R, P>>,
    records: RecordSet<R>,
    upstreams: Vec<String>,
    effects: Vec<String>,
}

impl<R, P> Loom<R, P> {
    /// Build a loom from its parts, or say every reason it cannot be built.
    ///
    /// **`LOOM-construct`.** Every fault is reported, not only the first:
    /// table faults in row order. Construction does no IO: no clock, no
    /// socket, no fetch.
    ///
    /// # Errors
    ///
    /// One [`ConstructionError`] for each fault found, in the order above.
    pub fn new(parts: LoomParts<R, P>) -> Result<Self, Vec<ConstructionError>> {
        let LoomParts {
            manifest,
            table,
            records,
            upstreams,
            effects,
        } = parts;

        let errors = check_table(&table, &effects);
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            manifest,
            table,
            records,
            upstreams,
            effects,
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

    /// The records the loom holds.
    #[must_use]
    pub fn records(&self) -> &RecordSet<R> {
        &self.records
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
}

/// Every fault in `table`, in row order; within a row: empty fields, a
/// missing trigger, a dead row, then undeclared effects in declaration order.
fn check_table<R, P>(table: &[Transition<R, P>], effects: &[String]) -> Vec<ConstructionError> {
    let mut errors = Vec::new();

    if table.is_empty() {
        errors.push(ConstructionError::EmptyTable);
    }

    for (row, transition) in table.iter().enumerate() {
        let fields = [
            ("from", Some(transition.from)),
            ("event", Some(transition.event)),
            ("to", transition.to),
        ];
        for (field, value) in fields {
            if value == Some("") {
                errors.push(ConstructionError::EmptyField { row, field });
            }
        }

        if transition.to.is_some() && transition.trigger.is_none() {
            errors.push(ConstructionError::MissingTrigger { row });
        }

        if let Some(first) = winning_row(table, row) {
            errors.push(ConstructionError::DeadRow { row, first });
        }

        for effect in transition.effects {
            if !effects.iter().any(|declared| declared == effect) {
                errors.push(ConstructionError::UnknownEffect {
                    row,
                    effect: (*effect).to_string(),
                });
            }
        }
    }

    errors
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
    /// A row goes to a state and says nothing about what fires it.
    ///
    /// Only the catch-all row (`to: None`) may have no trigger.
    MissingTrigger {
        /// The row's index in the table.
        row: usize,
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
            Self::MissingTrigger { row } => {
                write!(f, "row {row}: goes to a state but has no trigger")
            }
            Self::DeadRow { row, first } => write!(
                f,
                "row {row}: never matches, row {first} has the same `from` and `event` and no guard"
            ),
            Self::UnknownEffect { row, effect } => {
                write!(f, "row {row}: no adapter declares effect {effect:?}")
            }
        }
    }
}

impl std::error::Error for ConstructionError {}
