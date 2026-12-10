//! The wire types: an envelope and a manifest, as JSON; and the times a
//! guard is handed.

use loom_core::{Envelope, LoomManifest, Times};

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
// endpoint. It says nothing of producing (`LOOM-no-produce`), and has no
// gate (decision 0019).
// -----------------------------------------------------------------------

/// **`LOOM-manifest`** / **`LOOM-no-produce`.** Manifest serializes all
/// required fields, and no `produces`.
#[test]
fn looms_manifest_serializes_all_fields() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = LoomManifest {
        name: "dev-loom".into(),
        id: "dev-loom::m1".into(),
        endpoint: "http://localhost:3001".into(),
    };

    let json = serde_json::to_string(&manifest)?;
    let parsed: LoomManifest = serde_json::from_str(&json)?;

    assert_eq!(parsed.name, "dev-loom");
    assert_eq!(parsed.id, "dev-loom::m1");
    assert!(!json.contains("produces"), "{json}");
    assert!(!json.contains("gate"), "{json}");
    assert_eq!(parsed.endpoint, "http://localhost:3001");

    Ok(())
}

/// **`LOOM-timeout`.** A bare time is a record that has only just entered
/// its state, and so is one said to have entered after now: no time has
/// passed for either. The time in a state is the time now less the time of
/// entry.
#[test]
fn looms_timeout_times_count_the_time_in_the_state() {
    assert_eq!(Times::from(7_000), Times::at(7_000));
    assert_eq!(Times::at(7_000).in_state(), 0);
    assert_eq!(Times::at(7_000).entered(9_000).in_state(), 0);
    assert_eq!(Times::at(7_000).entered(6_000).in_state(), 1_000);
}
