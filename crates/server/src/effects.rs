//! What the built-in looms carry in the envelopes they produce.
//!
//! `LOOM-effects`: a definition says what a loom produces on entering which
//! state, and a step returns that envelope when a record enters the state.
//! No row names an effect for it, and nothing is performed inside the step:
//! the host serves what was produced, and another loom takes it from there.
//!
//! The `record` of a produced envelope is the record that produced it, as it
//! stands, unless the definition says what it carries
//! ([`Carries`](loom_engine::define::Carries)): fields of the record, fixed
//! values, and times counted from when the record entered the state. That
//! is data, in the definition, and no function here builds a payload. A
//! `lease` says when it runs out that way.
//!
//! What is left here is a Rust reading of one such record, for code that
//! wants its fields by name.

use serde::{Deserialize, Serialize};

/// The record of a `lease` envelope, as the dev definition says it is
/// carried: the work a claim hands out, and until when it is handed out.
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
