//! The CI loom domain: candidates become admissions.
//!
//! The CI loom watches candidates produced by the dev loom. It runs the
//! candidate through the DFA: `queued -> testing -> admitted` when the merge,
//! type, and lint checks are green, or `testing -> rejected` when they are
//! not. Both ends are final: a candidate that was rejected comes back as a
//! new record, not by a row of this table.
//!
//! The loom is written once, by state, in [`definition`].
//!
//! Nothing names a move: a way out is known by where it leaves and where it
//! goes, `testing->admitted`. Each step tries the ways out of
//! [`definition`] from a candidate's state, in the order written, and takes
//! the first whose guard passes: admission is behind its gate and rejection
//! is taken otherwise.

use loom_core::{Expr, Stateful};
use serde::{Deserialize, Serialize};

use loom_engine::construct::Loom;
use loom_engine::define::Definition;

/// A dev-loom candidate offered to CI for admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// Unique candidate ID.
    pub id: String,
    /// Current DFA state: queued, testing, admitted, or rejected.
    pub state: String,
    /// Whether the merge check passed.
    pub merge_ok: bool,
    /// Whether the type check passed.
    pub type_ok: bool,
    /// Whether the lint check passed.
    pub lint_ok: bool,
    /// The repository the candidate's commit is in, when its sender says.
    #[serde(default)]
    pub repository: Option<String>,
    /// The branch the candidate's commit is at the head of, when its sender
    /// says.
    #[serde(default)]
    pub branch: Option<String>,
    /// The commit offered, when its sender says.
    #[serde(default)]
    pub head: Option<String>,
}

impl Stateful for Candidate {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

impl Candidate {
    /// Create a queued candidate whose checks have not passed yet.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            state: "queued".to_string(),
            merge_ok: false,
            type_ok: false,
            lint_ok: false,
            repository: None,
            branch: None,
            head: None,
        }
    }

    /// Return `true` only when the merge, type, and lint checks all pass.
    pub fn checks_green(&self) -> bool {
        self.merge_ok && self.type_ok && self.lint_ok
    }
}

/// **`LOOM-guard`.** The admission gate: the merge, type, and lint checks
/// are all green. The error names the first check that is not.
pub fn checks_are_green() -> Expr {
    Expr::All(vec![
        Expr::field("merge_ok"),
        Expr::field("type_ok"),
        Expr::field("lint_ok"),
    ])
}

/// **`LOOM-construct`.** The ci loom's definition, written by state as its
/// diagram is drawn.
///
/// A `testing` candidate is admitted when its checks are green and rejected
/// otherwise. `admitted` and `rejected` have no way out: a candidate that
/// was rejected comes back as a new record. No row names an effect: what the
/// loom writes is said by `produces`.
#[rustfmt::skip]
pub fn definition() -> Definition {
    Loom::define("ci")
        .gate("merge, type, and lint checks green")
        .entry("queued")
        .state("queued")
            .go("testing")
        .state("testing")
            .when(checks_are_green()).go("admitted")
            .otherwise().go("rejected")
        .consumes("candidate")
        .produces("admission").on_entering("admitted")
        .produces("rejection").on_entering("rejected")
}
