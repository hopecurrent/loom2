//! A loom written by state, as its diagram is drawn (decision 0007).
//!
//! **`LOOM-construct`.** A definition that cannot be a loom is not built, and
//! every reason is reported. **`LOOM-loop`.** The order a definition is
//! written in decides nothing. **`LOOM-guard`.** `when`, `unless` and
//! `otherwise` are plain expressions by the time a table holds them.

use std::error::Error;

use loom_core::{Expr, Op, Stateful, Step, Transition, step, walk};
use loom_server::{
    construct::{ConstructionError, EntryState, Loom, LoomParts, Produced},
    define::Definition,
    domains::{
        ci::{self, CI_TABLE, Candidate},
        dev::{self, DEV_TABLE, WorkItem, finish_expr, lease_has_run_out},
    },
    failure::FailureKind,
};
use serde::Serialize;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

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
    definition.into().parts().map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })
}

/// The faults of `definition`, or an error if it has none.
fn faults(definition: impl Into<Definition>) -> Result<Vec<ConstructionError>, &'static str> {
    match definition.into().parts::<Ticket, ()>() {
        Ok(_) => Err("the definition was built"),
        Err(errors) => Ok(errors),
    }
}

/// Whether the row named `event` is open for `record`.
fn open(
    table: &[Transition<Ticket, (), String>],
    event: &str,
    record: &Ticket,
) -> Result<bool, String> {
    let row = table
        .iter()
        .find(|row| row.event == event)
        .ok_or_else(|| format!("no row named {event:?}"))?;
    Ok(row
        .guard
        .as_ref()
        .is_none_or(|guard| guard(record, &(), 0).is_none()))
}

/// The dev table as it was written by hand before the definition replaced
/// it: one literal row for each transition, the lease pair behind a guard
/// and its negation, then the catch-all row.
fn dev_table_by_hand() -> Vec<Transition<WorkItem>> {
    let expired = || Expr::compare(Op::Gt, Expr::Now, Expr::field("fence"));
    vec![
        Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &["stamp_lease", "write_item"],
        },
        Transition {
            from: "leased",
            event: "timeout",
            guard: Some(expired().into_guard()),
            to: Some("lost"),
            effects: &["write_item"],
        },
        Transition {
            from: "leased",
            event: "start",
            guard: Some(Expr::negate(expired()).into_guard()),
            to: Some("running"),
            effects: &["write_item"],
        },
        Transition {
            from: "running",
            event: "timeout",
            guard: Some(expired().into_guard()),
            to: Some("lost"),
            effects: &["write_item"],
        },
        Transition {
            from: "lost",
            event: "reclaim",
            guard: None,
            to: Some("queued"),
            effects: &["write_item"],
        },
        Transition {
            from: "returned",
            event: "finish",
            guard: Some(finish_expr().into_guard()),
            to: Some("candidate"),
            effects: &["write_item"],
        },
        Transition {
            from: "admitted",
            event: "accept",
            guard: None,
            to: Some("done"),
            effects: &["write_item"],
        },
        Transition {
            from: "rejected",
            event: "reject",
            guard: None,
            to: Some("queued"),
            effects: &["write_item"],
        },
        Transition {
            from: "*",
            event: "*",
            guard: None,
            to: None,
            effects: &[],
        },
    ]
}

/// Work items in every state of the dev loom and one it does not have, with
/// the finish gate passing and not. Each lease runs out after 1000.
fn dev_items() -> Vec<WorkItem> {
    let states = [
        "queued",
        "leased",
        "running",
        "lost",
        "returned",
        "candidate",
        "admitted",
        "rejected",
        "done",
        "nowhere",
    ];
    let mut items = Vec::new();
    for state in states {
        for green in [vec!["login".to_string()], Vec::new()] {
            let mut item = WorkItem::new(
                format!("work-{state}"),
                "fix",
                vec!["login".to_string()],
                vec!["src/".to_string()],
            );
            item.state = state.to_string();
            item.fence = 1_000;
            item.green_tests = green;
            items.push(item);
        }
    }
    items
}

/// Times before the lease runs out, as it does, and after.
const TIMES: [u64; 4] = [0, 1_000, 1_001, u64::MAX];

/// The names of a row, whatever holds them.
fn names<S: AsRef<str>>(row: &Transition<WorkItem, (), S>) -> (&str, &str, Option<&str>, &[&str]) {
    (
        row.from.as_ref(),
        row.event.as_ref(),
        row.to.as_ref().map(AsRef::as_ref),
        row.effects,
    )
}

/// **`LOOM-construct`.** The dev definition yields the table it replaces,
/// row for row: the same states, the same event names, the same effects, in
/// the same order, the catch-all row last. A row has a guard exactly where
/// the hand-written row had one.
#[test]
fn looms_construct_dev_definition_yields_the_table_it_replaces() -> TestResult {
    let by_hand = dev_table_by_hand();
    let built = parts::<WorkItem>(dev::definition())?.table;

    assert_eq!(built.len(), by_hand.len());
    assert_eq!(DEV_TABLE.len(), by_hand.len());
    for ((old, new), held) in by_hand.iter().zip(&built).zip(DEV_TABLE.iter()) {
        assert_eq!(names(new), names(old));
        assert_eq!(names(held), names(old));
        assert_eq!(new.guard.is_some(), old.guard.is_some(), "{}", old.event);
        assert_eq!(held.guard.is_some(), old.guard.is_some(), "{}", old.event);
    }
    Ok(())
}

/// **`LOOM-loop`.** The dev definition behaves exactly as the table it
/// replaces: for every state, before and after the lease runs out, with the
/// finish gate passing and not, a pass does the same thing, and a named
/// event gets the same answer.
#[test]
fn looms_loop_dev_definition_steps_as_the_table_it_replaces() -> TestResult {
    let by_hand = dev_table_by_hand();
    let built = parts::<WorkItem>(dev::definition())?.table;
    let mut moved = 0;

    for item in dev_items() {
        for now in TIMES {
            let expected = step(&by_hand, &item, &(), now);
            moved += usize::from(matches!(expected, Step::Moved { .. }));

            assert_eq!(step(&built, &item, &(), now), expected, "{item:?} at {now}");
            assert_eq!(
                step(&DEV_TABLE, &item, &(), now),
                expected,
                "{item:?} at {now}"
            );
            for row in &by_hand {
                assert_eq!(
                    walk(&DEV_TABLE, &item, row.event, &(), now),
                    walk(&by_hand, &item, row.event, &(), now),
                    "{item:?} on {} at {now}",
                    row.event
                );
            }
        }
    }
    // Not vacuous: queued, lost, admitted and rejected always move, leased
    // always moves one way or the other, running moves once its lease is
    // out, and returned moves when its gate passes.
    assert_eq!(moved, 48);
    Ok(())
}

/// One way out of the dev loom, written onto a definition.
type Way = fn(Definition) -> Definition;

/// Every way out of the dev loom, each reopening its state, so they can be
/// written in any order.
fn dev_ways() -> Vec<Way> {
    const WRITE: &[&str] = &["write_item"];
    vec![
        |d| {
            d.state("queued")
                .go("leased")
                .named("claim")
                .effects(&["stamp_lease", "write_item"])
                .into()
        },
        |d| {
            d.state("leased")
                .when(lease_has_run_out())
                .go("lost")
                .named("timeout")
                .effects(WRITE)
                .into()
        },
        |d| {
            d.state("leased")
                .otherwise()
                .go("running")
                .named("start")
                .effects(WRITE)
                .into()
        },
        |d| {
            d.state("running")
                .when(lease_has_run_out())
                .go("lost")
                .named("timeout")
                .effects(WRITE)
                .into()
        },
        |d| {
            d.state("lost")
                .go("queued")
                .named("reclaim")
                .effects(WRITE)
                .into()
        },
        |d| {
            d.state("returned")
                .when(finish_expr())
                .go("candidate")
                .named("finish")
                .effects(WRITE)
                .into()
        },
        |d| {
            d.state("admitted")
                .go("done")
                .named("accept")
                .effects(WRITE)
                .into()
        },
        |d| {
            d.state("rejected")
                .go("queued")
                .named("reject")
                .effects(WRITE)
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

/// **`LOOM-loop`.** The order of rows MUST NOT decide. The dev loom's ways
/// out written in two hundred orders, states and the ways out of one state
/// alike, give looms that all do what the dev table does, for every state
/// and time.
#[test]
fn looms_loop_shuffled_definition_behaves_the_same() -> TestResult {
    let items = dev_items();
    let mut orders = Vec::new();

    for seed in 0..200 {
        let ways = shuffled(dev_ways(), seed);
        let order: Vec<usize> = shuffled((0..ways.len()).collect(), seed);
        if !orders.contains(&order) {
            orders.push(order);
        }

        let definition = ways
            .into_iter()
            .fold(Loom::define("dev").enters_at("queued"), |d, way| way(d));
        let table = parts::<WorkItem>(definition)?.table;

        for item in &items {
            for now in TIMES {
                assert_eq!(
                    step(&table, item, &(), now),
                    step(&DEV_TABLE, item, &(), now),
                    "seed {seed}: {item:?} at {now}"
                );
            }
        }
    }
    // The shuffle did shuffle.
    assert!(orders.len() > 150, "{} distinct orders", orders.len());
    Ok(())
}

/// **`LOOM-guard`.** `otherwise` is open exactly when no sibling is, beside
/// a `when` and an `unless`, wherever among them it is written; `unless` is
/// open exactly when its condition does not hold.
#[test]
fn looms_guard_otherwise_is_open_exactly_when_no_sibling_is() -> TestResult {
    let first = Loom::define("pair")
        .enters_at("s")
        .state("s")
        .otherwise()
        .go("z")
        .named("otherwise")
        .when(Expr::field("a"))
        .go("x")
        .named("when")
        .unless(Expr::field("b"))
        .go("y")
        .named("unless");
    let last = Loom::define("pair")
        .enters_at("s")
        .state("s")
        .when(Expr::field("a"))
        .go("x")
        .named("when")
        .unless(Expr::field("b"))
        .go("y")
        .named("unless")
        .otherwise()
        .go("z")
        .named("otherwise");
    let mut taken = 0;

    for definition in [first, last] {
        let table = parts::<Ticket>(definition)?.table;
        for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
            let record = ticket("s", a, b);
            let when = open(&table, "when", &record)?;
            let unless = open(&table, "unless", &record)?;
            let otherwise = open(&table, "otherwise", &record)?;

            assert_eq!(when, a, "when at {a} {b}");
            assert_eq!(unless, !b, "unless at {a} {b}");
            assert_eq!(otherwise, !(when || unless), "otherwise at {a} {b}");

            if otherwise {
                taken += 1;
                assert_eq!(
                    step(&table, &record, &(), 0),
                    Step::Moved {
                        event: "otherwise".to_string(),
                        new_state: "z".to_string(),
                        effects: Vec::new(),
                    }
                );
            }
        }
    }
    assert_eq!(taken, 2);
    Ok(())
}

/// **`LOOM-guard`.** An `otherwise` with no sibling is always open; beside a
/// way out with no condition it never is. A sibling that cannot be evaluated
/// is not shut, so `otherwise` does not open on it.
#[test]
fn looms_guard_otherwise_alone_and_beside_an_unconditioned_way_out() -> TestResult {
    let table = parts::<Ticket>(
        Loom::define("edges")
            .enters_at("alone")
            .state("alone")
            .otherwise()
            .go("x")
            .named("alone")
            .state("beside")
            .go("x")
            .named("always")
            .otherwise()
            .go("y")
            .named("never")
            .state("unreadable")
            .when(Expr::field("missing"))
            .go("x")
            .otherwise()
            .go("y")
            .named("unsure"),
    )?
    .table;

    for (a, b) in [(false, false), (true, true)] {
        let record = ticket("any", a, b);
        assert!(open(&table, "alone", &record)?);
        assert!(open(&table, "always", &record)?);
        assert!(!open(&table, "never", &record)?);
        assert!(!open(&table, "unsure", &record)?);
    }
    assert_eq!(
        step(&table, &ticket("unreadable", true, true), &(), 0),
        Step::Stays
    );
    Ok(())
}

/// **`LOOM-construct`.** A way out with no condition has no guard, an
/// unnamed way out is named `from->to`, effects stay in the order written,
/// and the catch-all row is appended.
#[test]
fn looms_construct_definition_rows_are_named_and_end_in_the_catch_all() -> TestResult {
    let table = parts::<Ticket>(
        Loom::define("small")
            .enters_at("queued")
            .state("queued")
            .go("leased")
            .effects(&["stamp", "notify"])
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
                row.to.as_deref(),
                row.effects,
            )
        })
        .collect();
    let none: &[&str] = &[];
    assert_eq!(
        rows,
        vec![
            (
                "queued",
                "queued->leased",
                false,
                Some("leased"),
                &["stamp", "notify"][..]
            ),
            ("leased", "leased->lost", true, Some("lost"), none),
            ("*", "*", false, None, none),
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** A definition that names no default entry state is
/// refused.
#[test]
fn looms_construct_no_default_entry_state_is_refused() -> TestResult {
    let definition = Loom::define("lost").state("queued").go("leased");

    assert_eq!(
        faults(definition)?,
        vec![ConstructionError::NoDefaultEntryState]
    );
    Ok(())
}

/// **`LOOM-construct`.** Two ways out of one state with no condition are
/// refused, naming the state, even when the state is opened twice. One
/// unconditioned way out beside conditioned ones is not a fault construction
/// can see.
#[test]
fn looms_construct_two_unconditioned_ways_out_are_refused() -> TestResult {
    let together = Loom::define("torn")
        .enters_at("queued")
        .state("queued")
        .go("leased")
        .go("lost");
    let apart = Loom::define("torn")
        .enters_at("queued")
        .state("queued")
        .go("leased")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .go("running")
        .state("queued")
        .go("lost");
    let expected = vec![ConstructionError::TwoUnconditioned {
        state: "queued".to_string(),
    }];

    assert_eq!(faults(together)?, expected);
    assert_eq!(faults(apart)?, expected);
    Ok(())
}

/// **`LOOM-construct`.** Two `otherwise` out of one state are refused,
/// naming the state.
#[test]
fn looms_construct_two_otherwise_are_refused() -> TestResult {
    let definition = Loom::define("torn")
        .enters_at("leased")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .otherwise()
        .go("running")
        .otherwise()
        .go("queued");

    assert_eq!(
        faults(definition)?,
        vec![ConstructionError::TwoOtherwise {
            state: "leased".to_string(),
        }]
    );
    Ok(())
}

/// **`LOOM-construct`.** An entry state the definition never mentions is
/// refused, the default and the others alike. A state with no way out is
/// mentioned by a way out going to it, or by being opened, and that is
/// enough.
#[test]
fn looms_construct_unknown_entry_state_is_refused() -> TestResult {
    let unknown = Loom::define("stray")
        .enters_at("inbox")
        .state("queued")
        .go("leased")
        .enters("runner", "returned")
        .enters_as("ci", "admission", "admitted");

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
    let terminal = Loom::define("ends")
        .enters_at("leased")
        .state("queued")
        .go("leased")
        .state("waiting")
        .enters("runner", "waiting");
    assert!(parts::<Ticket>(terminal).is_ok());
    Ok(())
}

/// **`LOOM-construct`.** Every fault is reported, not only the first: the
/// missing default entry state, then each state's in the order the states
/// were first written, then the entry states.
#[test]
fn looms_construct_definition_faults_are_all_reported() -> TestResult {
    let definition = Loom::define("wrong")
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
        .go("y")
        .enters("runner", "nowhere");

    assert_eq!(
        faults(definition)?,
        vec![
            ConstructionError::NoDefaultEntryState,
            ConstructionError::TwoUnconditioned {
                state: "b".to_string(),
            },
            ConstructionError::TwoOtherwise {
                state: "b".to_string(),
            },
            ConstructionError::TwoUnconditioned {
                state: "a".to_string(),
            },
            ConstructionError::UnknownEntryState {
                state: "nowhere".to_string(),
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** Each of a definition's faults is a construction
/// failure and says what is wrong in words.
#[test]
fn looms_construct_definition_faults_are_construction_failures() {
    let state = || "leased".to_string();
    let cases = [
        (
            ConstructionError::NoDefaultEntryState,
            "the definition has no default entry state",
        ),
        (
            ConstructionError::TwoUnconditioned { state: state() },
            "state \"leased\" has more than one way out with no condition",
        ),
        (
            ConstructionError::TwoOtherwise { state: state() },
            "state \"leased\" has more than one `otherwise`",
        ),
        (
            ConstructionError::UnknownEntryState { state: state() },
            "entry state \"leased\" is not a state the definition mentions",
        ),
    ];

    for (error, message) in cases {
        assert_eq!(error.kind(), FailureKind::Construction);
        assert_eq!(error.to_string(), message);
    }
}

/// **`LOOM-construct`.** The manifest is derived from the definition: the
/// dev loom consumes `work-item` and produces `candidate`, under the
/// definition's name. A type produced on entering two states is named once.
#[test]
fn looms_construct_manifest_is_derived_from_the_definition() -> TestResult {
    let manifest = parts::<WorkItem>(dev::definition())?.manifest;

    assert_eq!(manifest.name, "dev");
    assert_eq!(manifest.id, "dev");
    assert_eq!(manifest.consumes, ["work-item"]);
    assert_eq!(manifest.produces, ["candidate"]);

    let twice = Loom::define("twice")
        .enters_at("queued")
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

/// **`LOOM-construct`.** The parts carry the entry states and what is
/// produced on entering a state, as plain data, and the last `enters_at`
/// stands.
#[test]
fn looms_construct_parts_carry_entry_states_and_what_is_produced() -> TestResult {
    let parts = parts::<WorkItem>(dev::definition().enters_at("lost").enters_at("queued"))?;

    assert_eq!(parts.default_entry_state, "queued");
    assert_eq!(
        parts.entry_states,
        vec![
            EntryState {
                upstream: "runner".to_string(),
                record_type: None,
                state: "returned".to_string(),
            },
            EntryState {
                upstream: "ci".to_string(),
                record_type: Some("admission".to_string()),
                state: "admitted".to_string(),
            },
            EntryState {
                upstream: "ci".to_string(),
                record_type: Some("rejection".to_string()),
                state: "rejected".to_string(),
            },
        ]
    );
    assert_eq!(
        parts.produces_on_entering,
        vec![Produced {
            record_type: "candidate".to_string(),
            on_entering: "candidate".to_string(),
        }]
    );
    assert!(parts.records.is_empty());
    assert!(parts.upstreams.is_empty());
    assert!(parts.effects.is_empty());
    Ok(())
}

/// **`LOOM-construct`.** A definition's parts are what `Loom::new`
/// validates: wired with an address and the effects its rows name, the dev
/// and ci definitions each make a loom, and the loom hands back what the
/// definition said. Unwired, they are refused for the address and the
/// effects alone.
#[test]
fn looms_construct_dev_and_ci_definitions_make_looms() -> TestResult {
    let mut dev_parts = parts::<WorkItem>(dev::definition())?;
    dev_parts.manifest.endpoint = "http://127.0.0.1:3000".to_string();
    dev_parts.effects = vec!["stamp_lease".to_string(), "write_item".to_string()];
    let Ok(dev_loom) = Loom::new(dev_parts) else {
        return Err("the dev definition did not construct".into());
    };
    assert_eq!(dev_loom.table().len(), DEV_TABLE.len());
    assert_eq!(dev_loom.default_entry_state(), "queued");
    assert_eq!(dev_loom.entry_states().len(), 3);
    assert_eq!(dev_loom.produces_on_entering().len(), 1);

    let mut ci_parts = parts::<Candidate>(ci::definition())?;
    assert_eq!(ci_parts.manifest.consumes, ["candidate"]);
    assert_eq!(ci_parts.manifest.produces, ["admission", "rejection"]);
    assert_eq!(ci_parts.table.len(), CI_TABLE.len());
    ci_parts.manifest.endpoint = "http://127.0.0.1:3001".to_string();
    ci_parts.effects = vec!["write_candidate".to_string()];
    assert!(Loom::new(ci_parts).is_ok());

    let Err(unwired) = Loom::new(parts::<Candidate>(ci::definition())?) else {
        return Err("an unwired definition constructed".into());
    };
    let effect = |row| ConstructionError::UnknownEffect {
        row,
        effect: "write_candidate".to_string(),
    };
    assert_eq!(
        unwired,
        vec![
            effect(0),
            effect(1),
            effect(2),
            ConstructionError::InvalidEndpoint {
                endpoint: String::new(),
            },
        ]
    );
    Ok(())
}

/// **`LOOM-construct`.** A state that is open offers what the definition
/// offers, and each closes the state: nothing written before is lost.
#[test]
fn looms_construct_an_open_state_closes_into_the_definition() -> TestResult {
    let parts = Loom::define("closing")
        .state("queued")
        .enters_at("queued")
        .state("queued")
        .consumes("work-item")
        .state("queued")
        .go("leased")
        .enters("runner", "returned")
        .state("returned")
        .go("done")
        .enters_as("ci", "admission", "leased")
        .state("leased")
        .produces("candidate")
        .on_entering("done")
        .state("leased")
        .when(Expr::field("a"))
        .go("lost")
        .parts::<Ticket, ()>()
        .map_err(|errors| format!("{errors:?}"))?;

    assert_eq!(parts.default_entry_state, "queued");
    assert_eq!(parts.manifest.consumes, ["work-item"]);
    assert_eq!(parts.manifest.produces, ["candidate"]);
    assert_eq!(parts.entry_states.len(), 2);
    assert_eq!(parts.table.len(), 4);
    Ok(())
}
