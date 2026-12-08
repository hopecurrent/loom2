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

use crate::failure::FailureKind;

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
