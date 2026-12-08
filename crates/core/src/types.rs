//! Core types shared across every loom. No domain knowledge here.

use serde::{Deserialize, Serialize};

/// A guard is a pure predicate over a record, the params, and the time now
/// in Unix milliseconds. Returns `None` to pass; `Some(reason)` to error.
///
/// The time is handed in, never read: a guard that asks whether a lease has
/// run out gives the same answer for the same three arguments.
pub type Guard<R, P = ()> = Box<dyn Fn(&R, &P, u64) -> Option<String> + Send + Sync>;

/// A condition is a pure predicate over a record and the time now, in Unix
/// milliseconds. It answers whether a trigger holds; it gives no reason.
pub type Condition<R> = fn(&R, u64) -> bool;

/// What fires a transition. Decision 0003: every transition says which.
pub enum Trigger<R> {
    /// Every loop pass.
    Pass,
    /// A loop pass in which the condition holds.
    When(Condition<R>),
    /// A record of the named type arriving.
    Record(&'static str),
}

impl<R> Trigger<R> {
    /// Whether a loop pass at `now` fires this trigger for `record`.
    ///
    /// A [`Trigger::Record`] never holds on a pass alone: only an arriving
    /// record fires it.
    pub fn holds(&self, record: &R, now: u64) -> bool {
        match self {
            Self::Pass => true,
            Self::When(condition) => condition(record, now),
            Self::Record(_) => false,
        }
    }

    /// The record type whose arrival fires this trigger, if it has one.
    pub fn record_type(&self) -> Option<&'static str> {
        match self {
            Self::Record(record_type) => Some(record_type),
            Self::Pass | Self::When(_) => None,
        }
    }
}

/// One row in a DFA table. Scanned in array order; first match wins.
pub struct Transition<R, P = ()> {
    /// State name this row matches, or `"*"` for catch-all.
    pub from: &'static str,
    /// Event name this row matches, or `"*"` for catch-all.
    pub event: &'static str,
    /// Optional guard function. `None` means always pass.
    pub guard: Option<Guard<R, P>>,
    /// Target state. `None` means an error (catch-all row).
    pub to: Option<&'static str>,
    /// Effect names the adapter must handle after a successful transition.
    pub effects: &'static [&'static str],
    /// What fires this row. `None` only on a row nothing fires by itself:
    /// the catch-all, or a table that is only ever walked by a named event.
    pub trigger: Option<Trigger<R>>,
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

/// An event that `decide()` emits — "try this move."
#[derive(Debug, Clone)]
pub struct Event<P = ()> {
    /// ID of the record to act on.
    pub record_id: String,
    /// Event name — must match a row in the transition table.
    pub kind: String,
    /// Parameters passed to guards and effects.
    pub params: P,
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

    struct Lease {
        expires: u64,
    }

    fn expired(lease: &Lease, now: u64) -> bool {
        now > lease.expires
    }

    /// **`LOOM-loop`.** A pass trigger holds on every pass.
    #[test]
    fn looms_loop_pass_trigger_always_holds() {
        let trigger: Trigger<Lease> = Trigger::Pass;

        assert!(trigger.holds(&Lease { expires: 0 }, 0));
        assert_eq!(trigger.record_type(), None);
    }

    /// **`LOOM-loop`.** A condition trigger holds only while its condition does.
    #[test]
    fn looms_loop_condition_trigger_follows_its_condition() {
        let trigger = Trigger::When(expired);
        let lease = Lease { expires: 100 };

        assert!(!trigger.holds(&lease, 100));
        assert!(trigger.holds(&lease, 101));
        assert_eq!(trigger.record_type(), None);
    }

    /// **`LOOM-loop`.** A record trigger never holds on a pass alone, and
    /// names the record type that fires it.
    #[test]
    fn looms_loop_record_trigger_waits_for_its_record() {
        let trigger: Trigger<Lease> = Trigger::Record("work-result");

        assert!(!trigger.holds(&Lease { expires: 0 }, u64::MAX));
        assert_eq!(trigger.record_type(), Some("work-result"));
    }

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
