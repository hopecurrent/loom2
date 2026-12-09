//! A record with no Rust type: a JSON object whose `state` is its state.
//!
//! **`LOOM-ladder`.** This is the record a loom served from a definition
//! file holds (decision 0003): a table walks it as it walks any other.

use loom_core::{Expr, Stateful, Transition, WayOut, way_out};
use serde_json::{Value, json};

/// **`LOOM-ladder`.** A JSON object is in the state its `state` field says,
/// and setting its state writes that field and no other. A value with no
/// `state`, one whose `state` is not a string, and one that is not an
/// object are in no state; only an object can be put in one.
#[test]
fn looms_ladder_json_record_keeps_its_state_in_its_state_field() {
    let mut record = json!({ "state": "queued", "votes": 3 });
    assert_eq!(record.state(), "queued");

    record.set_state("chosen".to_string());
    assert_eq!(record, json!({ "state": "chosen", "votes": 3 }));

    let mut stateless = json!({ "votes": 3 });
    assert_eq!(stateless.state(), "");
    stateless.set_state("queued".to_string());
    assert_eq!(stateless.state(), "queued");

    assert_eq!(json!({ "state": 7 }).state(), "");
    let mut bare = json!("queued");
    assert_eq!(bare.state(), "");
    bare.set_state("chosen".to_string());
    assert_eq!(bare, json!("queued"));
}

/// **`LOOM-ladder`.** A table whose record is plain JSON takes the first
/// open way out of the state the record's `state` field names, its guard
/// reading the record's other fields.
#[test]
fn looms_ladder_json_record_takes_its_way_out() {
    let enough = Expr::compare(loom_core::Op::Ge, Expr::field("votes"), Expr::literal(3));
    let table: Vec<Transition<Value>> = vec![
        Transition {
            from: "proposed".to_string(),
            event: "choose".to_string(),
            guard: Some(enough.into_guard()),
            to: "chosen".to_string(),
            effects: Vec::new(),
            exited: None,
        },
        Transition {
            from: "proposed".to_string(),
            event: "drop".to_string(),
            guard: None,
            to: "dropped".to_string(),
            effects: Vec::new(),
            exited: None,
        },
    ];
    let taken = |record: Value| match way_out(&table, &record, None, &(), 0) {
        WayOut::Open { new_state, .. } => new_state,
        WayOut::Stays => "stays".to_string(),
    };

    assert_eq!(taken(json!({ "state": "proposed", "votes": 5 })), "chosen");
    assert_eq!(taken(json!({ "state": "proposed", "votes": 1 })), "dropped");
    // A field the record does not have is a guard that does not pass.
    assert_eq!(taken(json!({ "state": "proposed" })), "dropped");
    assert_eq!(taken(json!({ "state": "chosen", "votes": 5 })), "stays");
    assert_eq!(taken(json!({ "votes": 5 })), "stays");
}
