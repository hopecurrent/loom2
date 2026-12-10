//! A loom written by state, as its diagram is drawn (decisions 0007, 0008).
//!
//! **`LOOM-construct`.** A definition that cannot be a loom is not built, and
//! every reason is reported. **`LOOM-ladder`.** The ways out of one state are a
//! ladder; the order the states are written in decides nothing.
//! **`LOOM-guard`.** `when`, `unless` and `after` are plain expressions by
//! the time a table holds them, and `otherwise` is a way out with no
//! condition. `after(duration)` is a timeout (decision 0011): one more way
//! out, open once a record has been in the state that long.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Expr, Input, Op, Stateful, Times, Transition, WayOut, way_out};
use loom_engine::{
    construct::{ConstructionError, Loom, LoomParts, Produced, Source, Timeout},
    define::{Definition, arrived, days, minutes},
    failure::FailureKind,
};
use serde::Serialize;
use serde_json::{Value, json};

mod example;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// How long a lease lasts in the dev example.
const LEASE: Duration = example::THIRTY_MINUTES;

/// The dev example, `examples/definitions/dev.json`.
fn dev() -> std::io::Result<Definition> {
    example::definition("dev")
}

/// What replies to a work item in the dev example, written here by hand: a
/// `work-result` arrived, whose `green_tests` hold the item's `red_tests`
/// and whose `changed_files` lie under the item's `allowed_paths`.
fn passing_result() -> Expr {
    Expr::All(vec![
        arrived("work-result"),
        Expr::subset(
            Expr::field("red_tests"),
            Expr::input("green_tests"),
            "tests still red",
        ),
        Expr::prefixed(
            Expr::input("changed_files"),
            Expr::field("allowed_paths"),
            "changed files outside allowed paths",
        ),
    ])
}

/// The finish gate of the dev example, written here by hand: a
/// work-result's own `green_tests` hold its `red_tests`, and its
/// `changed_files` lie under its `allowed_paths`.
fn finish_expr() -> Expr {
    Expr::All(vec![
        Expr::subset(
            Expr::field("red_tests"),
            Expr::field("green_tests"),
            "tests still red",
        ),
        Expr::prefixed(
            Expr::field("changed_files"),
            Expr::field("allowed_paths"),
            "changed files outside allowed paths",
        ),
    ])
}

/// A record with two fields a condition can read.
#[derive(Debug, Clone, Serialize)]
struct Ticket {
    state: String,
    a: bool,
    b: bool,
}

impl Stateful for Ticket {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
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

/// Whether the row named `event` is open for `record`.
fn open(table: &[Transition<Ticket>], event: &str, record: &Ticket) -> Result<bool, String> {
    let row = table
        .iter()
        .find(|row| row.event == event)
        .ok_or_else(|| format!("no row named {event:?}"))?;
    Ok(row
        .guard
        .as_ref()
        .is_none_or(|guard| guard(record, None, None, &(), Times::at(0)).is_none()))
}

/// A row from `from` to `to`, named as an unnamed way out is.
fn way(from: &str, guard: Option<Expr>, to: &str, effects: &[&str]) -> Transition<Value> {
    Transition {
        from: from.to_string(),
        event: format!("{from}->{to}"),
        guard: guard.map(Expr::into_guard),
        to: to.to_string(),
        effects: effects.iter().map(|effect| (*effect).to_string()).collect(),
        exited: None,
    }
}

/// [`LEASE`] in milliseconds.
fn lease_ms() -> u64 {
    u64::try_from(LEASE.as_millis()).unwrap_or(u64::MAX)
}

/// The dev table written out by hand, row by row: each way out named
/// `from->to`, the ways out that listen for a record above the ones that do
/// not, and no effect on any of them. The lease is the
/// time in the state compared to the lease length.
fn dev_table_by_hand() -> Vec<Transition<Value>> {
    let expired = || Expr::compare(Op::Ge, Expr::SinceEntered, Expr::literal(lease_ms()));
    vec![
        way("queued", Some(passing_result()), "checking", &[]),
        way("queued", None, "leased", &[]),
        way("leased", Some(passing_result()), "checking", &[]),
        way("leased", Some(expired()), "queued", &[]),
        way("checking", Some(arrived("admission")), "done", &[]),
        way("checking", Some(arrived("rejection")), "queued", &[]),
        way("returned", Some(finish_expr()), "candidate", &[]),
        way("returned", None, "refused", &[]),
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
        for green in [vec!["login"], Vec::new()] {
            items.push(json!({
                "id": format!("work-{state}"),
                "state": state,
                "kind": "fix",
                "red_tests": ["login"],
                "allowed_paths": ["src/"],
                "green_tests": green,
                "changed_files": [],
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

/// No input, and each record the dev loom is shown as one: a work-result
/// that passes for [`dev_items`], one that does not, an admission and a
/// rejection.
fn inputs() -> Vec<Option<Envelope>> {
    let arriving = |record_type: &str, record: Value| Envelope {
        input: None,
        id: format!("{record_type}-1"),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: "elsewhere".to_string(),
        produced_at: 1,
        depends_on: Vec::new(),
        record,
    };
    let green = json!({ "green_tests": ["login"], "changed_files": ["src/a.rs"] });
    let red = json!({ "green_tests": [], "changed_files": ["src/a.rs"] });
    vec![
        None,
        Some(arriving("work-result", green)),
        Some(arriving("work-result", red)),
        Some(arriving("admission", json!({}))),
        Some(arriving("rejection", json!({}))),
    ]
}

/// The names of a row.
fn names(row: &Transition<Value>) -> (&str, &str, &str, &[String]) {
    (
        row.from.as_str(),
        row.event.as_str(),
        row.to.as_str(),
        row.effects.as_slice(),
    )
}

/// **`LOOM-construct`.** The dev example yields the table written out by
/// hand, row for row: the same states, each way out named `from->to`, the
/// same effects, in the same order. A row has a
/// guard exactly where the hand-written row has one.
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

/// **`LOOM-ladder`** / **`LOOM-input`.** The dev definition behaves exactly
/// as the table it replaces: for every state, before and after the lease
/// runs out, with the finish gate passing and not, with no input and with
/// each record that may arrive as one, a step does the same thing.
#[test]
fn looms_ladder_dev_definition_steps_as_the_table_it_replaces() -> TestResult {
    let by_hand = dev_table_by_hand();
    let built = parts::<Value>(dev()?)?.table;
    let mut moved = 0;

    for item in dev_items() {
        for now in times() {
            for input in inputs() {
                let input = input.as_ref().map(Input::new);
                let expected = way_out(&by_hand, &item, input, &(), now);
                moved += usize::from(matches!(expected, WayOut::Open { .. }));

                assert_eq!(
                    way_out(&built, &item, input, &(), now),
                    expected,
                    "{item:?} at {now:?}"
                );
            }
        }
    }
    // Not vacuous: queued and returned always move; leased moves on a
    // work-result that passes, and otherwise once it has been leased for
    // the lease length; checking moves on an admission and on a rejection.
    assert_eq!(moved, 120);
    Ok(())
}

/// One state of the dev loom, written onto a definition with its ways out.
type WrittenState = fn(Definition) -> Definition;

/// Every state of the dev loom that has a way out, each with its ways out
/// in the order the dev definition writes them, so the states can be written
/// in any order.
fn dev_states() -> Vec<WrittenState> {
    vec![
        |d| {
            d.state("queued")
                .when(passing_result())
                .go("checking")
                .otherwise()
                .go("leased")
                .into()
        },
        |d| {
            d.state("leased")
                .when(passing_result())
                .go("checking")
                .after(LEASE)
                .go("queued")
                .into()
        },
        |d| {
            d.state("checking")
                .when(arrived("admission"))
                .go("done")
                .when(arrived("rejection"))
                .go("queued")
                .into()
        },
        |d| {
            d.state("returned")
                .when(finish_expr())
                .go("candidate")
                .otherwise()
                .go("refused")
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

        // What the dev loom consumes, so what its states wait for can arrive.
        let consuming = Definition::new()
            .entry("queued")
            .consumes("work-result")
            .consumes("admission")
            .consumes("rejection");
        let definition = states.into_iter().fold(consuming, |d, state| state(d));
        let table = parts::<Value>(definition)?.table;

        for item in &items {
            for now in times() {
                for input in inputs() {
                    assert_eq!(
                        way_out(&table, item, input.as_ref().map(Input::new), &(), now),
                        way_out(&built, item, input.as_ref().map(Input::new), &(), now),
                        "seed {seed}: {item:?} at {now:?}"
                    );
                }
            }
        }
    }
    // The shuffle did shuffle: there are twenty-four orders of four states.
    assert!(orders.len() > 20, "{} distinct orders", orders.len());
    Ok(())
}

/// What a step does with a ticket in `s` whose `a` and `b` both hold.
fn taken(definition: impl Into<Definition>) -> Result<WayOut, String> {
    let table = parts::<Ticket>(definition)?.table;
    Ok(way_out(&table, &ticket("s", true, true), None, &(), 0))
}

fn moved(event: &str, new_state: &str) -> WayOut {
    WayOut::Open {
        event: event.to_string(),
        new_state: new_state.to_string(),
        effects: Vec::new(),
    }
}

/// **`LOOM-ladder`.** A step MUST NOT fail because two guards pass for the
/// same record: of two open ways out of one state the first written is
/// taken, and the definition is built without complaint.
#[test]
fn looms_ladder_two_open_ways_out_take_the_first_written() -> TestResult {
    let overlapping = Definition::new()
        .entry("s")
        .state("s")
        .when(Expr::field("a"))
        .go("x")
        .when(Expr::field("b"))
        .go("y");

    assert_eq!(taken(overlapping)?, moved("s->x", "x"));
    Ok(())
}

/// **`LOOM-ladder`.** Only the order of the transitions out of one state
/// matters: the same two overlapping ways out, swapped, take the other.
#[test]
fn looms_ladder_swapping_two_overlapping_ways_out_takes_the_other() -> TestResult {
    let swapped = Definition::new()
        .entry("s")
        .state("s")
        .when(Expr::field("b"))
        .go("y")
        .when(Expr::field("a"))
        .go("x");

    assert_eq!(taken(swapped)?, moved("s->y", "y"));
    Ok(())
}

/// **`LOOM-guard`.** `otherwise` is the last rung: a way out with no guard,
/// taken exactly when no way out written before it is open. `unless` is open
/// exactly when its condition does not hold.
#[test]
fn looms_guard_otherwise_is_the_last_rung() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .entry("s")
            .state("s")
            .when(Expr::field("a"))
            .go("x")
            .named("when")
            .unless(Expr::field("b"))
            .go("y")
            .named("unless")
            .otherwise()
            .go("z")
            .named("otherwise"),
    )?
    .table;

    assert!(
        table
            .iter()
            .any(|row| row.event == "otherwise" && row.guard.is_none())
    );
    for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
        let record = ticket("s", a, b);

        assert_eq!(open(&table, "when", &record)?, a, "when at {a} {b}");
        assert_eq!(open(&table, "unless", &record)?, !b, "unless at {a} {b}");
        assert!(open(&table, "otherwise", &record)?);

        let expected = match (a, b) {
            (true, _) => moved("when", "x"),
            (false, false) => moved("unless", "y"),
            (false, true) => moved("otherwise", "z"),
        };
        assert_eq!(
            way_out(&table, &record, None, &(), 0),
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
            .entry("alone")
            .state("alone")
            .otherwise()
            .go("x")
            .named("alone")
            .state("unreadable")
            .when(Expr::field("missing"))
            .go("x")
            .named("unsure")
            .otherwise()
            .go("y")
            .named("else"),
    )?
    .table;

    for (a, b) in [(false, false), (true, true)] {
        assert_eq!(
            way_out(&table, &ticket("alone", a, b), None, &(), 0),
            moved("alone", "x")
        );
        let unreadable = ticket("unreadable", a, b);
        assert!(!open(&table, "unsure", &unreadable)?);
        assert_eq!(
            way_out(&table, &unreadable, None, &(), 0),
            moved("else", "y")
        );
    }
    Ok(())
}

/// **`LOOM-construct`.** A way out with no condition has no guard, an
/// unnamed way out is named `from->to`, and effects stay in the order
/// written.
#[test]
fn looms_construct_definition_rows_are_named() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .entry("queued")
            .state("queued")
            .go("leased")
            .run("stamp", [])
            .run("notify", [])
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
                row.effects.clone(),
            )
        })
        .collect();
    let none: Vec<String> = Vec::new();
    assert_eq!(
        rows,
        vec![
            (
                "queued",
                "queued->leased",
                false,
                "leased",
                vec!["stamp".to_string(), "notify".to_string()]
            ),
            ("leased", "leased->lost", true, "lost", none),
        ]
    );
    Ok(())
}

/// **`LOOM-construct`** / **`LOOM-entry`.** A definition that names no entry
/// state is refused.
#[test]
fn looms_construct_no_entry_state_is_refused() -> TestResult {
    let definition = Definition::new().state("queued").go("leased");

    assert_eq!(faults(definition)?, vec![ConstructionError::NoEntryState]);
    Ok(())
}

/// A way out of `state` to `to` that can never be taken.
fn dead(state: &str, to: &str) -> ConstructionError {
    ConstructionError::DeadWayOut {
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
        .entry("queued")
        .state("queued")
        .go("leased")
        .go("lost");
    let conditioned = Definition::new()
        .entry("queued")
        .state("queued")
        .go("leased")
        .when(Expr::field("a"))
        .go("lost");
    let apart = Definition::new()
        .entry("queued")
        .state("queued")
        .go("leased")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .go("running")
        .state("queued")
        .go("lost");
    let expected = vec![dead("queued", "lost")];

    assert_eq!(faults(together)?, expected);
    assert_eq!(faults(conditioned)?, expected);
    assert_eq!(faults(apart)?, expected);
    Ok(())
}

/// **`LOOM-construct`.** `otherwise` must be the last way out of its state:
/// whatever is written after it there is refused, another `otherwise`
/// included.
#[test]
fn looms_construct_otherwise_must_be_the_last_way_out() -> TestResult {
    let first = Definition::new()
        .entry("leased")
        .state("leased")
        .otherwise()
        .go("running")
        .when(Expr::field("a"))
        .go("lost");
    let twice = Definition::new()
        .entry("leased")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .otherwise()
        .go("running")
        .otherwise()
        .go("queued");

    assert_eq!(faults(first)?, vec![dead("leased", "lost")]);
    assert_eq!(faults(twice)?, vec![dead("leased", "queued")]);
    Ok(())
}

/// **`LOOM-construct`.** An entry state the definition never mentions is
/// refused, each one named. A state with no way out is
/// mentioned by a way out going to it, or by being opened, and that is
/// enough.
#[test]
fn looms_construct_unknown_entry_state_is_refused() -> TestResult {
    let unknown = Definition::new()
        .entry("inbox")
        .state("queued")
        .go("leased")
        .entry("returned")
        .entry("admitted");

    assert_eq!(
        faults(unknown)?,
        vec![
            ConstructionError::UnknownEntryState {
                state: "inbox".to_string(),
            },
            ConstructionError::UnknownEntryState {
                state: "returned".to_string(),
            },
            ConstructionError::UnknownEntryState {
                state: "admitted".to_string(),
            },
        ]
    );

    // `leased` is only gone to and `waiting` is only opened: both terminal,
    // both mentioned.
    let terminal = Definition::new()
        .entry("leased")
        .state("queued")
        .go("leased")
        .state("waiting")
        .entry("waiting");
    assert!(parts::<Ticket>(terminal).is_ok());
    Ok(())
}

/// **`LOOM-construct`.** Every fault is reported, not only the first: each
/// dead way out in the order written, then the entry states. A definition
/// with the same dead ways out and no entry state says that first.
#[test]
fn looms_construct_definition_faults_are_all_reported() -> TestResult {
    let definition = Definition::new()
        .state("b")
        .otherwise()
        .go("x")
        .otherwise()
        .go("y")
        .state("a")
        .go("x")
        .go("y")
        .state("b")
        .go("x")
        .go("y");
    let dead_ways = [
        dead("b", "y"),
        dead("a", "y"),
        dead("b", "x"),
        dead("b", "y"),
    ];

    let mut expected = vec![ConstructionError::NoEntryState];
    expected.extend(dead_ways.clone());
    assert_eq!(faults(definition.clone())?, expected);

    let mut expected = dead_ways.to_vec();
    expected.push(ConstructionError::UnknownEntryState {
        state: "nowhere".to_string(),
    });
    assert_eq!(faults(definition.entry("nowhere"))?, expected);
    Ok(())
}

/// **`LOOM-construct`.** Each of a definition's faults is a construction
/// failure and says what is wrong in words.
#[test]
fn looms_construct_definition_faults_are_construction_failures() {
    let state = || "leased".to_string();
    let cases = [
        (
            ConstructionError::NoEntryState,
            "the definition names no entry state",
        ),
        (
            dead("leased", "lost"),
            "state \"leased\": the way out to \"lost\" can never be taken, it is written after a way out with no condition",
        ),
        (
            ConstructionError::UnknownEntryState { state: state() },
            "entry state \"leased\" is not a state the loom has",
        ),
        (
            ConstructionError::NotAnEntryState {
                source: Source::upstream("http://runner.test/"),
                record_type: "work-result".to_string(),
                state: state(),
            },
            "upstream \"http://runner.test\": \"work-result\" records are bound to \"leased\", which the definition does not name as an entry state",
        ),
        (
            ConstructionError::NotAnEntryState {
                source: Source::Posted,
                record_type: "work-item".to_string(),
                state: state(),
            },
            "posted: \"work-item\" records are bound to \"leased\", which the definition does not name as an entry state",
        ),
        (
            ConstructionError::NotAnEntryState {
                source: Source::Leaf("work".to_string()),
                record_type: "worked".to_string(),
                state: state(),
            },
            "leaf \"work\": \"worked\" records are bound to \"leased\", which the definition does not name as an entry state",
        ),
    ];

    for (error, message) in cases {
        assert_eq!(error.kind(), FailureKind::Construction);
        assert_eq!(error.to_string(), message);
    }
}

/// **`LOOM-construct`.** The manifest is derived from the definition: the
/// dev loom consumes work items and the replies that name them, and produces
/// `lease` and `candidate`, under the name the parts are handed: a
/// definition has no name of its own. A type produced on entering two
/// states is named once.
#[test]
fn looms_construct_manifest_is_derived_from_the_definition() -> TestResult {
    let manifest = dev()?
        .parts::<Value, ()>("dev")
        .map_err(|errors| format!("{errors:?}"))?
        .manifest;

    assert_eq!(manifest.name, "dev");
    assert_eq!(manifest.id, "dev");
    assert_eq!(
        manifest.consumes,
        ["work-item", "work-result", "admission", "rejection"]
    );
    assert_eq!(manifest.produces, ["lease", "candidate"]);

    let twice = Definition::new()
        .entry("queued")
        .state("queued")
        .go("done")
        .consumes("work-item")
        .consumes("hint")
        .produces("notice")
        .on_entering("queued")
        .produces("notice")
        .on_entering("done");
    let manifest = parts::<Ticket>(twice)?.manifest;
    assert_eq!(manifest.consumes, ["work-item", "hint"]);
    assert_eq!(manifest.produces, ["notice"]);
    Ok(())
}

/// **`LOOM-construct`** / **`LOOM-entry`.** The parts carry the entry states
/// the definition names and what is produced on entering a state, as plain
/// data. They carry no binding: a definition names no source.
#[test]
fn looms_construct_parts_carry_entry_states_and_what_is_produced() -> TestResult {
    let parts = parts::<Value>(dev()?)?;

    assert_eq!(
        parts.entries,
        ["queued", "returned", "admitted", "rejected"]
    );
    assert!(parts.bindings.is_empty());
    assert_eq!(
        parts.produces_on_entering,
        vec![
            Produced {
                record_type: "lease".to_string(),
                on_entering: "leased".to_string(),
            },
            Produced {
                record_type: "candidate".to_string(),
                on_entering: "candidate".to_string(),
            },
        ]
    );
    // **`LOOM-timeout`.** Each `after` is also said as data: the lease, on
    // `leased`.
    let lease = u64::try_from(LEASE.as_millis())?;
    let timeout = |state: &str| Timeout {
        state: state.to_string(),
        after: lease,
    };
    assert_eq!(parts.timeouts, [timeout("leased")]);
    assert!(parts.upstreams.is_empty());
    assert!(parts.effects.is_empty());
    Ok(())
}

/// **`LOOM-construct`.** A definition's parts are what `Loom::new`
/// validates: wired with an address, the dev and ci definitions each make a
/// loom, and the loom hands back what the definition said. Neither names an
/// effect, so neither needs one declared. Unwired, the dev definition is
/// refused for the address alone.
#[test]
fn looms_construct_dev_and_ci_definitions_make_looms() -> TestResult {
    let mut dev_parts = parts::<Value>(dev()?)?;
    dev_parts.manifest.endpoint = "http://127.0.0.1:3000".to_string();
    let Ok(dev_loom) = Loom::new(dev_parts) else {
        return Err("the dev definition did not construct".into());
    };
    assert_eq!(dev_loom.entries().len(), 4);
    assert!(dev_loom.bindings().is_empty());
    assert_eq!(dev_loom.produces_on_entering().len(), 2);

    let mut ci_parts = parts::<Value>(example::definition("ci")?)?;
    assert_eq!(ci_parts.manifest.consumes, ["candidate"]);
    assert_eq!(ci_parts.manifest.produces, ["admission", "rejection"]);
    ci_parts.manifest.endpoint = "http://127.0.0.1:3001".to_string();
    assert!(Loom::new(ci_parts).is_ok());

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
        .entry("queued")
        .state("queued")
        .consumes("work-item")
        .state("queued")
        .go("leased")
        .entry("returned")
        .state("returned")
        .go("done")
        .entry("leased")
        .state("leased")
        .produces("candidate")
        .on_entering("done")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .parts::<Ticket, ()>("loom")
        .map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(parts.entries, ["queued", "returned", "leased"]);
    assert_eq!(parts.manifest.consumes, ["work-item"]);
    assert_eq!(parts.manifest.produces, ["candidate"]);
    assert_eq!(parts.table.len(), 3);
    Ok(())
}

/// What a step does with a ticket in `waiting`, with `a` as given, that has
/// been there for `waited` milliseconds.
fn after_waiting(table: &[Transition<Ticket>], a: bool, waited: u64) -> WayOut {
    let entered_at = 1_700_000_000_000;
    way_out(
        table,
        &ticket("waiting", a, false),
        None,
        &(),
        Times::at(entered_at + waited).entered(entered_at),
    )
}

/// **`LOOM-construct`** / **`LOOM-guard`.** `after(duration)` reads as a way
/// out and is one: a row like any other, named `from->to` unless it is given
/// a name, with no effect, whose guard is the plain expression "the time in
/// this state is at least the duration, in milliseconds". A record that has
/// been in the state one millisecond less stays; at the duration it goes.
#[test]
fn looms_construct_after_is_a_way_out_open_once_the_duration_has_passed() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .entry("waiting")
            .state("waiting")
            .after(Duration::from_secs(60))
            .go("lost"),
    )?
    .table;

    assert_eq!(table.len(), 1);
    assert_eq!(table[0].from, "waiting");
    assert_eq!(table[0].event, "waiting->lost");
    assert_eq!(table[0].to, "lost");
    assert!(table[0].effects.is_empty());

    let by_hand: loom_core::Guard<Ticket> =
        Expr::compare(Op::Ge, Expr::SinceEntered, Expr::literal(60_000)).into_guard();
    let built = table[0].guard.as_ref().ok_or("the timeout has no guard")?;
    for waited in [0, 1, 59_999, 60_000, 60_001, u64::MAX] {
        let at = Times::at(waited).entered(0);
        let waiting = ticket("waiting", false, false);
        assert_eq!(
            built(&waiting, None, None, &(), at),
            by_hand(&waiting, None, None, &(), at)
        );
    }

    assert_eq!(after_waiting(&table, false, 0), WayOut::Stays);
    assert_eq!(after_waiting(&table, false, 59_999), WayOut::Stays);
    assert_eq!(
        after_waiting(&table, false, 60_000),
        moved("waiting->lost", "lost")
    );
    assert_eq!(
        after_waiting(&table, false, 86_400_000),
        moved("waiting->lost", "lost")
    );
    Ok(())
}

/// **`LOOM-ladder`.** A timeout is a rung on the ladder like any other
/// (decision 0011). A way out written above it is taken first, even once the
/// time has passed; one written below it is taken until the time has passed;
/// and it can be named, as any way out can.
#[test]
fn looms_ladder_after_is_a_rung_on_the_ladder() -> TestResult {
    let table = parts::<Ticket>(
        Definition::new()
            .entry("waiting")
            .state("waiting")
            .when(Expr::field("a"))
            .go("checking")
            .after(minutes(1))
            .go("lost")
            .named("timeout")
            .otherwise()
            .go("asked"),
    )?
    .table;

    for waited in [0, 59_999, 60_000, 600_000] {
        assert_eq!(
            after_waiting(&table, true, waited),
            moved("waiting->checking", "checking"),
            "after {waited}"
        );
    }
    assert_eq!(
        after_waiting(&table, false, 59_999),
        moved("waiting->asked", "asked")
    );
    assert_eq!(
        after_waiting(&table, false, 60_000),
        moved("timeout", "lost")
    );
    Ok(())
}

/// **`LOOM-construct`.** A timeout is a condition, so it does not close its
/// state: ways out may follow it. Written after an unconditioned way out it
/// can never be taken, and is refused as any other would be.
#[test]
fn looms_construct_after_follows_the_rules_of_the_ladder() -> TestResult {
    let two_timeouts = Definition::new()
        .entry("waiting")
        .state("waiting")
        .after(minutes(1))
        .go("nudged")
        .after(days(7))
        .go("lost");
    assert_eq!(parts::<Ticket>(two_timeouts)?.table.len(), 2);

    let unreachable = Definition::new()
        .entry("waiting")
        .state("waiting")
        .go("checking")
        .after(minutes(1))
        .go("lost");
    assert_eq!(faults(unreachable)?, vec![dead("waiting", "lost")]);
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
            .entry("waiting")
            .state("waiting")
            .after(Duration::MAX)
            .go("lost"),
    )?
    .table;
    assert_eq!(after_waiting(&table, false, u64::MAX / 2), WayOut::Stays);
    Ok(())
}

/// **`LOOM-construct`.** The dev definition names no effect on any way out:
/// the lease is a timeout, written `after(lease)` on `leased`, and nothing
/// is stamped on a work item for it. That way out is the only one that waits
/// for a time.
#[test]
fn looms_construct_dev_definition_names_no_effect_on_any_way_out() -> TestResult {
    let short = Duration::from_millis(20);
    let parts = parts::<Value>(example::definition_with("dev", short)?)?;

    assert!(parts.effects.is_empty());
    for row in &parts.table {
        assert!(
            row.effects.is_empty(),
            "{} names {:?}",
            row.event,
            row.effects
        );
    }

    // The rows that open for a record that only waits: the same item, shut
    // when it has just entered and open twenty milliseconds on.
    let mut timeouts = Vec::new();
    for row in &parts.table {
        let Some(guard) = &row.guard else { continue };
        let item = json!({ "id": "work-1", "state": row.from, "red_tests": ["login"] });
        let shut = guard(&item, None, None, &(), Times::at(1_019).entered(1_000)).is_some();
        let open = guard(&item, None, None, &(), Times::at(1_020).entered(1_000)).is_none();
        if shut && open {
            timeouts.push(row.event.as_str());
        }
    }
    assert_eq!(timeouts, ["leased->queued"]);
    Ok(())
}
