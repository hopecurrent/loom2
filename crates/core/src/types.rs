//! Core types shared across every loom. No domain knowledge here.

use serde::{Deserialize, Serialize};

/// A guard is a pure predicate over a record, the params, and the time now
/// in Unix milliseconds. Returns `None` to pass; `Some(reason)` to error.
///
/// The time is handed in, never read: a guard that asks whether a lease has
/// run out gives the same answer for the same three arguments.
pub type Guard<R, P = ()> = Box<dyn Fn(&R, &P, u64) -> Option<String> + Send + Sync>;

/// One row in a DFA table. `walk()` scans the rows in array order and the
/// first to match a named event wins; `step()` tries every row from a
/// record's state, and their order decides nothing.
///
/// `S` is how the row holds its names. A row written in source borrows them,
/// which is the default; a row built from a definition owns them (`String`),
/// because the name of an unnamed way out is computed.
pub struct Transition<R, P = (), S = &'static str> {
    /// State name this row matches, or `"*"` for catch-all.
    pub from: S,
    /// The row's name, or `"*"` for catch-all. A loop pass takes a row
    /// without being told its event; `walk()` matches on it.
    pub event: S,
    /// Optional guard function. `None` means always pass.
    pub guard: Option<Guard<R, P>>,
    /// Target state. `None` means an error (catch-all row).
    pub to: Option<S>,
    /// Effect names the adapter must handle after a successful transition.
    pub effects: &'static [&'static str],
}

/// Result of `walk()` for one (record, event) pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalkResult {
    /// Transition succeeded.
    Allowed {
        /// Target state.
        new_state: String,
        /// Effect names to apply, in declaration order.
        effects: Vec<String>,
    },
    /// Transition errored.
    Error {
        /// Guard's error message, or a descriptive reason if no row matched.
        reason: String,
    },
}

/// Result of `step()` for one record: what a loop pass does with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Exactly one transition from the record's state is open: take it.
    Moved {
        /// The transition's name.
        event: String,
        /// Target state.
        new_state: String,
        /// Effect names to apply, in declaration order.
        effects: Vec<String>,
    },
    /// No transition from the record's state is open. Not an error: the
    /// record stays where it is.
    Stays,
    /// More than one transition from the record's state is open, so the
    /// table does not say which to take. None is taken.
    Ambiguous {
        /// The record's state.
        state: String,
        /// The names of the open transitions, sorted, so the answer does not
        /// depend on the order of the table's rows.
        events: Vec<String>,
    },
}

impl Step {
    /// The error message of an ambiguous step, naming the state and the
    /// competing transitions; `None` for a step that is not ambiguous.
    pub fn ambiguity(&self) -> Option<String> {
        match self {
            Self::Ambiguous { state, events } => Some(format!(
                "ambiguous: {state:?} has more than one transition open: {}",
                events.join(", ")
            )),
            Self::Moved { .. } | Self::Stays => None,
        }
    }
}

/// Every record that moves between looms is wrapped in an envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope<R = serde_json::Value> {
    /// Unique record ID.
    pub id: String,
    /// Record type for routing: "work-item", "candidate", "finding", etc.
    #[serde(rename = "type")]
    pub envelope_type: String,
    /// Schema version for evolution.
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    /// Loom ID that produced this envelope.
    #[serde(rename = "producedBy")]
    pub produced_by: String,
    /// Unix milliseconds — cursor for polling.
    #[serde(rename = "producedAt")]
    pub produced_at: u64,
    /// Envelope IDs this record depends on.
    #[serde(rename = "dependsOn")]
    pub depends_on: Vec<String>,
    /// Domain payload.
    pub record: R,
}

/// A loom's public declaration — served at `/.well-known/loom.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoomManifest {
    /// Human-readable name, e.g. "dev-loom".
    pub name: String,
    /// Unique instance ID, e.g. "dev-loom::dawn-macbook".
    pub id: String,
    /// Record types this loom reads.
    pub consumes: Vec<String>,
    /// Record types this loom writes.
    pub produces: Vec<String>,
    /// Human-readable description of the gate.
    pub gate: String,
    /// URL where this loom is reachable.
    pub endpoint: String,
}

/// Trait for records that carry a state string.
pub trait Stateful {
    /// Return the current state.
    fn state(&self) -> &str;
    /// Set the state after a successful transition.
    fn set_state(&mut self, new_state: String);
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------
    // **`LOOM-envelope-fields`.** Every envelope MUST carry: id, type,
    // schemaVersion, producedBy, producedAt, dependsOn, record.
    // -----------------------------------------------------------------------

    /// **`LOOM-envelope-fields`.** Envelope with all required fields
    /// serializes and deserializes correctly.
    #[test]
    fn looms_envelope_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let env = Envelope {
            id: "ev-001".into(),
            envelope_type: "candidate".into(),
            schema_version: 1,
            produced_by: "dev-loom".into(),
            produced_at: 1700000000000,
            depends_on: vec!["ev-000".into()],
            record: serde_json::json!({"branch": "fix/auth", "head": "abc1234"}),
        };

        let json = serde_json::to_string(&env)?;
        let parsed: Envelope = serde_json::from_str(&json)?;

        assert_eq!(parsed.id, "ev-001");
        assert_eq!(parsed.envelope_type, "candidate");
        assert_eq!(parsed.schema_version, 1);
        assert_eq!(parsed.produced_by, "dev-loom");
        assert_eq!(parsed.produced_at, 1700000000000);
        assert_eq!(parsed.depends_on, vec!["ev-000"]);

        Ok(())
    }

    /// **`LOOM-envelope-fields`.** JSON uses the wire names (type, schemaVersion, etc.),
    /// not the Rust field names.
    #[test]
    fn looms_envelope_uses_wire_field_names() -> Result<(), Box<dyn std::error::Error>> {
        let json = r#"{
            "id": "ev-002",
            "type": "work-item",
            "schemaVersion": 1,
            "producedBy": "inbox",
            "producedAt": 1700000000000,
            "dependsOn": [],
            "record": {"kind": "fix"}
        }"#;

        let env: Envelope = serde_json::from_str(json)?;
        assert_eq!(env.envelope_type, "work-item");
        assert_eq!(env.produced_by, "inbox");
        assert_eq!(env.schema_version, 1);
        assert_eq!(env.produced_at, 1700000000000);

        Ok(())
    }

    // -----------------------------------------------------------------------
    // **`LOOM-manifest`.** Every loom MUST serve its manifest with: name, id,
    // consumes, produces, gate, endpoint.
    // -----------------------------------------------------------------------

    /// **`LOOM-manifest`.** Manifest serializes all required fields.
    #[test]
    fn looms_manifest_serializes_all_fields() -> Result<(), Box<dyn std::error::Error>> {
        let manifest = LoomManifest {
            name: "dev-loom".into(),
            id: "dev-loom::m1".into(),
            consumes: vec!["work-item".into()],
            produces: vec!["candidate".into()],
            gate: "tests green, allowed paths only".into(),
            endpoint: "http://localhost:3001".into(),
        };

        let json = serde_json::to_string(&manifest)?;
        let parsed: LoomManifest = serde_json::from_str(&json)?;

        assert_eq!(parsed.name, "dev-loom");
        assert_eq!(parsed.id, "dev-loom::m1");
        assert_eq!(parsed.consumes, vec!["work-item"]);
        assert_eq!(parsed.produces, vec!["candidate"]);
        assert_eq!(parsed.gate, "tests green, allowed paths only");
        assert_eq!(parsed.endpoint, "http://localhost:3001");

        Ok(())
    }

    // -----------------------------------------------------------------------
    // WalkResult equality
    // -----------------------------------------------------------------------

    #[test]
    fn walk_result_allowed_equality() {
        let a = WalkResult::Allowed {
            new_state: "leased".into(),
            effects: vec!["stamp".into()],
        };
        let b = WalkResult::Allowed {
            new_state: "leased".into(),
            effects: vec!["stamp".into()],
        };
        assert_eq!(a, b);
    }

    #[test]
    fn walk_result_error_equality() {
        let a = WalkResult::Error {
            reason: "nope".into(),
        };
        let b = WalkResult::Error {
            reason: "nope".into(),
        };
        assert_eq!(a, b);
    }
}
