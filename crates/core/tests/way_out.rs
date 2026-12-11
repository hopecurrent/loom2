//! **`LOOM-ladder`.** `way_out()`: what a step does with one record, found
//! without anything naming an event. The rows out of one state are a ladder,
//! and the order in which states are written decides nothing.

use stoe_core::{Exited, Guard, Opened, Times, Transition, WayOut, not, way_out, way_out_after};

/// A record with one number a guard can read, and beside it the state it
/// is held in: the state is handed to `way_out()`, not read from the record
/// (decision 0025, point 8).
#[derive(Debug, PartialEq)]
struct Lease {
    state: String,
    fence: u64,
}

fn lease(state: &str, fence: u64) -> Lease {
    Lease {
        state: state.to_string(),
        fence,
    }
}

/// Passes when the time handed in is past the fence.
fn expired() -> Guard<Lease> {
    Box::new(
        |lease: &Lease, _came_back: Option<&serde_json::Value>, _params: &(), at: Times| {
            (at.now <= lease.fence).then(|| "the lease still stands".to_string())
        },
    )
}

/// A row from `from`, named `event`, to `to`.
fn row(from: &str, event: &str, guard: Option<Guard<Lease>>, to: &str) -> Transition<Lease> {
    Transition {
        from: from.to_string(),
        event: event.to_string(),
        guard,
        to: to.to_string(),
        exited: None,
        timeout: false,
    }
}

/// `leased` times out when its lease has run out and starts while it
/// stands: two guards that cannot both pass. `running` only times out.
/// `torn` has two unguarded rows: both are open for every record there.
fn table() -> Vec<Transition<Lease>> {
    vec![
        row("queued", "claim", None, "leased"),
        row("leased", "timeout", Some(expired()), "lost"),
        row("leased", "start", Some(not(expired())), "running"),
        row("running", "timeout", Some(expired()), "lost"),
        row("torn", "start", None, "running"),
        row("torn", "abandon", None, "lost"),
    ]
}

/// The rows of [`table`] with the states written in another order: the
/// states last to first, and the rows of two states interleaved, while the
/// rows out of any one state keep the order they have there.
fn states_shuffled() -> Vec<Transition<Lease>> {
    vec![
        row("torn", "start", None, "running"),
        row("leased", "timeout", Some(expired()), "lost"),
        row("running", "timeout", Some(expired()), "lost"),
        row("torn", "abandon", None, "lost"),
        row("leased", "start", Some(not(expired())), "running"),
        row("queued", "claim", None, "leased"),
    ]
}

/// Moved by the row `event` to `new_state`, open for `reason`.
fn moved(event: &str, new_state: &str, reason: Opened) -> WayOut {
    WayOut::Open {
        event: event.to_string(),
        new_state: new_state.to_string(),
        reason,
    }
}

/// **`LOOM-ladder`.** Moved: the one open row from the record's state is
/// taken, with nothing naming its event. A row with no guard is open.
#[test]
fn looms_ladder_way_out_moves_by_the_one_open_row() {
    assert_eq!(
        way_out(&table(), "queued", &lease("queued", 0), &(), 0),
        moved("claim", "leased", Opened::Otherwise)
    );
}

/// **`LOOM-ladder`.** Of two rows from one state the guards choose, and the
/// time handed in is what they read: the lease that stands starts, the lease
/// that has run out times out.
#[test]
fn looms_ladder_way_out_guards_choose_between_rows_of_one_state() {
    assert_eq!(
        way_out(&table(), "leased", &lease("leased", 100), &(), 100),
        moved("start", "running", Opened::When)
    );
    assert_eq!(
        way_out(&table(), "leased", &lease("leased", 100), &(), 101),
        moved("timeout", "lost", Opened::When)
    );
}

/// **`LOOM-ladder`.** Stays: when no row from the record's state is open there
/// is nothing to take, and that is not an error.
#[test]
fn looms_ladder_way_out_stays_when_no_row_is_open() {
    assert_eq!(
        way_out(&table(), "running", &lease("running", 100), &(), 100),
        WayOut::Stays
    );
}

/// **`LOOM-ladder`.** A ladder: when two rows from the record's state are open
/// the first written is taken, and that is a move, not an error.
#[test]
fn looms_ladder_way_out_takes_the_first_of_two_open_rows() {
    assert_eq!(
        way_out(&table(), "torn", &lease("torn", 0), &(), 0),
        moved("start", "running", Opened::Otherwise)
    );
}

/// **`LOOM-ladder`.** The order of the rows out of one state decides: the
/// same two overlapping rows, swapped, give the other one.
#[test]
fn looms_ladder_way_out_swapping_two_open_rows_of_one_state_takes_the_other() {
    let swapped = vec![
        row("torn", "abandon", None, "lost"),
        row("torn", "start", None, "running"),
    ];

    assert_eq!(
        way_out(&swapped, "torn", &lease("torn", 0), &(), 0),
        moved("abandon", "lost", Opened::Otherwise)
    );
}

/// **`LOOM-ladder`.** The order in which states are written decides nothing:
/// with the states shuffled and their rows interleaved, every state gives
/// the same result, before and after the lease runs out.
#[test]
fn looms_ladder_way_out_does_not_depend_on_the_order_of_states() {
    for state in ["queued", "leased", "running", "torn", "lost"] {
        for now in [100, 101] {
            let record = lease(state, 100);

            assert_eq!(
                way_out(&table(), &record.state, &record, &(), now),
                way_out(&states_shuffled(), &record.state, &record, &(), now),
                "state {state} at {now}"
            );
        }
    }
}

/// **`LOOM-ladder`** / **`LOOM-guard`.** `way_out()` hands a guard the time the
/// record entered its state beside the time now: a way out that waits a
/// hundred milliseconds is shut at ninety-nine and open at a hundred, counted
/// from the entry it is told and not from any field of the record. A bare
/// time is a record that has only just entered, so nothing has elapsed.
#[test]
fn looms_ladder_way_out_hands_the_guard_the_time_of_entry() {
    let waited: Guard<Lease> = Box::new(
        |_lease: &Lease, _came_back: Option<&serde_json::Value>, _params: &(), at: Times| {
            (at.in_state() < 100).then(|| "not yet".to_string())
        },
    );
    let table = vec![row("parked", "timeout", Some(waited), "lost")];
    let parked = lease("parked", 0);
    let entered = |now: u64| Times::at(now).entered(1_000);

    assert_eq!(
        way_out(&table, &parked.state, &parked, &(), entered(1_099)),
        WayOut::Stays
    );
    assert!(matches!(
        way_out(&table, &parked.state, &parked, &(), entered(1_100)),
        WayOut::Open { new_state, .. } if new_state == "lost"
    ));
    assert_eq!(
        way_out(&table, &parked.state, &parked, &(), 5_000),
        WayOut::Stays
    );
}

/// [`row`], made a way out after the state's command: open only when the
/// command ended as `exited`.
fn after(exited: Exited, row: Transition<Lease>) -> Transition<Lease> {
    Transition {
        exited: Some(exited),
        ..row
    }
}

/// **`LOOM-exit`.** `way_out()` never opens a way out after a command, even
/// one with no guard: no command has ended in a try it makes, so the record
/// stays.
#[test]
fn looms_exit_way_out_never_opens_a_way_out_after_a_command() {
    let table = vec![after(
        Exited::Completed,
        row("checking", "completed", None, "landing"),
    )];

    assert_eq!(
        way_out(&table, "checking", &lease("checking", 0), &(), 0),
        WayOut::Stays
    );
}

/// A state with a command, with a way out after it passed to `landing` and
/// one after it failed to `queued`.
fn checking() -> Vec<Transition<Lease>> {
    vec![
        after(
            Exited::Completed,
            row("checking", "completed", None, "landing"),
        ),
        after(Exited::Failed, row("checking", "failed", None, "queued")),
    ]
}

/// **`LOOM-exit`.** `way_out_after()` takes the way out written for how the
/// command ended: passed goes to one state, failed to the other.
#[test]
fn looms_exit_way_out_after_takes_the_way_written_for_how_the_command_ended() {
    let record = lease("checking", 0);

    assert_eq!(
        way_out_after(
            &checking(),
            &record.state,
            &record,
            Exited::Completed,
            None,
            &(),
            0
        ),
        moved("completed", "landing", Opened::Completed)
    );
    assert_eq!(
        way_out_after(
            &checking(),
            &record.state,
            &record,
            Exited::Failed,
            None,
            &(),
            0
        ),
        moved("failed", "queued", Opened::Failed)
    );
}

/// **`LOOM-exit`.** A way out after a pass is shut when the command failed,
/// and when no command has ended; a way out after a failure the reverse.
#[test]
fn looms_exit_a_way_out_opens_only_for_the_ending_it_is_written_for() {
    let record = lease("checking", 0);
    let passed = vec![after(
        Exited::Completed,
        row("checking", "completed", None, "landing"),
    )];
    let failed = vec![after(
        Exited::Failed,
        row("checking", "failed", None, "queued"),
    )];

    assert_eq!(
        way_out_after(
            &passed,
            &record.state,
            &record,
            Exited::Failed,
            None,
            &(),
            0
        ),
        WayOut::Stays
    );
    assert_eq!(
        way_out(&passed, &record.state, &record, &(), 0),
        WayOut::Stays
    );
    assert_eq!(
        way_out_after(
            &failed,
            &record.state,
            &record,
            Exited::Completed,
            None,
            &(),
            0
        ),
        WayOut::Stays
    );
    assert_eq!(
        way_out(&failed, &record.state, &record, &(), 0),
        WayOut::Stays
    );
    assert_eq!(
        way_out_after(
            &failed,
            &record.state,
            &record,
            Exited::Failed,
            None,
            &(),
            0
        ),
        moved("failed", "queued", Opened::Failed)
    );
}

/// **`LOOM-exit`** / **`LOOM-ladder`.** Two ways out after a pass are a
/// ladder: the first is taken while its guard passes, and when its guard
/// errors the second is taken.
#[test]
fn looms_exit_two_ways_out_after_a_pass_are_tried_in_order() {
    let table = vec![
        after(
            Exited::Completed,
            row("checking", "early", Some(expired()), "lost"),
        ),
        after(
            Exited::Completed,
            row("checking", "completed", None, "landing"),
        ),
    ];

    assert_eq!(
        way_out_after(
            &table,
            "checking",
            &lease("checking", 100),
            Exited::Completed,
            None,
            &(),
            100
        ),
        moved("completed", "landing", Opened::Completed)
    );
    assert_eq!(
        way_out_after(
            &table,
            "checking",
            &lease("checking", 100),
            Exited::Completed,
            None,
            &(),
            101
        ),
        moved("early", "lost", Opened::Completed)
    );
}

/// **`LOOM-exit`** / **`LOOM-ladder`.** The ladder is read in the order
/// written: a way out with no guard, written before the way out after a
/// pass, is taken first even though the command passed.
#[test]
fn looms_exit_a_row_written_before_the_way_out_after_a_command_is_taken_first() {
    let table = vec![
        row("checking", "abandon", None, "lost"),
        after(
            Exited::Completed,
            row("checking", "completed", None, "landing"),
        ),
    ];

    assert_eq!(
        way_out_after(
            &table,
            "checking",
            &lease("checking", 0),
            Exited::Completed,
            None,
            &(),
            0
        ),
        moved("abandon", "lost", Opened::Otherwise)
    );
}

/// **`LOOM-query`.** `way_out_after()` hands each guard what came back, for
/// that one try: a way out that reads it opens when it holds, and is shut
/// when it does not or when nothing came back.
#[test]
fn looms_query_way_out_after_hands_the_guard_what_came_back() {
    let none_open: Guard<Lease> = Box::new(
        |_lease: &Lease, came_back: Option<&serde_json::Value>, _params: &(), _at: Times| {
            (came_back.and_then(|json| json.get("open")) != Some(&serde_json::json!(0)))
                .then(|| "some are open".to_string())
        },
    );
    let table = vec![
        after(
            Exited::Completed,
            row("checking", "done", Some(none_open), "done"),
        ),
        after(
            Exited::Completed,
            row("checking", "completed", None, "waiting"),
        ),
    ];
    let record = lease("checking", 0);
    let none = serde_json::json!({ "open": 0 });
    let some = serde_json::json!({ "open": 2 });

    assert_eq!(
        way_out_after(
            &table,
            &record.state,
            &record,
            Exited::Completed,
            Some(&none),
            &(),
            0
        ),
        moved("done", "done", Opened::Completed)
    );
    assert_eq!(
        way_out_after(
            &table,
            &record.state,
            &record,
            Exited::Completed,
            Some(&some),
            &(),
            0
        ),
        moved("completed", "waiting", Opened::Completed)
    );
    assert_eq!(
        way_out_after(
            &table,
            &record.state,
            &record,
            Exited::Completed,
            None,
            &(),
            0
        ),
        moved("completed", "waiting", Opened::Completed)
    );
}

/// Decision 0025, "A reason is one of": an open way out says why it is
/// open. A way out after a command that completed is `Completed` (`completed` in
/// weavecode), one after a failure `Failed`; a timeout is `After`, any
/// other row with a guard `When`, and a row with none `Otherwise`. A
/// timeout after a command's ending is still `After`.
#[test]
fn decision_0025_an_open_way_out_says_why() {
    let timeout = |row: Transition<Lease>| Transition {
        timeout: true,
        ..row
    };
    let table = vec![
        row("queued", "claim", None, "leased"),
        row("leased", "start", Some(not(expired())), "running"),
        timeout(row("leased", "timeout", Some(expired()), "lost")),
        timeout(row("checking", "late", Some(expired()), "lost")),
        after(
            Exited::Completed,
            row("checking", "completed", None, "landing"),
        ),
        after(Exited::Failed, row("checking", "failed", None, "queued")),
    ];
    let opened: Vec<Opened> = table.iter().map(Transition::opened).collect();

    assert_eq!(
        opened,
        [
            Opened::Otherwise,
            Opened::When,
            Opened::After,
            Opened::After,
            Opened::Completed,
            Opened::Failed,
        ]
    );
    assert_eq!(
        way_out(&table, "queued", &lease("queued", 0), &(), 0),
        moved("claim", "leased", Opened::Otherwise)
    );
    assert_eq!(
        way_out(&table, "leased", &lease("leased", 100), &(), 100),
        moved("start", "running", Opened::When)
    );
    assert_eq!(
        way_out(&table, "leased", &lease("leased", 100), &(), 101),
        moved("timeout", "lost", Opened::After)
    );
    let checking = lease("checking", 100);
    assert_eq!(
        way_out_after(
            &table,
            &checking.state,
            &checking,
            Exited::Completed,
            None,
            &(),
            100
        ),
        moved("completed", "landing", Opened::Completed)
    );
    assert_eq!(
        way_out_after(
            &table,
            &checking.state,
            &checking,
            Exited::Failed,
            None,
            &(),
            100
        ),
        moved("failed", "queued", Opened::Failed)
    );
    assert_eq!(
        way_out_after(
            &table,
            &checking.state,
            &checking,
            Exited::Failed,
            None,
            &(),
            101
        ),
        moved("late", "lost", Opened::After)
    );
}
