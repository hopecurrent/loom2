//! What the built-in looms carry in the envelopes they produce.
//!
//! `LOOM-effects`: a definition says what a loom produces on entering which
//! state, and a step returns that envelope when a record enters the state.
//! No row names an effect for it, and nothing is performed inside the step:
//! the host serves what was produced, and another loom takes it from there.
//!
//! The `record` of a produced envelope is the record that produced it, as it
//! stands, unless the loom gives a payload for the type. A payload is a pure
//! function of the record and the time it entered the state, so an
//! envelope's record may say something that follows from that time: a
//! `lease` says when it runs out.

use std::time::Duration;

use loom_engine::Payloads;
use serde::{Deserialize, Serialize};

use crate::domains::ci::Candidate;
use crate::domains::dev::WorkItem;

/// The record of a `lease` envelope: the work a claim hands out, and until
/// when it is handed out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    /// The ID of the work item leased.
    pub id: String,
    /// The repository the work is done in, when the work item says.
    pub repository: Option<String>,
    /// The commit the work starts from, when the work item says.
    pub base: Option<String>,
    /// Where in the repository the brief for the work is, when the work
    /// item says.
    pub brief_path: Option<String>,
    /// Path prefixes the work may modify.
    pub allowed_paths: Vec<String>,
    /// Tests that must go from red to green.
    pub red_tests: Vec<String>,
    /// When the lease runs out, in Unix milliseconds.
    pub lease_expiry: u64,
}

impl Lease {
    /// The lease on `item` that runs out at `lease_expiry`, in Unix
    /// milliseconds.
    #[must_use]
    pub fn of(item: &WorkItem, lease_expiry: u64) -> Self {
        Self {
            id: item.id.clone(),
            repository: item.repository.clone(),
            base: item.base.clone(),
            brief_path: item.brief_path.clone(),
            allowed_paths: item.allowed_paths.clone(),
            red_tests: item.red_tests.clone(),
            lease_expiry,
        }
    }
}

/// The dev loom's payloads, for its `lease` and `candidate` envelopes.
///
/// A `lease` says what a runner needs to do the work and until when the
/// work is its to do: see [`Lease`]. It runs out `lease` after the work item
/// entered the state that produces it, which is the length the dev
/// definition is given, so the two are handed the same one.
///
/// A `candidate` envelope's record is a queued [`Candidate`] with the work
/// item's ID. The finish gate has passed by then and nothing yet reports the
/// ci checks one by one, so all three are set, as the dev loom has always
/// sent them; real results are plan item 15.12.
#[must_use]
pub fn dev_payloads(lease: Duration) -> Payloads<WorkItem> {
    let lease_ms = u64::try_from(lease.as_millis()).unwrap_or(u64::MAX);
    // Both records are plain data: writing either as JSON cannot fail.
    Payloads::new()
        .with("lease", move |item: &WorkItem, entered_at| {
            let lease = Lease::of(item, entered_at.saturating_add(lease_ms));
            serde_json::to_value(lease).unwrap_or_default()
        })
        .with("candidate", |item: &WorkItem, _entered_at| {
            let mut candidate = Candidate::new(item.id.clone());
            candidate.merge_ok = true;
            candidate.type_ok = true;
            candidate.lint_ok = true;
            serde_json::to_value(candidate).unwrap_or_default()
        })
}
