//! The table's two readers: `walk()` scans it for one (record, event) pair,
//! and `way_out()` tries a record's transitions without being told an event.

use crate::types::{Envelope, Stateful, Times, Transition, WalkResult, WayOut};

/// Walk the DFA table for one (record, event, params) triple at the times
/// `at`: the time now and the time the record entered its state. A bare time
/// in Unix milliseconds is a record that has only just entered.
///
/// Rows are scanned in array order and the first row whose `from` (or `"*"`)
/// matches the record's state and whose `event` (or `"*"`)
/// matches the event wins. That row's guard decides the outcome: no guard or
/// `None` passes, `Some(reason)` errors. The guard is handed `at`; `walk()`
/// reads no clock of its own. It is handed no input: a named event is not a
/// record arriving. A row with no target state errors.
/// If no row matches, the result is an error with a descriptive reason.
pub fn walk<R: Stateful, P>(
    table: &[Transition<R, P>],
    record: &R,
    event: &str,
    params: &P,
    at: impl Into<Times>,
) -> WalkResult {
    let at = at.into();
    for row in table {
        let from_matches = row.from == "*" || row.from == record.state();
        let event_matches = row.event == "*" || row.event == event;

        if !from_matches || !event_matches {
            continue;
        }

        if let Some(guard) = &row.guard
            && let Some(reason) = guard(record, None, params, at)
        {
            return WalkResult::Error { reason };
        }

        return match &row.to {
            Some(new_state) => WalkResult::Allowed {
                new_state: new_state.clone(),
                effects: row.effects.clone(),
            },
            None => WalkResult::Error {
                reason: format!(
                    "no transition from {:?} on event {:?}",
                    record.state(),
                    event
                ),
            },
        };
    }

    WalkResult::Error {
        reason: format!(
            "no transition from {:?} on event {:?}",
            record.state(),
            event
        ),
    }
}

/// **`LOOM-ladder`.** The way out a step takes for one record at the times `at`:
/// the time now and the time the record entered its state, both in Unix
/// milliseconds. A bare time is a record that has only just entered.
///
/// **`LOOM-input`.** `input` is the record that arrived for this one try,
/// when one did: each guard is handed it, and nothing of it is kept.
///
/// The rows whose `from` is exactly the record's state are a ladder: they
/// are tried in the order the table writes them, and the first that is open
/// is taken. A row with no guard is open.
///
/// - a row is open: [`WayOut::Open`], carrying the first such row's `event`,
///   target state and effects. Two rows open for one record is not an error;
///   the one written first is taken;
/// - no row is open: [`WayOut::Stays`]. A guard that errors is not an error
///   here; the record waits where it is.
///
/// Only the order of the rows out of one state matters: where the rows of
/// one state stand among the rows of another decides nothing.
///
/// The catch-all (`from: "*"`) and any row with no target state are never
/// tried: they reply to a named event in `walk()`, and `way_out()` is given none.
/// At most one transition is returned, so a step that calls this once for
/// each record always ends.
pub fn way_out<R: Stateful, P>(
    table: &[Transition<R, P>],
    record: &R,
    input: Option<&Envelope>,
    params: &P,
    at: impl Into<Times>,
) -> WayOut {
    let at = at.into();
    for row in table {
        let Some(new_state) = &row.to else {
            continue;
        };
        if row.from != record.state() {
            continue;
        }
        let open = row
            .guard
            .as_ref()
            .is_none_or(|guard| guard(record, input, params, at).is_none());
        if open {
            return WayOut::Open {
                event: row.event.clone(),
                new_state: new_state.clone(),
                effects: row.effects.clone(),
            };
        }
    }
    WayOut::Stays
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Guard;

    /// A simple record for testing.
    #[derive(Debug, Clone)]
    #[allow(dead_code)]
    struct TestRecord {
        #[allow(dead_code)] // constructed by tests; not every test reads it
        id: String,
        state: String,
    }

    impl Stateful for TestRecord {
        fn state(&self) -> &str {
            &self.state
        }

        fn set_state(&mut self, new_state: String) {
            self.state = new_state;
        }
    }

    fn always_pass<R: Stateful>(
        _r: &R,
        _input: Option<&Envelope>,
        _p: &(),
        _at: Times,
    ) -> Option<String> {
        None
    }

    fn always_error<R: Stateful>(
        _r: &R,
        _input: Option<&Envelope>,
        _p: &(),
        _at: Times,
    ) -> Option<String> {
        Some("nope".to_string())
    }

    fn pass<R: Stateful + 'static>() -> Guard<R> {
        Box::new(always_pass)
    }

    fn error<R: Stateful + 'static>() -> Guard<R> {
        Box::new(always_error)
    }

    // -----------------------------------------------------------------------
    // **`LOOM-walk`.** First match wins — scan in array order.
    // -----------------------------------------------------------------------

    /// **`LOOM-walk`.** First matching row wins when two rows share the same
    /// (from, event).
    #[test]
    fn looms_walk_first_match_wins() {
        let table: &[Transition<TestRecord>] = &[
            Transition {
                from: "queued".to_string(),
                event: "claim".to_string(),
                guard: None,
                to: Some("leased".to_string()),
                effects: Vec::new(),
            },
            Transition {
                from: "queued".to_string(),
                event: "claim".to_string(),
                guard: Some(error()),
                to: Some("lost".to_string()),
                effects: Vec::new(),
            },
        ];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "leased".into(),
                effects: vec![]
            }
        );
    }

    /// **`LOOM-walk`.** Catch-all row (`"*"`, `"*"`) errors when no concrete
    /// row matches.
    #[test]
    fn looms_walk_catch_all_errors_when_no_concrete_match() {
        let table: &[Transition<TestRecord>] = &[
            Transition {
                from: "queued".to_string(),
                event: "claim".to_string(),
                guard: None,
                to: Some("leased".to_string()),
                effects: Vec::new(),
            },
            Transition {
                from: "*".to_string(),
                event: "*".to_string(),
                guard: None,
                to: None, // catch-all error
                effects: Vec::new(),
            },
        ];

        let record = TestRecord {
            id: "r1".into(),
            state: "running".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert!(matches!(result, WalkResult::Error { .. }));
    }

    /// **`LOOM-walk`.** No row matches at all → error.
    #[test]
    fn looms_walk_no_row_matches_error() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued".to_string(),
            event: "claim".to_string(),
            guard: None,
            to: Some("leased".to_string()),
            effects: Vec::new(),
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "admit", &(), 0);
        assert!(matches!(result, WalkResult::Error { .. }));
    }

    // -----------------------------------------------------------------------
    // **`LOOM-guard`.** A guard is pure fn(&R, input, &P, Times) -> Option<String>.
    // None passes, Some(reason) errors.
    // -----------------------------------------------------------------------

    /// **`LOOM-guard`.** Guard returning None passes the transition.
    #[test]
    fn looms_guard_passes_when_none() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued".to_string(),
            event: "admit".to_string(),
            guard: Some(pass()),
            to: Some("admitted".to_string()),
            effects: Vec::new(),
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "admit", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "admitted".into(),
                effects: vec![]
            }
        );
    }

    /// **`LOOM-guard`.** Guard returning Some(reason) errors the transition.
    #[test]
    fn looms_guard_errors_on_some() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued".to_string(),
            event: "admit".to_string(),
            guard: Some(error()),
            to: Some("admitted".to_string()),
            effects: Vec::new(),
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "admit", &(), 0);
        assert_eq!(
            result,
            WalkResult::Error {
                reason: "nope".into()
            }
        );
    }

    /// **`LOOM-guard`.** Transition with no guard always passes.
    #[test]
    fn looms_no_guard_always_passes() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued".to_string(),
            event: "claim".to_string(),
            guard: None,
            to: Some("leased".to_string()),
            effects: Vec::new(),
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert!(matches!(result, WalkResult::Allowed { .. }));
    }

    // -----------------------------------------------------------------------
    // **`LOOM-effects`.** Effects returned in declaration order.
    // -----------------------------------------------------------------------

    /// **`LOOM-effects`.** Successful transition returns effects in the order
    /// declared in the table row.
    #[test]
    fn looms_effects_returned_in_declaration_order() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued".to_string(),
            event: "claim".to_string(),
            guard: None,
            to: Some("leased".to_string()),
            effects: vec!["stamp_fence".to_string(), "notify_worker".to_string()],
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "claim", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "leased".into(),
                effects: vec!["stamp_fence".to_string(), "notify_worker".to_string()]
            }
        );
    }

    // -----------------------------------------------------------------------
    // Wildcard matching
    // -----------------------------------------------------------------------

    /// Wildcard `"*"` from matches any state.
    #[test]
    fn wildcard_from_matches_any_state() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "*".to_string(),
            event: "timeout".to_string(),
            guard: None,
            to: Some("lost".to_string()),
            effects: Vec::new(),
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "running".into(),
        };

        let result = walk(table, &record, "timeout", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "lost".into(),
                effects: vec![]
            }
        );
    }

    /// Wildcard `"*"` event matches any event.
    #[test]
    fn wildcard_event_matches_any_event() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued".to_string(),
            event: "*".to_string(),
            guard: None,
            to: Some("processing".to_string()),
            effects: Vec::new(),
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "anything", &(), 0);
        assert_eq!(
            result,
            WalkResult::Allowed {
                new_state: "processing".into(),
                effects: vec![]
            }
        );
    }
}
