//! The kinds of failure a loom can meet — the only thing policy branches on.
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
