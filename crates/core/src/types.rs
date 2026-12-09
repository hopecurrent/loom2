//! Core types shared across every loom. No domain knowledge here.

use std::ops::Deref;

use serde::{Deserialize, Serialize};

/// The times a guard is handed, both in Unix milliseconds: the time now, and
/// the time the record entered the state it is in.
///
/// Neither is read from a clock or from the record: whoever holds the record
/// keeps when it entered its state, and hands that in beside `now`. A bare
/// time converts to one with nothing elapsed, a record that has only just
/// entered its state, which is what an arriving envelope is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    /// The time now.
    pub now: u64,
    /// When the record entered the state it is in.
    pub entered_at: u64,
}

impl Times {
    /// The time `now`, for a record that entered its state at that moment.
    #[must_use]
    pub const fn at(now: u64) -> Self {
        Self {
            now,
            entered_at: now,
        }
    }

    /// The same time now, for a record that entered its state at
    /// `entered_at`.
    #[must_use]
    pub const fn entered(self, entered_at: u64) -> Self {
        Self {
            now: self.now,
            entered_at,
        }
    }

    /// How long the record has been in its state, in milliseconds. A record
    /// said to have entered after `now` has been there no time at all.
    #[must_use]
    pub const fn in_state(self) -> u64 {
        self.now.saturating_sub(self.entered_at)
    }
}

impl From<u64> for Times {
    /// [`Times::at`]: a bare time is a record that has only just entered
    /// its state.
    fn from(now: u64) -> Self {
        Self::at(now)
    }
}

/// **`LOOM-input`.** The record that arrived for one step, as a guard is
/// handed it: the envelope it arrived in, and the effect whose leaf gave
/// it, when a leaf did. It reads as the envelope ([`Deref`]).
///
/// **`LOOM-failed`.** Only the host makes a failure. Which leaf gave a
/// record is the host's to say, from where the record came: nothing the
/// envelope carries says it. A record posted or polled has no leaf,
/// whatever its type, so it is never a failure ([`Input::broke`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Input<'a> {
    /// The envelope the record arrived in.
    pub envelope: &'a Envelope,
    /// The effect whose leaf gave the record: a result of that effect, or
    /// the host's failure of it. `None` for a record posted or polled.
    pub leaf: Option<&'a str>,
}

impl<'a> Input<'a> {
    /// A record posted or polled: no leaf gave it.
    #[must_use]
    pub const fn new(envelope: &'a Envelope) -> Self {
        Self {
            envelope,
            leaf: None,
        }
    }

    /// A record the leaf of `effect` gave.
    #[must_use]
    pub const fn from_leaf(envelope: &'a Envelope, effect: &'a str) -> Self {
        Self {
            envelope,
            leaf: Some(effect),
        }
    }

    /// **`LOOM-failed`.** Whether this is the host's record that the
    /// command of `effect` broke: the leaf of `effect` gave it, as
    /// [`failure_type`](crate::failure_type) of `effect`. A record of that
    /// type that was posted or polled is not.
    #[must_use]
    pub fn broke(&self, effect: &str) -> bool {
        self.leaf == Some(effect) && self.envelope.envelope_type == crate::failure_type(effect)
    }
}

impl Deref for Input<'_> {
    type Target = Envelope;

    fn deref(&self) -> &Envelope {
        self.envelope
    }
}

/// A guard is a pure predicate over a record, the input, the params, and
/// the [`Times`]: the time now and the time the record entered its state.
/// Returns `None` to pass; `Some(reason)` to error.
///
/// **`LOOM-input`.** The input is the record that arrived for this one
/// step, as the envelope it arrived in and the leaf that gave it
/// ([`Input`]), when one did: a guard may read it and cannot write it. A
/// record looked at because its time came has none.
///
/// The times are handed in, never read: a guard that asks whether a record
/// has waited long enough gives the same result for the same four
/// arguments.
pub type Guard<R, P = ()> =
    Box<dyn Fn(&R, Option<Input<'_>>, &P, Times) -> Option<String> + Send + Sync>;

/// One row in a DFA table. `walk()` scans the rows in array order and the
/// first to match a named event wins; `way_out()` tries the rows from a record's
/// state in the order they are written and takes the first that is open.
///
/// A row owns its names, so a table may be built as well as written: the
/// name of an unnamed way out is computed.
pub struct Transition<R, P = ()> {
    /// State name this row matches, or `"*"` for catch-all.
    pub from: String,
    /// The row's name, or `"*"` for catch-all. A step takes a row
    /// without being told its event; `walk()` matches on it.
    pub event: String,
    /// Optional guard function. `None` means always pass.
    pub guard: Option<Guard<R, P>>,
    /// Target state. `None` means an error (catch-all row).
    pub to: Option<String>,
    /// Effect names the adapter must handle after a successful transition.
    pub effects: Vec<String>,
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

/// Result of `way_out()` for one record: what a step does with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WayOut {
    /// A transition from the record's state is open: take it. When several
    /// are open, this is the first of them as the table writes them.
    Open {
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
}

/// Every record that moves between looms is wrapped in an envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// **`LOOM-input`.** On an effect's envelope, the fields of the record
    /// that arrived and opened the way out that runs the effect: the input
    /// of that step, for the command to read beside `record`. Absent when
    /// no input opened it, and on every other envelope. It is not part of
    /// any record: nothing in it is kept on the record that ran the effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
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

/// A record with no Rust type of its own: a JSON object whose `state` field
/// is its state.
///
/// This is what lets a loom be served from a definition that is only data
/// (decision 0003). A value with no `state`, or one that is not a string, is
/// in no state at all, which no row of a table leaves; a value that is not
/// an object has no field to set, and stays as it is.
impl Stateful for serde_json::Value {
    fn state(&self) -> &str {
        self.get("state")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }

    fn set_state(&mut self, new_state: String) {
        if let Some(fields) = self.as_object_mut() {
            fields.insert("state".to_string(), Self::String(new_state));
        }
    }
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
            input: None,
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
