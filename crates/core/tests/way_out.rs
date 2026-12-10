//! **`LOOM-ladder`.** `way_out()`: what a step does with one record, found
//! without anything naming an event. The rows out of one state are a ladder,
//! and the order in which states are written decides nothing.

use loom_core::{
    Envelope, Exited, Guard, Input, Stateful, Times, Transition, WayOut, not, way_out,
    way_out_after,
};

/// A record with a state and one number a guard can read.
#[derive(Debug, PartialEq)]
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
    Box::new(
        |lease: &Lease,
         _input: Option<Input<'_>>,
         _came_back: Option<&serde_json::Value>,
         _params: &(),
         at: Times| {
            (at.now <= lease.fence).then(|| "the lease still stands".to_string())
        },
    )
}

/// A row from `from`, named `event`, to `to`, with one effect.
fn row(from: &str, event: &str, guard: Option<Guard<Lease>>, to: &str) -> Transition<Lease> {
    Transition {
        from: from.to_string(),
        event: event.to_string(),
        guard,
        to: to.to_string(),
        effects: vec!["write".to_string()],
        exited: None,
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

fn moved(event: &str, new_state: &str) -> WayOut {
    WayOut::Open {
        event: event.to_string(),
        new_state: new_state.to_string(),
        effects: vec!["write".to_string()],
    }
}

/// **`LOOM-ladder`.** Moved: the one open row from the record's state is
/// taken, with nothing naming its event. A row with no guard is open.
#[test]
fn looms_ladder_way_out_moves_by_the_one_open_row() {
    assert_eq!(
        way_out(&table(), &lease("queued", 0), None, &(), 0),
        moved("claim", "leased")
    );
}

/// **`LOOM-ladder`.** Of two rows from one state the guards choose, and the
/// time handed in is what they read: the lease that stands starts, the lease
/// that has run out times out.
#[test]
fn looms_ladder_way_out_guards_choose_between_rows_of_one_state() {
    assert_eq!(
        way_out(&table(), &lease("leased", 100), None, &(), 100),
        moved("start", "running")
    );
    assert_eq!(
        way_out(&table(), &lease("leased", 100), None, &(), 101),
        moved("timeout", "lost")
    );
}

/// **`LOOM-ladder`.** Stays: when no row from the record's state is open there
/// is nothing to take, and that is not an error.
#[test]
fn looms_ladder_way_out_stays_when_no_row_is_open() {
    assert_eq!(
        way_out(&table(), &lease("running", 100), None, &(), 100),
        WayOut::Stays
    );
}

/// **`LOOM-ladder`.** A ladder: when two rows from the record's state are open
/// the first written is taken, and that is a move, not an error.
#[test]
fn looms_ladder_way_out_takes_the_first_of_two_open_rows() {
    assert_eq!(
        way_out(&table(), &lease("torn", 0), None, &(), 0),
        moved("start", "running")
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
        way_out(&swapped, &lease("torn", 0), None, &(), 0),
        moved("abandon", "lost")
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
                way_out(&table(), &record, None, &(), now),
                way_out(&states_shuffled(), &record, None, &(), now),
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
        |_lease: &Lease,
         _input: Option<Input<'_>>,
         _came_back: Option<&serde_json::Value>,
         _params: &(),
         at: Times| { (at.in_state() < 100).then(|| "not yet".to_string()) },
    );
    let table = vec![row("parked", "timeout", Some(waited), "lost")];
    let parked = lease("parked", 0);
    let entered = |now: u64| Times::at(now).entered(1_000);

    assert_eq!(
        way_out(&table, &parked, None, &(), entered(1_099)),
        WayOut::Stays
    );
    assert!(matches!(
        way_out(&table, &parked, None, &(), entered(1_100)),
        WayOut::Open { new_state, .. } if new_state == "lost"
    ));
    assert_eq!(way_out(&table, &parked, None, &(), 5_000), WayOut::Stays);
}

/// **`LOOM-input`.** `way_out()` hands each guard the input it was given: a
/// way out that listens for a record is shut with none and open with one,
/// and the record tried is not changed by being shown it.
#[test]
fn looms_input_way_out_hands_the_guard_the_input() {
    let heard: Guard<Lease> = Box::new(
        |_lease: &Lease,
         input: Option<Input<'_>>,
         _came_back: Option<&serde_json::Value>,
         _params: &(),
         _at: Times| {
            input
                .is_none_or(|input| input.envelope_type != "reply")
                .then(|| "no reply".to_string())
        },
    );
    let table = vec![row("waiting", "reply", Some(heard), "replied")];
    let waiting = lease("waiting", 0);
    let arriving = |record_type: &str| Envelope {
        input: None,
        id: "reply-1".to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "elsewhere".to_string(),
        produced_at: 1,
        depends_on: Vec::new(),
        record: serde_json::Value::Null,
    };

    assert_eq!(way_out(&table, &waiting, None, &(), 0), WayOut::Stays);
    assert_eq!(
        way_out(
            &table,
            &waiting,
            Some(Input::new(&arriving("notice"))),
            &(),
            0
        ),
        WayOut::Stays
    );
    assert_eq!(
        way_out(
            &table,
            &waiting,
            Some(Input::new(&arriving("reply"))),
            &(),
            0
        ),
        moved("reply", "replied")
    );
    assert_eq!(waiting, lease("waiting", 0));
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
        Exited::Passed,
        row("checking", "passed", None, "landing"),
    )];

    assert_eq!(
        way_out(&table, &lease("checking", 0), None, &(), 0),
        WayOut::Stays
    );
}

/// A state with a command, with a way out after it passed to `landing` and
/// one after it failed to `queued`.
fn checking() -> Vec<Transition<Lease>> {
    vec![
        after(Exited::Passed, row("checking", "passed", None, "landing")),
        after(Exited::Failed, row("checking", "failed", None, "queued")),
    ]
}

/// **`LOOM-exit`.** `way_out_after()` takes the way out written for how the
/// command ended: passed goes to one state, failed to the other.
#[test]
fn looms_exit_way_out_after_takes_the_way_written_for_how_the_command_ended() {
    let record = lease("checking", 0);

    assert_eq!(
        way_out_after(&checking(), &record, Exited::Passed, None, &(), 0),
        moved("passed", "landing")
    );
    assert_eq!(
        way_out_after(&checking(), &record, Exited::Failed, None, &(), 0),
        moved("failed", "queued")
    );
}

/// **`LOOM-exit`.** A way out after a pass is shut when the command failed,
/// and when no command has ended; a way out after a failure the reverse.
#[test]
fn looms_exit_a_way_out_opens_only_for_the_ending_it_is_written_for() {
    let record = lease("checking", 0);
    let passed = vec![after(
        Exited::Passed,
        row("checking", "passed", None, "landing"),
    )];
    let failed = vec![after(
        Exited::Failed,
        row("checking", "failed", None, "queued"),
    )];

    assert_eq!(
        way_out_after(&passed, &record, Exited::Failed, None, &(), 0),
        WayOut::Stays
    );
    assert_eq!(way_out(&passed, &record, None, &(), 0), WayOut::Stays);
    assert_eq!(
        way_out_after(&failed, &record, Exited::Passed, None, &(), 0),
        WayOut::Stays
    );
    assert_eq!(way_out(&failed, &record, None, &(), 0), WayOut::Stays);
    assert_eq!(
        way_out_after(&failed, &record, Exited::Failed, None, &(), 0),
        moved("failed", "queued")
    );
}

/// **`LOOM-exit`** / **`LOOM-ladder`.** Two ways out after a pass are a
/// ladder: the first is taken while its guard passes, and when its guard
/// errors the second is taken.
#[test]
fn looms_exit_two_ways_out_after_a_pass_are_tried_in_order() {
    let table = vec![
        after(
            Exited::Passed,
            row("checking", "early", Some(expired()), "lost"),
        ),
        after(Exited::Passed, row("checking", "passed", None, "landing")),
    ];

    assert_eq!(
        way_out_after(
            &table,
            &lease("checking", 100),
            Exited::Passed,
            None,
            &(),
            100
        ),
        moved("passed", "landing")
    );
    assert_eq!(
        way_out_after(
            &table,
            &lease("checking", 100),
            Exited::Passed,
            None,
            &(),
            101
        ),
        moved("early", "lost")
    );
}

/// **`LOOM-exit`** / **`LOOM-ladder`.** The ladder is read in the order
/// written: a way out with no guard, written before the way out after a
/// pass, is taken first even though the command passed.
#[test]
fn looms_exit_a_row_written_before_the_way_out_after_a_command_is_taken_first() {
    let table = vec![
        row("checking", "abandon", None, "lost"),
        after(Exited::Passed, row("checking", "passed", None, "landing")),
    ];

    assert_eq!(
        way_out_after(&table, &lease("checking", 0), Exited::Passed, None, &(), 0),
        moved("abandon", "lost")
    );
}

/// **`LOOM-query`.** `way_out_after()` hands each guard what came back, for
/// that one try: a way out that reads it opens when it holds, and is shut
/// when it does not or when nothing came back.
#[test]
fn looms_query_way_out_after_hands_the_guard_what_came_back() {
    let none_open: Guard<Lease> = Box::new(
        |_lease: &Lease,
         _input: Option<Input<'_>>,
         came_back: Option<&serde_json::Value>,
         _params: &(),
         _at: Times| {
            (came_back.and_then(|json| json.get("open")) != Some(&serde_json::json!(0)))
                .then(|| "some are open".to_string())
        },
    );
    let table = vec![
        after(
            Exited::Passed,
            row("checking", "done", Some(none_open), "done"),
        ),
        after(Exited::Passed, row("checking", "passed", None, "waiting")),
    ];
    let record = lease("checking", 0);
    let none = serde_json::json!({ "open": 0 });
    let some = serde_json::json!({ "open": 2 });

    assert_eq!(
        way_out_after(&table, &record, Exited::Passed, Some(&none), &(), 0),
        moved("done", "done")
    );
    assert_eq!(
        way_out_after(&table, &record, Exited::Passed, Some(&some), &(), 0),
        moved("passed", "waiting")
    );
    assert_eq!(
        way_out_after(&table, &record, Exited::Passed, None, &(), 0),
        moved("passed", "waiting")
    );
}
