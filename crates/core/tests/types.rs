//! The wire types: an envelope and a manifest, as JSON.

use loom_core::{Envelope, LoomManifest};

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
