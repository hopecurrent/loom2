//! The wire types: a manifest, as JSON; and the times a guard is handed.

use stol_core::{StolManifest, Times};

// -----------------------------------------------------------------------
// **`STOL-manifest`.** Every stol MUST serve its manifest with: name, id,
// endpoint. It says nothing of producing (`STOL-no-produce`), and has no
// gate (decision 0019).
// -----------------------------------------------------------------------

/// **`STOL-manifest`** / **`STOL-no-produce`.** Manifest serializes all
/// required fields, and no `produces`.
#[test]
fn stol_manifest_serializes_all_fields() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = StolManifest {
        name: "dev-stol".into(),
        id: "dev-stol::m1".into(),
        endpoint: "http://localhost:3001".into(),
    };

    let json = serde_json::to_string(&manifest)?;
    let parsed: StolManifest = serde_json::from_str(&json)?;

    assert_eq!(parsed.name, "dev-stol");
    assert_eq!(parsed.id, "dev-stol::m1");
    assert!(!json.contains("produces"), "{json}");
    assert!(!json.contains("gate"), "{json}");
    assert_eq!(parsed.endpoint, "http://localhost:3001");

    Ok(())
}

/// **`STOL-timeout`.** A bare time is a record that has only just entered
/// its state, and so is one said to have entered after now: no time has
/// passed for either. The time in a state is the time now less the time of
/// entry.
#[test]
fn stol_timeout_times_count_the_time_in_the_state() {
    assert_eq!(Times::from(7_000), Times::at(7_000));
    assert_eq!(Times::at(7_000).in_state(), 0);
    assert_eq!(Times::at(7_000).entered(9_000).in_state(), 0);
    assert_eq!(Times::at(7_000).entered(6_000).in_state(), 1_000);
}
