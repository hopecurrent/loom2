//! The kinds of failure a loom can meet — the only thing policy branches on,
//! and the error types that answer with one.
//!
//! **`LOOM-failure-kinds`.** A loom MUST NOT report a failure of one kind as
//! another. A gate's error is input; an unreachable upstream is upstream; a
//! failed store or effect is local; a loom that cannot start is construction.
//! A failure MUST reach exactly one kind, and that kind MUST determine the
//! answer. That answer is `Action`.
//!
//! Four values, closed. `#[non_exhaustive]` is deliberate: a fifth kind is a
//! minor version bump for code outside this workspace, while every `match` in
//! it stays exhaustive and fails to compile until it is taught the new kind.

use std::fmt;

/// What went wrong, in the only dimension a policy is allowed to see.
///
/// The kind carries no data. The message travels beside it, because the kind
/// decides the answer and the message is for the caller and the log.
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

/// The reason input was refused at the loom's edge.
///
/// `Shape` is the loom's answer about an envelope's form; `Gate` is its answer
/// about the record's substance. Both are `FailureKind::Input`, because the
/// caller can fix either by sending something else.
#[derive(Debug)]
pub enum InputError {
    /// The envelope is malformed.
    Shape {
        /// The malformed field.
        field: String,
    },
    /// The loom's gate refused the record.
    Gate {
        /// Why the gate refused it.
        message: String,
    },
}

impl InputError {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Input
    }
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape { field } => write!(f, "invalid {field}"),
            Self::Gate { message } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for InputError {}

/// The reason the store could not be reached.
///
/// A poisoned lock means a thread panicked while holding it; the store's state
/// is no longer trustworthy, so nothing is written and the pass aborts.
#[derive(Debug)]
pub enum StoreError {
    /// A lock on the store was poisoned.
    Poisoned,
}

impl StoreError {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Local
    }
}

/// What policy answers with. Four values, closed, and none of them a number.
///
/// A status code is a wire fact and stays in `http.rs`; a policy decides what
/// happens next, not what the caller is told. `#[non_exhaustive]` for the same
/// reason as `FailureKind`: a fifth action is a minor version bump for code
/// outside this workspace, while every `match` in it stays exhaustive in-tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Action {
    /// Take the pass again from the same cursor. Nothing is committed, nothing
    /// is dropped.
    Retry,
    /// Stop this pass and leave the record where it was. The next pass starts
    /// from the same point.
    AbortPass,
    /// Stop the process. There is nothing left to carry on with.
    Exit,
    /// Answer the caller. `http.rs` chooses the status code.
    Answer,
}

/// The question a loom asks when something fails: given this kind, what next?
///
/// **`LOOM-failure-kinds`.** An impl answers one `Action` per failure. The
/// kind is the only input policy is allowed to branch on; the message travels
/// beside it so an override can log or park it without the answer depending on
/// the words. `&mut self` is deliberate: an override may keep state (a count, a
/// dead-letter buffer), and the default carries none.
pub trait FailurePolicy {
    /// Decide what happens after a failure of `kind`, described by `message`.
    fn on(&mut self, kind: FailureKind, message: &str) -> Action;
}

/// The floor: the answer every failure gets before a loom overrides it.
///
/// A unit struct, so it carries no state and cannot disagree with itself. The
/// match is exhaustive over `FailureKind`; a fifth kind fails to compile here
/// until it is given an answer.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultPolicy;

impl FailurePolicy for DefaultPolicy {
    fn on(&mut self, kind: FailureKind, _message: &str) -> Action {
        // The message is for the caller and the log; the kind decides.
        match kind {
            FailureKind::Input => Action::Answer,
            FailureKind::Upstream => Action::Retry,
            FailureKind::Local => Action::AbortPass,
            FailureKind::Construction => Action::Exit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{EffectError, UpstreamError};

    /// **`LOOM-failure-kinds`.** A malformed envelope is input: the caller can
    /// send something else.
    #[test]
    fn input_error_shape_is_input() {
        let error = InputError::Shape {
            field: "id".to_string(),
        };
        assert_eq!(error.kind(), FailureKind::Input);
    }

    /// **`LOOM-failure-kinds`.** A gate's refusal is input: the caller can send
    /// something else.
    #[test]
    fn input_error_gate_is_input() {
        let error = InputError::Gate {
            message: "not ready".to_string(),
        };
        assert_eq!(error.kind(), FailureKind::Input);
    }

    /// **`LOOM-failure-kinds`.** An unreachable or slow upstream is upstream:
    /// the cursor has not moved, so the next pass tries again.
    #[test]
    fn upstream_error_is_upstream() {
        let unreachable = UpstreamError::Unreachable {
            endpoint: "http://upstream.test".to_string(),
            cause: "connection refused".to_string(),
        };
        let timeout = UpstreamError::Timeout {
            endpoint: "http://upstream.test".to_string(),
        };
        assert_eq!(unreachable.kind(), FailureKind::Upstream);
        assert_eq!(timeout.kind(), FailureKind::Upstream);
    }

    /// **`LOOM-failure-kinds`.** A poisoned store is local: the pass aborts and
    /// the transition is not committed.
    #[test]
    fn store_error_is_local() {
        assert_eq!(StoreError::Poisoned.kind(), FailureKind::Local);
    }

    /// **`LOOM-failure-kinds`.** A failed effect is local: it did not happen,
    /// so the record must not be committed as though it had.
    #[test]
    fn effect_error_is_local() {
        let error = EffectError::Failed {
            effect: "comment".to_string(),
            record: "r-1".to_string(),
            cause: "adapter refused".to_string(),
        };
        assert_eq!(error.kind(), FailureKind::Local);
    }

    /// **`LOOM-failure-kinds`.** Every kind reaches exactly one arm. The match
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

    /// **`LOOM-failure-kinds`.** A failed gate is the caller's to answer.
    #[test]
    fn default_policy_answers_input() {
        assert_eq!(
            DefaultPolicy.on(FailureKind::Input, "gate rejected the record"),
            Action::Answer
        );
    }

    /// **`LOOM-failure-kinds`.** An unreachable upstream leaves the cursor put,
    /// so the pass is retried.
    #[test]
    fn default_policy_retries_upstream() {
        assert_eq!(
            DefaultPolicy.on(FailureKind::Upstream, "upstream timed out"),
            Action::Retry
        );
    }

    /// **`LOOM-failure-kinds`.** A failed store or effect aborts the pass, and
    /// nothing is committed.
    #[test]
    fn default_policy_aborts_local() {
        assert_eq!(
            DefaultPolicy.on(FailureKind::Local, "store is poisoned"),
            Action::AbortPass
        );
    }

    /// **`LOOM-failure-kinds`.** A loom that cannot be built has nothing left
    /// to carry on with, so the process stops.
    #[test]
    fn default_policy_exits_on_construction() {
        assert_eq!(
            DefaultPolicy.on(FailureKind::Construction, "empty table"),
            Action::Exit
        );
    }
}
