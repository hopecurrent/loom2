//! The four kinds of failure a loom can meet, and the error types that reach
//! one.
//!
//! A loom does not report a failure of one kind as another. A record it
//! cannot read ([`Unreadable`](crate::Unreadable)) and a gate's error are
//! input; an unreachable upstream is upstream; a store that fails is local; a
//! loom that cannot be built is construction. A failure reaches exactly one
//! kind.
//!
//! `FailureKind` is `#[non_exhaustive]` on purpose: a fifth kind is a minor
//! version bump for code outside this workspace, while every `match` in it
//! stays exhaustive and fails to compile until it is taught the new kind.

use std::fmt;

use crate::record::Unwritable;

/// What went wrong, in one of four kinds.
///
/// The kind carries no data. The message travels beside it, for the caller
/// and the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FailureKind {
    /// A record reached this loom and failed its own gate. It goes back to the
    /// caller; nothing is stored.
    Input,
    /// An upstream could not be polled. The cursor has not moved, so the next
    /// pass tries again.
    Upstream,
    /// The store or an effect failed. The pass aborts and the transition is not
    /// committed.
    Local,
    /// The loom could not be built. There is no loom to carry on with, so the
    /// process stops.
    Construction,
}

/// The reason the store could not be reached.
///
/// A poisoned lock means a thread panicked while holding it; the store's state
/// is no longer trustworthy, so nothing is written and the pass aborts.
#[derive(Debug)]
pub enum StoreError {
    /// A lock on the store was poisoned.
    Poisoned,
    /// The store could not be read.
    Unreadable {
        /// Why, in the store's own words.
        cause: String,
    },
    /// A record the store holds cannot be written as JSON, so it cannot be
    /// served.
    Unwritable(Unwritable),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Poisoned => write!(f, "record store poisoned"),
            Self::Unreadable { cause } => write!(f, "record store: {cause}"),
            Self::Unwritable(unwritable) => write!(f, "{unwritable}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl StoreError {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Local
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A poisoned store is local: the pass aborts and
    /// the transition is not committed.
    #[test]
    fn store_error_is_local() {
        assert_eq!(StoreError::Poisoned.kind(), FailureKind::Local);
        assert_eq!(StoreError::Poisoned.to_string(), "record store poisoned");
        let unreadable = StoreError::Unreadable {
            cause: "disk gone".to_string(),
        };
        assert_eq!(unreadable.kind(), FailureKind::Local);
        assert_eq!(unreadable.to_string(), "record store: disk gone");
    }

    /// Every kind reaches exactly one arm. The match
    /// has no wildcard, so a fifth kind fails to compile until it is given an
    /// arm; a duplicated arm is an unreachable pattern.
    #[test]
    fn every_failure_kind_reaches_exactly_one_arm() {
        fn arm(kind: FailureKind) -> &'static str {
            match kind {
                FailureKind::Input => "input",
                FailureKind::Upstream => "upstream",
                FailureKind::Local => "local",
                FailureKind::Construction => "construction",
            }
        }

        let mut arms = vec![
            arm(FailureKind::Input),
            arm(FailureKind::Upstream),
            arm(FailureKind::Local),
            arm(FailureKind::Construction),
        ];
        arms.sort_unstable();
        arms.dedup();
        assert_eq!(arms.len(), 4, "each kind reaches one arm: {arms:?}");
    }
}
