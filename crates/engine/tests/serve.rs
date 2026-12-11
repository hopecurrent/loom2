//! What a sender is told of the step that took its record.
//!
//! **`LOOM-http-submit`.** A store that could not keep the record is the
//! loom's own failure, replied with 500; a record the gate refused is still
//! the sender's, replied with 422.

use std::fmt;

use serde_json::json;
use stoe_core::Exited;
use stoe_engine::serve::{Exit, as_it_stands, exited, verdict};
use stoe_engine::{Held, Outcome, Reply, StepError, SubmitError};

/// A store's error, as a step returns it.
#[derive(Debug)]
struct Full;

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the shelf is full")
    }
}

/// **`LOOM-http-submit`.** A step whose store failed is
/// [`SubmitError::Local`], replied with 500 and the store's own words.
#[test]
fn looms_http_submit_a_store_that_cannot_write_is_a_local_failure() {
    let error = verdict::<StepError<Full>>(Err(StepError::Store(Full)));

    assert_eq!(
        error,
        Err(SubmitError::Local {
            message: "record store: the shelf is full".to_string()
        })
    );
    let reply = Reply::submitted(&error);
    assert_eq!(reply.status, 500);
    assert_eq!(
        reply.body,
        json!({ "error": "record store: the shelf is full" })
    );
}

/// **`LOOM-http-submit`.** A refusal is still a gate error, replied with 422.
#[test]
fn looms_http_submit_a_refusal_is_still_a_gate_error() {
    let error = verdict::<Full>(Ok(Some(Outcome::Refused {
        reason: "no room".to_string(),
    })));

    assert_eq!(
        error,
        Err(SubmitError::Gate {
            message: "no room".to_string()
        })
    );
    assert_eq!(Reply::submitted(&error).status, 422);
}

/// **`LOOM-http-submit`.** A sender is never told a record is held when
/// the step gave no outcome for it: that is the loom's own failure, 500.
#[test]
fn looms_http_submit_no_outcome_is_a_local_failure() {
    let error = verdict::<Full>(Ok(None));

    assert!(matches!(error, Err(SubmitError::Local { .. })), "{error:?}");
    assert_eq!(Reply::submitted(&error).status, 500);
}

/// **`LOOM-exit`.** One reading of an exit for both hosts: status 0 is
/// passed; any other status, a kill, and a command that could not be
/// started or did not end in time are failed.
#[test]
fn looms_exit_status_zero_passes_and_every_other_end_fails() {
    assert_eq!(exited(Some(Exit::Status(0))), Exited::Completed);
    for status in [1, 2, -1] {
        assert_eq!(exited(Some(Exit::Status(status))), Exited::Failed);
    }
    assert_eq!(
        exited(Some(Exit::Otherwise("signal: 9 (SIGKILL)"))),
        Exited::Failed
    );
    assert_eq!(exited(None), Exited::Failed);
}

/// **`LOOM-http-held`.** A held record is served as `{"id", "state",
/// "since", "record"}`: the state it is in and since when sit beside the
/// record, `since` written as RFC 3339 in UTC to the millisecond (decision
/// 0025, point 8). The record is served as it is held: it has no `state`
/// unless its sender wrote one, and one its sender wrote is served as sent.
#[test]
fn looms_http_held_state_and_since_are_served_beside_the_record() -> Result<(), String> {
    let held = Held::new("7", "shelved", json!({ "grams": 250 }), 1_765_359_000_000);
    let posted = Held::new("8", "shelved", json!({ "state": "held" }), 0);

    let shown = as_it_stands(&held).map_err(|error| error.to_string())?;
    let shown_posted = as_it_stands(&posted).map_err(|error| error.to_string())?;

    let served = serde_json::to_value(&shown).map_err(|error| error.to_string())?;
    assert_eq!(
        served,
        json!({
            "id": "7",
            "state": "shelved",
            "since": "2025-12-10T09:30:00.000Z",
            "record": { "grams": 250 }
        })
    );
    assert_eq!(shown_posted.state, "shelved");
    assert_eq!(shown_posted.record, json!({ "state": "held" }));
    assert_eq!(held.record, json!({ "grams": 250 }));
    Ok(())
}

/// **`LOOM-http-held`.** `since` is written as JavaScript's
/// `Date.toISOString` writes it, across leap days, the end of a year and a
/// century; a time past the year 9999, which RFC 3339 cannot write and no
/// clock gives, is written as the last moment of that year (decision 0025,
/// point 8).
#[test]
fn looms_http_held_since_is_written_as_rfc3339() -> Result<(), String> {
    let cases = [
        (0, "1970-01-01T00:00:00.000Z"),
        (951_825_599_999, "2000-02-29T11:59:59.999Z"),
        (1_709_164_800_123, "2024-02-29T00:00:00.123Z"),
        (1_798_761_599_999, "2026-12-31T23:59:59.999Z"),
        (4_102_444_800_000, "2100-01-01T00:00:00.000Z"),
        (253_402_300_799_999, "9999-12-31T23:59:59.999Z"),
        (u64::MAX, "9999-12-31T23:59:59.999Z"),
    ];
    for (millis, written) in cases {
        let held = Held::new("1", "s", json!({}), millis);
        let shown = as_it_stands(&held).map_err(|error| error.to_string())?;
        assert_eq!(shown.since, written, "{millis}");
    }
    Ok(())
}

/// Decision 0025. The health reply is 200 and says, in the health check
/// response format, `status` `pass`, the build as `releaseId`, the
/// weavecode version as `version`, and the weave: its name and the
/// SHA-256 of its bytes, in lower-case hex. A weave handed as parts alone
/// has no `sha256`.
#[test]
fn health_says_the_loom_runs_and_what_it_is() {
    use stoe_engine::serve::{HEALTH_PATH, HEALTH_TYPE, Reply, WeaveId, release_id, sha256};

    // The FIPS 180-2 example: "abc".
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let reply = Reply::health(&WeaveId::of("issues", b"abc"));

    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.body,
        serde_json::json!({
            "status": "pass",
            "releaseId": release_id(),
            "version": "1",
            "weave": { "name": "issues", "sha256": sha256(b"abc") },
        })
    );
    assert_eq!(HEALTH_PATH, "/health");
    assert_eq!(HEALTH_TYPE, "application/health+json");

    let parts_alone = WeaveId {
        name: "issues".to_string(),
        sha256: None,
    };
    assert_eq!(
        Reply::health(&parts_alone).body["weave"],
        serde_json::json!({ "name": "issues" })
    );
}

/// Decision 0025. The build is the crate's version and, where the build
/// has one, the first twelve characters of the commit it was built from.
#[test]
fn health_release_is_the_version_and_the_commit() {
    use stoe_engine::serve::{release_id, release_of};

    assert!(release_id().starts_with(env!("CARGO_PKG_VERSION")));
    assert_eq!(release_of("0.1.0", None), "0.1.0");
    assert_eq!(release_of("0.1.0", Some(" ")), "0.1.0");
    assert_eq!(release_of("0.1.0", Some("abc")), "0.1.0+abc");
    assert_eq!(
        release_of("0.1.0", Some("1a2b3c4d5e6f7a8b9c0d")),
        "0.1.0+1a2b3c4d5e6f"
    );
}
