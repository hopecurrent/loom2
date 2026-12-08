//! **`LOOM-loop`.** `step()`: what a loop pass does with one record, found
//! without anything naming an event and without regard to row order.

use loom_core::{Guard, Stateful, Step, Transition, not, step};

/// A record with a state and one number a guard can read.
struct Lease {
    state: String,
    fence: u64,
}

impl Stateful for Lease {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

fn lease(state: &str, fence: u64) -> Lease {
    Lease {
        state: state.to_string(),
        fence,
    }
}

/// Passes when the time handed in is past the fence.
fn expired() -> Guard<Lease> {
    Box::new(|lease: &Lease, _params: &(), now: u64| {
        (now <= lease.fence).then(|| "the lease still stands".to_string())
    })
}

/// A row from `from`, named `event`, to `to`, with one effect.
fn row(
    from: &'static str,
    event: &'static str,
    guard: Option<Guard<Lease>>,
    to: Option<&'static str>,
) -> Transition<Lease> {
    Transition {
        from,
        event,
        guard,
        to,
        effects: &["write"],
    }
}

/// `leased` times out when its lease has run out and starts while it
/// stands: two guards that cannot both pass. `running` only times out.
/// `torn` has two unguarded rows, which is a table at fault.
fn table() -> Vec<Transition<Lease>> {
    vec![
        row("queued", "claim", None, Some("leased")),
        row("leased", "timeout", Some(expired()), Some("lost")),
        row("leased", "start", Some(not(expired())), Some("running")),
        row("running", "timeout", Some(expired()), Some("lost")),
        row("torn", "start", None, Some("running")),
        row("torn", "abandon", None, Some("lost")),
        row("*", "*", None, None),
    ]
}

/// The same rows, last to first.
fn reversed() -> Vec<Transition<Lease>> {
    let mut rows = table();
    rows.reverse();
    rows
}

fn moved(event: &'static str, new_state: &str) -> Step {
    Step::Moved {
        event: event.to_string(),
        new_state: new_state.to_string(),
        effects: vec!["write".to_string()],
    }
}

/// **`LOOM-loop`.** Moved: the one open row from the record's state is
/// taken, with nothing naming its event. A row with no guard is open.
#[test]
fn looms_loop_step_moves_by_the_one_open_row() {
    assert_eq!(
        step(&table(), &lease("queued", 0), &(), 0),
        moved("claim", "leased")
    );
}

/// **`LOOM-loop`.** Of two rows from one state the guards choose, and the
/// time handed in is what they read: the lease that stands starts, the lease
/// that has run out times out.
#[test]
fn looms_loop_step_guards_choose_between_rows_of_one_state() {
    assert_eq!(
        step(&table(), &lease("leased", 100), &(), 100),
        moved("start", "running")
    );
    assert_eq!(
        step(&table(), &lease("leased", 100), &(), 101),
        moved("timeout", "lost")
    );
}

/// **`LOOM-loop`.** Stays: when no row from the record's state is open there
/// is nothing to take, and that is not an error.
#[test]
fn looms_loop_step_stays_when_no_row_is_open() {
    let waiting = step(&table(), &lease("running", 100), &(), 100);

    assert_eq!(waiting, Step::Stays);
    assert_eq!(waiting.ambiguity(), None);
    assert_eq!(moved("claim", "leased").ambiguity(), None);
}

/// **`LOOM-loop`.** Ambiguous: when more than one row from the record's
/// state is open the table does not say which to take, so none is, and the
/// answer names the state and the competing transitions.
#[test]
fn looms_loop_step_is_ambiguous_when_more_than_one_row_is_open() {
    let torn = step(&table(), &lease("torn", 0), &(), 0);

    assert_eq!(
        torn,
        Step::Ambiguous {
            state: "torn".to_string(),
            events: vec!["abandon".to_string(), "start".to_string()],
        }
    );
    assert_eq!(
        torn.ambiguity(),
        Some("ambiguous: \"torn\" has more than one transition open: abandon, start".to_string())
    );
}

/// **`LOOM-loop`.** The order of the rows decides nothing: the table read
/// last to first gives the same answer for every state, before and after
/// the lease runs out — moved, stays and ambiguous alike.
#[test]
fn looms_loop_step_does_not_depend_on_row_order() {
    for state in ["queued", "leased", "running", "torn", "lost"] {
        for now in [100, 101] {
            let record = lease(state, 100);

            assert_eq!(
                step(&table(), &record, &(), now),
                step(&reversed(), &record, &(), now),
                "state {state} at {now}"
            );
        }
    }
}

/// **`LOOM-loop`.** The catch-all row is never taken: a record in a state no
/// concrete row leaves stays, though the catch-all matches it. Nor is any
/// other row whose `from` is `"*"`.
#[test]
fn looms_loop_step_never_takes_the_catch_all() {
    assert_eq!(
        step(&table(), &lease("lost", 0), &(), u64::MAX),
        Step::Stays
    );

    let any_state = vec![row("*", "sweep", None, Some("swept"))];
    assert_eq!(step(&any_state, &lease("lost", 0), &(), 0), Step::Stays);
}

/// **`LOOM-loop`.** A row from the record's state that goes nowhere is not a
/// transition: it neither moves the record nor competes with the row that
/// does.
#[test]
fn looms_loop_step_passes_over_a_row_with_no_target() {
    let table = vec![
        row("queued", "refuse", None, None),
        row("queued", "claim", None, Some("leased")),
    ];

    assert_eq!(
        step(&table, &lease("queued", 0), &(), 0),
        moved("claim", "leased")
    );
}
