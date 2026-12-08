//! The table's two readers: `walk()` scans it for one (record, event) pair,
//! and `step()` tries a record's transitions without being told an event.

use crate::types::{Stateful, Step, Transition, WalkResult};

/// Walk the DFA table for one (record, event, params) triple at the time
/// `now`, in Unix milliseconds.
///
/// Rows are scanned in array order and the first row whose `from` (or `"*"`)
/// matches the record's state and whose `event` (or `"*"`)
/// matches the event wins. That row's guard decides the outcome: no guard or
/// `None` passes, `Some(reason)` errors. The guard is handed `now`; `walk()`
/// reads no clock of its own. A row with no target state errors.
/// If no row matches, the result is an error with a descriptive reason.
pub fn walk<R: Stateful, P, S: AsRef<str>>(
    table: &[Transition<R, P, S>],
    record: &R,
    event: &str,
    params: &P,
    now: u64,
) -> WalkResult {
    for row in table {
        let from_matches = row.from.as_ref() == "*" || row.from.as_ref() == record.state();
        let event_matches = row.event.as_ref() == "*" || row.event.as_ref() == event;

        if !from_matches || !event_matches {
            continue;
        }

        if let Some(guard) = &row.guard
            && let Some(reason) = guard(record, params, now)
        {
            return WalkResult::Error { reason };
        }

        return match &row.to {
            Some(new_state) => WalkResult::Allowed {
                new_state: new_state.as_ref().to_string(),
                effects: row.effects.iter().map(|e| e.to_string()).collect(),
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

/// **`LOOM-loop`.** What a loop pass does with one record at the time `now`,
/// in Unix milliseconds.
///
/// Every row whose `from` is exactly the record's state is tried; a row with
/// no guard passes. The position of a row in the table decides nothing:
///
/// - exactly one row passes: [`Step::Moved`], carrying that row's `event`,
///   target state and effects;
/// - no row passes: [`Step::Stays`]. A guard that errors is not an error
///   here; the record waits where it is;
/// - more than one row passes: [`Step::Ambiguous`]. The table does not say
///   which to take, so none is taken.
///
/// The catch-all (`from: "*"`) and any row with no target state are never
/// tried: they answer a named event in `walk()`, and `step()` is given none.
/// At most one transition is returned, so a pass that calls this once for
/// each record always ends.
pub fn step<R: Stateful, P, S: AsRef<str>>(
    table: &[Transition<R, P, S>],
    record: &R,
    params: &P,
    now: u64,
) -> Step {
    let mut open = table.iter().filter(|row| {
        row.to.is_some()
            && row.from.as_ref() == record.state()
            && row
                .guard
                .as_ref()
                .is_none_or(|guard| guard(record, params, now).is_none())
    });

    let Some(first) = open.next() else {
        return Step::Stays;
    };
    let rest: Vec<String> = open.map(|row| row.event.as_ref().to_string()).collect();

    match (&first.to, rest.is_empty()) {
        (Some(new_state), true) => Step::Moved {
            event: first.event.as_ref().to_string(),
            new_state: new_state.as_ref().to_string(),
            effects: first.effects.iter().map(|e| e.to_string()).collect(),
        },
        _ => {
            let mut events = rest;
            events.push(first.event.as_ref().to_string());
            events.sort_unstable();
            Step::Ambiguous {
                state: record.state().to_string(),
                events,
            }
        }
    }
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

    fn always_pass<R: Stateful>(_r: &R, _p: &(), _now: u64) -> Option<String> {
        None
    }

    fn always_error<R: Stateful>(_r: &R, _p: &(), _now: u64) -> Option<String> {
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
                from: "queued",
                event: "claim",
                guard: None,
                to: Some("leased"),
                effects: &[],
            },
            Transition {
                from: "queued",
                event: "claim",
                guard: Some(error()),
                to: Some("lost"),
                effects: &[],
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
                from: "queued",
                event: "claim",
                guard: None,
                to: Some("leased"),
                effects: &[],
            },
            Transition {
                from: "*",
                event: "*",
                guard: None,
                to: None, // catch-all error
                effects: &[],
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
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &[],
        }];

        let record = TestRecord {
            id: "r1".into(),
            state: "queued".into(),
        };

        let result = walk(table, &record, "admit", &(), 0);
        assert!(matches!(result, WalkResult::Error { .. }));
    }

    // -----------------------------------------------------------------------
    // **`LOOM-guard`.** A guard is pure fn(&R, &P, u64) -> Option<String>.
    // None passes, Some(reason) errors.
    // -----------------------------------------------------------------------

    /// **`LOOM-guard`.** Guard returning None passes the transition.
    #[test]
    fn looms_guard_passes_when_none() {
        let table: &[Transition<TestRecord>] = &[Transition {
            from: "queued",
            event: "admit",
            guard: Some(pass()),
            to: Some("admitted"),
            effects: &[],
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
            from: "queued",
            event: "admit",
            guard: Some(error()),
            to: Some("admitted"),
            effects: &[],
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
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &[],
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
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &["stamp_fence", "notify_worker"],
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
            from: "*",
            event: "timeout",
            guard: None,
            to: Some("lost"),
            effects: &[],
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
            from: "queued",
            event: "*",
            guard: None,
            to: Some("processing"),
            effects: &[],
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
