//! A loom written by state, as its diagram is drawn (decisions 0007, 0008).
//!
//! **`LOOM-construct`.** A definition that cannot be a loom is not built, and
//! every reason is reported. **`LOOM-ladder`.** The ways out of one state are a
//! ladder; the order the states are written in decides nothing.
//! **`LOOM-guard`.** `when` is a plain expression by the time a table holds
//! it, and `otherwise` is a way out with no condition. `after(duration)` is
//! a timeout (decision 0011): one more way out, open once a record has been
//! in the state that long, read from the time of entry and not from an
//! expression (decision 0019).

use std::error::Error;
use std::time::Duration;

use loom_core::{Expr, Guard, Opened, Times, Transition, WayOut, way_out};
use loom_engine::{
    construct::{ConstructionError, Loom, LoomParts, Timeout},
    define::{Definition, days, minutes},
    failure::FailureKind,
};
use serde::Serialize;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// How long a lease lasts in the dev loom: thirty minutes.
const LEASE: Duration = Duration::from_secs(30 * 60);

/// A dev loom, written here: a queued work item is leased, a lease that
/// runs out puts it back in the queue, and a returned result that is green
/// is the candidate, or else is refused.
fn dev() -> std::io::Result<Definition> {
    Ok(dev_leased_for(LEASE))
}

/// The dev loom, its lease `lease` long.
#[rustfmt::skip]
fn dev_leased_for(lease: Duration) -> Definition {
    Definition::new()
        .start("queued")
        .state("queued")
            .go("leased")
        .state("leased")
            .after(lease).go("queued")
        .state("checking")
        .state("returned")
            .when(finish_expr()).go("candidate")
            .otherwise("refused")
        .state("admitted")
        .state("rejected")
        .into()
}

/// The finish condition of the dev loom: the result is green.
fn finish_expr() -> Expr {
    Expr::field("green")
}

/// A record with two fields a condition can read, and beside them the
/// state a test holds it in, which is handed to `way_out` (decision 0025,
/// point 8).
#[derive(Debug, Clone, Serialize)]
struct Ticket {
    state: String,
    a: bool,
    b: bool,
}

/// The state a dev item is held in: what its `state` field says, for the
/// items written here.
fn state_of(item: &Value) -> &str {
    item["state"].as_str().unwrap_or_default()
}

fn ticket(state: &str, a: bool, b: bool) -> Ticket {
    Ticket {
        state: state.to_string(),
        a,
        b,
    }
}

/// The parts of `definition`, or its faults as one message.
fn parts<R: Serialize + 'static>(
    definition: impl Into<Definition>,
) -> Result<LoomParts<R>, String> {
    definition.into().parts("loom").map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })
}

/// The faults of `definition`, or an error if it has none.
fn faults(definition: impl Into<Definition>) -> Result<Vec<ConstructionError>, &'static str> {
    match definition.into().parts::<Ticket, ()>("loom") {
        Ok(_) => Err("the definition was built"),
        Err(errors) => Ok(errors),
    }
}

/// Whether the row named `event`, `from->to`, is open for `record`.
fn open(table: &[Transition<Ticket>], event: &str, record: &Ticket) -> Result<bool, String> {
    let row = table
        .iter()
        .find(|row| row.event == event)
        .ok_or_else(|| format!("no row named {event:?}"))?;
    Ok(row
        .guard
        .as_ref()
        .is_none_or(|guard| guard(record, None, &(), Times::at(0)).is_none()))
}

/// A row from `from` to `to`, named as a way out is.
fn way(from: &str, guard: Option<Guard<Value>>, to: &str) -> Transition<Value> {
    Transition {
        from: from.to_string(),
        event: format!("{from}->{to}"),
        guard,
        to: to.to_string(),
        exited: None,
        timeout: false,
    }
}

/// [`LEASE`] in milliseconds.
fn lease_ms() -> u64 {
    u64::try_from(LEASE.as_millis()).unwrap_or(u64::MAX)
}

/// The dev table written out by hand, row by row: each way out named
/// `from->to`. The lease is the time in the state compared to the lease
/// length, a timeout.
fn dev_table_by_hand() -> Vec<Transition<Value>> {
    let expired: Guard<Value> = Box::new(|_: &Value, _: Option<&Value>, _: &(), at: Times| {
        (at.in_state() < lease_ms()).then(|| "the lease stands".to_string())
    });
    vec![
        way("queued", None, "leased"),
        Transition {
            timeout: true,
            ..way("leased", Some(expired), "queued")
        },
        way("returned", Some(finish_expr().into_guard()), "candidate"),
        way("returned", None, "refused"),
    ]
}

/// Records in every state of the dev loom and one it does not have, with
/// the finish gate passing and not.
fn dev_items() -> Vec<Value> {
    let states = [
        "queued",
        "leased",
        "checking",
        "returned",
        "candidate",
        "refused",
        "admitted",
        "rejected",
        "done",
        "nowhere",
    ];
    let mut items = Vec::new();
    for state in states {
        for green in [true, false] {
            items.push(json!({
                "id": format!("work-{state}"),
                "state": state,
                "kind": "fix",
                "green": green,
            }));
        }
    }
    items
}

/// Times before the lease runs out, as it does, and after, for an item that
/// entered its state at the time 0.
fn times() -> [Times; 4] {
    [0, lease_ms() - 1, lease_ms(), u64::MAX].map(|now| Times::at(now).entered(0))
}

/// The names of a row.
fn names(row: &Transition<Value>) -> (&str, &str, &str) {
    (row.from.as_str(), row.event.as_str(), row.to.as_str())
}

/// **`LOOM-construct`.** The dev loom yields the table written out by
/// hand, row for row: the same states, each way out named `from->to`, in
/// the same order. A row has a guard exactly where the hand-written row has
/// one.
#[test]
fn looms_construct_dev_definition_yields_the_table_it_replaces() -> TestResult {
    let by_hand = dev_table_by_hand();
    let built = parts::<Value>(dev()?)?.table;

    assert_eq!(built.len(), by_hand.len());
    for (old, new) in by_hand.iter().zip(&built) {
        assert_eq!(names(new), names(old));
        assert_eq!(new.guard.is_some(), old.guard.is_some(), "{}", old.event);
    }
    Ok(())
}

/// **`LOOM-ladder`.** The dev definition behaves exactly as the table it
/// replaces: for every state, before and after the lease runs out, with the
/// finish gate passing and not, a step does the same thing.
#[test]
fn looms_ladder_dev_definition_steps_as_the_table_it_replaces() -> TestResult {
    let by_hand = dev_table_by_hand();
    let built = parts::<Value>(dev()?)?.table;
    let mut moved = 0;

    for item in dev_items() {
        for now in times() {
            let expected = way_out(&by_hand, state_of(&item), &item, &(), now);
            moved += usize::from(matches!(expected, WayOut::Open { .. }));

            assert_eq!(
                way_out(&built, state_of(&item), &item, &(), now),
                expected,
                "{item:?} at {now:?}"
            );
        }
    }
    // Not vacuous: queued and returned always move, and leased once it has
    // been leased for the lease length.
    assert_eq!(moved, 20);
    Ok(())
}

/// One state of the dev loom, written onto a definition with its ways out.
type WrittenState = fn(Definition) -> Definition;

/// Every state of the dev loom that has a way out, each with its ways out
/// in the order the dev definition writes them, so the states can be written
/// in any order.
fn dev_states() -> Vec<WrittenState> {
    vec![
        |d| d.state("queued").otherwise("leased").into(),
        |d| d.state("leased").after(LEASE).go("queued").into(),
        |d| {
            d.state("returned")
                .when(finish_expr())
                .go("candidate")
                .otherwise("refused")
                .into()
        },
    ]
}

/// `items` in an order `seed` decides: a Fisher–Yates shuffle driven by a
/// linear congruential generator, so a run is the same run every time.
fn shuffled<T>(mut items: Vec<T>, seed: u64) -> Vec<T> {
    let mut state = seed;
    for last in (1..items.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let pick = usize::try_from(state >> 33).unwrap_or(0) % (last + 1);
        items.swap(last, pick);
    }
    items
}

/// **`LOOM-ladder`.** The order in which states are written MUST NOT matter.
/// The dev loom's states written in two hundred orders, each with its ways
/// out in the order the definition gives them, make looms that all do what
/// the dev table does, for every state and time.
#[test]
fn looms_ladder_states_in_any_order_behave_the_same() -> TestResult {
    let items = dev_items();
    let built = parts::<Value>(dev()?)?.table;
    let mut orders = Vec::new();

    for seed in 0..200 {
        let states = shuffled(dev_states(), seed);
        let order: Vec<usize> = shuffled((0..states.len()).collect(), seed);
        if !orders.contains(&order) {
            orders.push(order);
        }

        let started = Definition::new().start("queued");
        let definition = states.into_iter().fold(started, |d, state| state(d));
        let table = parts::<Value>(definition)?.table;

        for item in &items {
            for now in times() {
                assert_eq!(
                    way_out(&table, state_of(item), item, &(), now),
                    way_out(&built, state_of(item), item, &(), now),
                    "seed {seed}: {item:?} at {now:?}"
                );
            }
        }
    }
    // The shuffle did shuffle: there are six orders of three states.
    assert_eq!(orders.len(), 6, "{orders:?}");
    Ok(())
}

/// What a step does with a ticket in `s` whose `a` and `b` both hold.
fn taken(definition: impl Into<Definition>) -> Result<WayOut, String> {
    let table = parts::<Ticket>(definition)?.table;
    Ok(way_out(&table, "s", &ticket("s", true, true), &(), 0))
}

/// Moved by the way out `event` to `new_state`, open for `reason`.
fn moved(event: &str, new_state: &str, reason: Opened) -> WayOut {
    WayOut::Open {
        event: event.to_string(),
        new_state: new_state.to_string(),
        reason,
    }
}

/// **`LOOM-ladder`.** A step MUST NOT fail because two guards pass for the
/// same record: of two open ways out of one state the first written is
/// taken, and the definition is built without complaint.
#[test]
fn looms_ladder_two_open_ways_out_take_the_first_written() -> TestResult {
    let overlapping = Definition::new()
        .start("s")
        .state("s")
        .when(Expr::field("a"))
        .go("x")
        .when(Expr::field("b"))
        .go("y");

    assert_eq!(taken(overlapping)?, moved("s->x", "x", Opened::When));
    Ok(())
}

/// **`LOOM-ladder`.** Only the order of the transitions out of one state
/// matters: the same two overlapping ways out, swapped, take the other.
#[test]
fn looms_ladder_swapping_two_overlapping_ways_out_takes_the_other() -> TestResult {
    let swapped = Definition::new()
        .start("s")
        .state("s")
        .when(Expr::field("b"))
        .go("y")
        .when(Expr::field("a"))
        .go("x");

    assert_eq!(taken(swapped)?, moved("s->y", "y", Opened::When));
    Ok(())
}

/// **`LOOM-guard`.** `otherwise` is the last rung: a way out with no guard,
/// taken exactly when no way out written before it is open.
#[test]
fn looms_guard_otherwise_is_the_last_rung() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .start("s")
            .state("s")
            .when(Expr::field("a"))
            .go("x")
            .when(Expr::field("b"))
            .go("y")
            .otherwise("z"),
    )?
    .table;

    assert!(
        table
            .iter()
            .any(|row| row.event == "s->z" && row.guard.is_none())
    );
    for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
        let record = ticket("s", a, b);

        assert_eq!(open(&table, "s->x", &record)?, a, "a at {a} {b}");
        assert_eq!(open(&table, "s->y", &record)?, b, "b at {a} {b}");
        assert!(open(&table, "s->z", &record)?);

        let expected = match (a, b) {
            (true, _) => moved("s->x", "x", Opened::When),
            (false, true) => moved("s->y", "y", Opened::When),
            (false, false) => moved("s->z", "z", Opened::Otherwise),
        };
        assert_eq!(
            way_out(&table, &record.state, &record, &(), 0),
            expected,
            "at {a} {b}"
        );
    }
    Ok(())
}

/// **`LOOM-guard`.** An `otherwise` with no way out before it is always
/// taken. A way out whose condition cannot be evaluated is not open, so the
/// ladder goes on to the `otherwise` under it.
#[test]
fn looms_guard_otherwise_alone_and_under_an_unreadable_condition() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .start("alone")
            .state("alone")
            .otherwise("x")
            .state("unreadable")
            .when(Expr::field("missing"))
            .go("x")
            .otherwise("y"),
    )?
    .table;

    for (a, b) in [(false, false), (true, true)] {
        assert_eq!(
            way_out(&table, "alone", &ticket("alone", a, b), &(), 0),
            moved("alone->x", "x", Opened::Otherwise)
        );
        let unreadable = ticket("unreadable", a, b);
        assert!(!open(&table, "unreadable->x", &unreadable)?);
        assert_eq!(
            way_out(&table, &unreadable.state, &unreadable, &(), 0),
            moved("unreadable->y", "y", Opened::Otherwise)
        );
    }
    Ok(())
}

/// **`LOOM-construct`.** A way out with no condition has no guard, and a
/// way out is named `from->to`: it has no name of its own (decision 0019).
#[test]
fn looms_construct_definition_rows_are_named() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .start("queued")
            .state("queued")
            .go("leased")
            .state("leased")
            .when(Expr::field("a"))
            .go("lost"),
    )?
    .table;

    let rows: Vec<_> = table
        .iter()
        .map(|row| {
            (
                row.from.as_str(),
                row.event.as_str(),
                row.guard.is_some(),
                row.to.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            ("queued", "queued->leased", false, "leased"),
            ("leased", "leased->lost", true, "lost"),
        ]
    );
    Ok(())
}

/// **`LOOM-construct`** / **`LOOM-start`.** A definition that names no
/// start is refused.
#[test]
fn looms_construct_no_start_is_refused() -> TestResult {
    let definition = Definition::new().state("queued").go("leased");

    assert_eq!(faults(definition)?, vec![ConstructionError::NoStart]);
    Ok(())
}

/// A way out of `state` to `to`, the table's row `row`, that can never be
/// taken.
fn dead(row: usize, state: &str, to: &str) -> ConstructionError {
    ConstructionError::DeadWayOut {
        row,
        state: state.to_string(),
        to: to.to_string(),
    }
}

/// **`LOOM-construct`.** A way out written after an unconditioned one of its
/// state can never be taken, and is refused when the definition is built,
/// naming the state and where the dead way out goes: with a condition or
/// without, and even when the state is opened twice. An unconditioned way
/// out written last, under conditioned ones, is the ladder's last rung and
/// no fault.
#[test]
fn looms_construct_a_way_out_after_an_unconditioned_one_is_refused() -> TestResult {
    let together = Definition::new()
        .start("queued")
        .state("queued")
        .go("leased")
        .go("lost");
    let conditioned = Definition::new()
        .start("queued")
        .state("queued")
        .go("leased")
        .when(Expr::field("a"))
        .go("lost");
    let apart = Definition::new()
        .start("queued")
        .state("queued")
        .go("leased")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .go("running")
        .state("queued")
        .go("lost");
    let expected = vec![dead(1, "queued", "lost")];

    assert_eq!(faults(together)?, expected);
    assert_eq!(faults(conditioned)?, expected);
    assert_eq!(faults(apart)?, vec![dead(3, "queued", "lost")]);
    Ok(())
}

/// **`LOOM-construct`.** `otherwise` must be the last way out of its state:
/// whatever is written after it there is refused, another `otherwise`
/// included.
#[test]
fn looms_construct_otherwise_must_be_the_last_way_out() -> TestResult {
    let first = Definition::new()
        .start("leased")
        .state("leased")
        .otherwise("running")
        .when(Expr::field("a"))
        .go("lost");
    let twice = Definition::new()
        .start("leased")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .otherwise("running")
        .otherwise("queued");

    assert_eq!(faults(first)?, vec![dead(1, "leased", "lost")]);
    assert_eq!(faults(twice)?, vec![dead(2, "leased", "queued")]);
    Ok(())
}

/// **`LOOM-construct`** / **`LOOM-start`.** A start the definition never
/// mentions is refused, named. A state with no way out is mentioned by a
/// way out going to it, or by being opened, and that is enough.
#[test]
fn looms_construct_unknown_start_is_refused() -> TestResult {
    let unknown = Definition::new()
        .start("inbox")
        .state("queued")
        .go("leased");

    assert_eq!(
        faults(unknown)?,
        vec![ConstructionError::UnknownStart {
            state: "inbox".to_string(),
        }]
    );

    // `leased` is only gone to and `waiting` is only opened: both terminal,
    // both mentioned.
    let gone_to = Definition::new()
        .start("leased")
        .state("queued")
        .go("leased");
    assert!(parts::<Ticket>(gone_to).is_ok());
    let opened = Definition::new()
        .state("queued")
        .go("leased")
        .state("waiting")
        .start("waiting");
    assert!(parts::<Ticket>(opened).is_ok());
    Ok(())
}

/// **`LOOM-construct`.** Every fault is reported, not only the first: each
/// dead way out in the order written, then the start. A definition with
/// the same dead ways out and no start says that first.
#[test]
fn looms_construct_definition_faults_are_all_reported() -> TestResult {
    let definition = Definition::new()
        .state("b")
        .otherwise("x")
        .otherwise("y")
        .state("a")
        .go("x")
        .go("y")
        .state("b")
        .go("x")
        .go("y");
    let dead_ways = [
        dead(1, "b", "y"),
        dead(3, "a", "y"),
        dead(4, "b", "x"),
        dead(5, "b", "y"),
    ];

    let mut expected = vec![ConstructionError::NoStart];
    expected.extend(dead_ways.clone());
    assert_eq!(faults(definition.clone())?, expected);

    let mut expected = dead_ways.to_vec();
    expected.push(ConstructionError::UnknownStart {
        state: "nowhere".to_string(),
    });
    assert_eq!(faults(definition.start("nowhere"))?, expected);
    Ok(())
}

/// **`LOOM-construct`.** Each of a definition's faults is a construction
/// failure and says what is wrong in words.
#[test]
fn looms_construct_definition_faults_are_construction_failures() {
    let state = || "leased".to_string();
    let cases = [
        (ConstructionError::NoStart, "the definition names no start"),
        (
            dead(0, "leased", "lost"),
            "state \"leased\": the way out to \"lost\" can never be taken, it is written after a way out with no condition",
        ),
        (
            ConstructionError::UnknownStart { state: state() },
            "the start \"leased\" is not a state the loom has",
        ),
    ];

    for (error, message) in cases {
        assert_eq!(error.kind(), FailureKind::Construction);
        assert_eq!(error.to_string(), message);
    }
}

/// **`LOOM-construct`.** The manifest is derived from the definition,
/// under the name the parts are handed: a definition has no name of its
/// own.
#[test]
fn looms_construct_manifest_is_derived_from_the_definition() -> TestResult {
    let manifest = dev()?
        .parts::<Value, ()>("dev")
        .map_err(|errors| format!("{errors:?}"))?
        .manifest;

    assert_eq!(manifest.name, "dev");
    assert_eq!(manifest.id, "dev");
    Ok(())
}

/// **`LOOM-construct`** / **`LOOM-start`.** The parts carry the start the
/// definition names and every state it has, as plain data.
#[test]
fn looms_construct_parts_carry_the_start_and_the_states() -> TestResult {
    let parts = parts::<Value>(dev()?)?;

    assert_eq!(parts.start, "queued");
    for state in ["queued", "checking", "returned", "admitted", "rejected"] {
        assert!(parts.states.iter().any(|named| named == state), "{state}");
    }
    // **`LOOM-timeout`.** Each `after` is also said as data: the lease, on
    // `leased`.
    let lease = u64::try_from(LEASE.as_millis())?;
    let timeout = |state: &str| Timeout {
        state: state.to_string(),
        after: lease,
    };
    assert_eq!(parts.timeouts, [timeout("leased")]);
    Ok(())
}

/// **`LOOM-construct`.** A definition's parts are what `Loom::new`
/// validates: wired with an address, the dev definition makes a loom, and
/// the loom hands back what the definition said. Unwired, it is refused for
/// the address alone.
#[test]
fn looms_construct_dev_definition_makes_a_loom() -> TestResult {
    let mut dev_parts = parts::<Value>(dev()?)?;
    dev_parts.manifest.endpoint = "http://127.0.0.1:3000".to_string();
    let Ok(dev_loom) = Loom::new(dev_parts) else {
        return Err("the dev definition did not construct".into());
    };
    assert_eq!(dev_loom.start(), "queued");

    let Err(unwired) = Loom::new(parts::<Value>(dev()?)?) else {
        return Err("an unwired definition constructed".into());
    };
    assert_eq!(
        unwired,
        vec![ConstructionError::InvalidEndpoint {
            endpoint: String::new(),
        }]
    );
    Ok(())
}

/// **`LOOM-construct`.** A state that is open offers what the definition
/// offers, and each closes the state: nothing written before is lost.
#[test]
fn looms_construct_an_open_state_closes_into_the_definition() -> TestResult {
    let parts = Definition::new()
        .state("queued")
        .start("queued")
        .state("queued")
        .state("queued")
        .go("leased")
        .state("returned")
        .go("done")
        .state("leased")
        .state("done")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .parts::<Ticket, ()>("loom")
        .map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(parts.start, "queued");
    assert_eq!(
        parts.states,
        ["queued", "returned", "leased", "done", "lost"]
    );
    assert_eq!(parts.table.len(), 3);
    Ok(())
}

/// What a step does with a ticket in `waiting`, with `a` as given, that has
/// been there for `waited` milliseconds.
fn after_waiting(table: &[Transition<Ticket>], a: bool, waited: u64) -> WayOut {
    let entered_at = 1_700_000_000_000;
    way_out(
        table,
        "waiting",
        &ticket("waiting", a, false),
        &(),
        Times::at(entered_at + waited).entered(entered_at),
    )
}

/// **`LOOM-construct`** / **`LOOM-guard`.** `after(duration)` reads as a way
/// out and is one: a row like any other, named `from->to`, whose guard is
/// open once the time in this state is at least the duration, in
/// milliseconds, as it reads the time of entry it is handed. A record that
/// has been in the state one millisecond less stays; at the duration it
/// goes, whatever the record's fields say.
#[test]
fn looms_construct_after_is_a_way_out_open_once_the_duration_has_passed() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .start("waiting")
            .state("waiting")
            .after(Duration::from_secs(60))
            .go("lost"),
    )?
    .table;

    assert_eq!(table.len(), 1);
    assert_eq!(table[0].from, "waiting");
    assert_eq!(table[0].event, "waiting->lost");
    assert_eq!(table[0].to, "lost");

    let built = table[0].guard.as_ref().ok_or("the timeout has no guard")?;
    for waited in [0, 1, 59_999, 60_000, 60_001, u64::MAX] {
        let at = Times::at(waited).entered(0);
        for (a, b) in [(false, false), (true, true)] {
            let waiting = ticket("waiting", a, b);
            assert_eq!(
                built(&waiting, None, &(), at).is_none(),
                waited >= 60_000,
                "after {waited}"
            );
        }
    }

    assert_eq!(after_waiting(&table, false, 0), WayOut::Stays);
    assert_eq!(after_waiting(&table, false, 59_999), WayOut::Stays);
    assert_eq!(
        after_waiting(&table, false, 60_000),
        moved("waiting->lost", "lost", Opened::After)
    );
    assert_eq!(
        after_waiting(&table, false, 86_400_000),
        moved("waiting->lost", "lost", Opened::After)
    );
    Ok(())
}

/// **`LOOM-ladder`.** A timeout is a rung on the ladder like any other
/// (decision 0011). A way out written above it is taken first, even once the
/// time has passed; and one written below it is taken until the time has
/// passed.
#[test]
fn looms_ladder_after_is_a_rung_on_the_ladder() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .start("waiting")
            .state("waiting")
            .when(Expr::field("a"))
            .go("checking")
            .after(minutes(1))
            .go("lost")
            .otherwise("asked"),
    )?
    .table;

    for waited in [0, 59_999, 60_000, 600_000] {
        assert_eq!(
            after_waiting(&table, true, waited),
            moved("waiting->checking", "checking", Opened::When),
            "after {waited}"
        );
    }
    assert_eq!(
        after_waiting(&table, false, 59_999),
        moved("waiting->asked", "asked", Opened::Otherwise)
    );
    assert_eq!(
        after_waiting(&table, false, 60_000),
        moved("waiting->lost", "lost", Opened::After)
    );
    Ok(())
}

/// **`LOOM-construct`.** A timeout is a condition, so it does not close its
/// state: ways out may follow it. Written after an unconditioned way out it
/// can never be taken, and is refused as any other would be.
#[test]
fn looms_construct_after_follows_the_rules_of_the_ladder() -> TestResult {
    let two_timeouts = Definition::new()
        .start("waiting")
        .state("waiting")
        .after(minutes(1))
        .go("nudged")
        .after(days(7))
        .go("lost");
    assert_eq!(parts::<Ticket>(two_timeouts)?.table.len(), 2);

    let unreachable = Definition::new()
        .start("waiting")
        .state("waiting")
        .go("checking")
        .after(minutes(1))
        .go("lost");
    assert_eq!(faults(unreachable)?, vec![dead(1, "waiting", "lost")]);
    Ok(())
}

/// **`LOOM-construct`.** The helpers say a duration as a definition reads
/// it, and a duration too long to count is the longest wait there is: it is
/// built, and its way out stays shut.
#[test]
fn looms_construct_durations_read_as_they_are_written() -> TestResult {
    assert_eq!(minutes(1), Duration::from_secs(60));
    assert_eq!(minutes(90), Duration::from_secs(5_400));
    assert_eq!(days(7), Duration::from_secs(604_800));

    let table = parts::<Ticket>(
        Definition::new()
            .start("waiting")
            .state("waiting")
            .after(Duration::MAX)
            .go("lost"),
    )?
    .table;
    assert_eq!(after_waiting(&table, false, u64::MAX / 2), WayOut::Stays);
    Ok(())
}

/// **`LOOM-construct`.** In the dev definition the lease is a timeout,
/// written `after(lease)` on `leased`, and nothing is stamped on a work
/// item for it. That way out is the only one that waits for a time.
#[test]
fn looms_construct_dev_definition_lease_is_its_only_timeout() -> TestResult {
    let short = Duration::from_millis(20);
    let parts = parts::<Value>(dev_leased_for(short))?;

    // The rows that open for a record that only waits: the same item, shut
    // when it has just entered and open twenty milliseconds on.
    let mut timeouts = Vec::new();
    for row in &parts.table {
        let Some(guard) = &row.guard else { continue };
        let item = json!({ "id": "work-1", "state": row.from, "red_tests": ["login"] });
        let shut = guard(&item, None, &(), Times::at(1_019).entered(1_000)).is_some();
        let open = guard(&item, None, &(), Times::at(1_020).entered(1_000)).is_none();
        if shut && open {
            timeouts.push(row.event.as_str());
        }
    }
    assert_eq!(timeouts, ["leased->queued"]);
    Ok(())
}
