//! A record with no Rust type: a JSON object, held in a state kept beside
//! it (decision 0025, point 8).
//!
//! **`LOOM-ladder`.** This is the record a loom served from a definition
//! file holds (decision 0003): a table walks it as it walks any other.

use serde_json::{Value, json};
use stoe_core::{Expr, Transition, WayOut, way_out};

/// **`LOOM-ladder`.** A table whose record is plain JSON takes the first
/// open way out of the state it is handed, its guard reading the record's
/// fields. A field of the record named `state` is not its state
/// (decision 0025, point 8): it is not read.
#[test]
fn looms_ladder_json_record_takes_its_way_out() {
    let enough = Expr::compare(stoe_core::Op::Ge, Expr::field("votes"), Expr::literal(3));
    let table: Vec<Transition<Value>> = vec![
        Transition {
            from: "proposed".to_string(),
            event: "choose".to_string(),
            guard: Some(enough.into_guard()),
            to: "chosen".to_string(),
            exited: None,
            timeout: false,
        },
        Transition {
            from: "proposed".to_string(),
            event: "drop".to_string(),
            guard: None,
            to: "dropped".to_string(),
            exited: None,
            timeout: false,
        },
    ];
    let taken = |state: &str, record: Value| match way_out(&table, state, &record, &(), 0) {
        WayOut::Open { new_state, .. } => new_state,
        WayOut::Stays => "stays".to_string(),
    };

    assert_eq!(taken("proposed", json!({ "votes": 5 })), "chosen");
    assert_eq!(taken("proposed", json!({ "votes": 1 })), "dropped");
    // A field the record does not have is a guard that does not pass.
    assert_eq!(taken("proposed", json!({})), "dropped");
    assert_eq!(taken("chosen", json!({ "votes": 5 })), "stays");
    // The record's own `state` is a field like any other.
    assert_eq!(
        taken("proposed", json!({ "state": "chosen", "votes": 5 })),
        "chosen"
    );
    assert_eq!(
        taken("chosen", json!({ "state": "proposed", "votes": 5 })),
        "stays"
    );
    assert_eq!(
        taken("", json!({ "state": "proposed", "votes": 5 })),
        "stays"
    );
}
