//! The kinds of failure a loom can meet — the only thing policy branches on.
//!
//! **`LOOM-failure-kinds`.** A loom MUST NOT report a failure of one kind as
//! another. A gate's error is input; an unreachable upstream is upstream; a
//! failed store or effect is local; a loom that cannot start is construction.
//! A failure MUST reach exactly one kind, and that kind MUST determine the
//! answer.
//!
//! Four values, closed. `#[non_exhaustive]` is deliberate: a fifth kind is a
//! minor version bump for code outside this workspace, while every `match` in
//! it stays exhaustive and fails to compile until it is taught the new kind.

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
