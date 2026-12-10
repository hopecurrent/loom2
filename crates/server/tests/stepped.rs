//! **`LOOM-step`.** A dev loom and a ci loom, written here, stepped by hand.
//!
//! Each test builds the loom, keeps its records in a store in memory, and calls `Engine::step` at times the test chooses. No
//! test here sleeps, sets a timer or speaks HTTP: what arrives is handed in
//! as an arrival, and the clock is a number.
//!
//! A record a test wants in a given state is held there from the time 0, as
//! a loom holds the records it starts with; the steps do the rest.
//!
//! **`LOOM-timeout`.** A timeout is one more way out (decision 0011): the
//! dev loom's lease is `after(lease)` on `leased`, and a state with no
//! timeout parks its records for as long as nothing arrives for them.

use std::error::Error;
use std::time::Duration;

use loom_core::{Envelope, Expr, Stateful};
use loom_engine::construct::{Loom, LoomParts};
use loom_engine::define::Definition;
use loom_engine::{Arrival, Engine, MemoryStore, Outcome, Stepped};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

type Dev = Engine<Value, MemoryStore<Value>>;

/// How long a lease lasts in the dev loom: thirty minutes.
const LEASE: Duration = Duration::from_secs(30 * 60);

/// The dev loom: a queued work item is leased; a lease that runs out puts
/// it back in the queue; a returned result that is green is the candidate,
/// or else is refused. `checking` has no way out.
#[rustfmt::skip]
fn dev() -> Definition {
    Definition::new()
        .start("queued")
        .state("queued")
            .go("leased")
        .state("leased")
            .after(LEASE).go("queued")
        .state("checking")
        .state("returned")
            .when(Expr::field("green")).go("candidate")
            .otherwise("refused")
        .into()
}

/// The ci loom: a candidate in `testing` whose merge, type and lint checks
/// are all green is admitted, or else is rejected.
#[rustfmt::skip]
fn ci() -> Definition {
    Definition::new()
        .start("queued")
        .state("queued")
            .go("testing")
        .state("testing")
            .when(Expr::All(vec![
                Expr::field("merge_ok"),
                Expr::field("type_ok"),
                Expr::field("lint_ok"),
            ])).go("admitted")
            .otherwise("rejected")
        .into()
}

/// How long the dev loom's lease lasts, in milliseconds: a record held from
/// the time 0 has been in its state that long at this time.
fn lease_ms() -> u64 {
    u64::try_from(LEASE.as_millis()).unwrap_or(u64::MAX)
}

/// The loom `definition` makes, built and checked. A record sent to no
/// state is placed at the start: in the dev loom, `queued`.
fn loom<R: Serialize + 'static>(definition: Definition) -> Result<Loom<R>, String> {
    let mut parts: LoomParts<R> = definition
        .parts("dev")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = format!("{}::stepped-test", parts.manifest.name);
    parts.manifest.endpoint = "http://loom.test".to_string();
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// The dev loom with nothing held.
fn dev_engine() -> Result<Dev, Box<dyn Error>> {
    Ok(Engine::new(loom(dev())?, MemoryStore::new()))
}

/// The dev loom holding `record` alone, under the ID `r1`, in a state it
/// entered at the time 0.
fn dev_holding(record: Value) -> Result<Dev, Box<dyn Error>> {
    let mut store = MemoryStore::new();
    store.insert("r1", record, 0);
    Ok(Engine::new(loom(dev())?, store))
}

/// The ci loom holding `candidate` alone, under the ID `r1`.
fn ci_holding(candidate: Value) -> Result<Dev, Box<dyn Error>> {
    let mut store = MemoryStore::new();
    store.insert("r1", candidate, 0);
    Ok(Engine::new(loom(ci())?, store))
}

/// Step with nothing arriving at `now`, and return the state `r1` is left
/// in with what the step returned.
fn step<R>(
    engine: &mut Engine<R, MemoryStore<R>>,
    now: u64,
) -> Result<(String, Stepped), Box<dyn Error>>
where
    R: Stateful + Clone + Serialize + DeserializeOwned,
{
    let stepped = engine.step(&[], &[], now)?;
    let held = engine.store().get("r1").ok_or("r1 is not held")?;
    Ok((held.record().state().to_string(), stepped))
}

/// When `r1` entered the state it is in.
fn entered_at<R>(engine: &Engine<R, MemoryStore<R>>) -> Option<u64>
where
    R: Stateful + Clone + Serialize + DeserializeOwned,
{
    engine.store().get("r1").map(|held| held.entered_at)
}

/// A record of the dev loom in `state`, with the fields a work item has and
/// the one a work-result adds: whether it is green.
fn record(state: &str, green: bool) -> Value {
    json!({
        "id": "work-1",
        "state": state,
        "kind": "fix",
        "allowed_paths": ["src/"],
        "green": green,
    })
}

/// A candidate in `testing` whose lint check is `lint_ok`.
fn testing_candidate(lint_ok: bool) -> Value {
    json!({
        "id": "cand-1",
        "state": "testing",
        "merge_ok": true,
        "type_ok": true,
        "lint_ok": lint_ok,
    })
}

fn envelope(
    id: &str,
    record_type: &str,
    produced_by: &str,
    depends_on: &[&str],
    record: Value,
) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: produced_by.to_string(),
        produced_at: 1_000,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record,
    }
}

/// **`LOOM-step`** / **`LOOM-host`** / **`LOOM-timeout`.** A whole dev loom
/// driven by a hand-held clock, with no sleeping, no timer, no HTTP: this
/// test is the host. A work item arrives and is claimed; the loom returns
/// the moment its lease ends, and nothing before that moment moves it. The
/// runner's result arrives, is held as a record of its own and becomes the
/// candidate, and the work item stays as it was: no condition reads
/// another record (decision 0019).
#[test]
fn looms_step_a_whole_dev_loom_is_driven_by_a_hand_held_clock() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = dev_engine()?;
    let state = |dev: &Dev, id: &str| {
        let held = dev.store().get(id)?;
        Some(held.record().state().to_string())
    };

    let item = json!({ "id": "wi-1", "state": "queued", "kind": "fix" });
    let arrived = dev.step(
        &[Arrival::handed(envelope(
            "wi-1",
            "work-item",
            "inbox",
            &[],
            item,
        ))],
        &[],
        T,
    )?;
    assert_eq!(arrived.outcomes, [Outcome::Accepted]);
    assert_eq!(state(&dev, "wi-1").as_deref(), Some("leased"));
    // One leased record: the loom returns the moment its lease ends.
    let lease_ends = T + lease_ms();
    assert_eq!(arrived.wake, Some(lease_ends));

    // Called early, and often, it moves nothing and returns the same.
    for now in [T + 2, T + 30_000, lease_ends - 1] {
        assert_eq!(dev.step(&[], &[], now)?.wake, Some(lease_ends), "at {now}");
        assert_eq!(state(&dev, "wi-1").as_deref(), Some("leased"), "at {now}");
    }

    let result = envelope(
        "wi-1::result",
        "work-result",
        "runner::host-7",
        &["wi-1"],
        json!({ "id": "wi-1", "green": true }),
    );
    let returned = dev.step(&[Arrival::sent(result, "returned")], &[], T + 40_000)?;
    assert_eq!(state(&dev, "wi-1::result").as_deref(), Some("candidate"));
    assert_eq!(state(&dev, "wi-1").as_deref(), Some("leased"));
    // The candidate is parked; the work item still waits on its lease.
    assert_eq!(returned.wake, Some(lease_ends));
    // The work item and its result: two records.
    assert_eq!(dev.store().len(), 2);
    Ok(())
}

/// **`LOOM-ladder`.** A step takes a queued work item to `leased`, with
/// nothing supplied but the definition and the time, and there it waits.
/// The move is an entry: the item has been `leased` since the step that took
/// it there.
#[test]
fn looms_ladder_a_step_takes_a_queued_work_item_to_leased() -> TestResult {
    let mut dev = dev_holding(record("queued", false))?;

    let mut states = Vec::new();
    for now in [1_000_000, 1_000_001, 1_000_002] {
        states.push(step(&mut dev, now)?.0);
    }

    assert_eq!(states, ["leased", "leased", "leased"]);
    assert_eq!(entered_at(&dev), Some(1_000_000));
    Ok(())
}

/// **`LOOM-timeout`.** A leased work item inside its lease does not move,
/// however many steps run: staying is not an error. The loom returns the moment the lease ends, and
/// once the item has been leased for the lease length it is queued again:
/// the lease running out is a timeout, and no one has to report it.
#[test]
fn looms_timeout_leased_item_is_queued_after_the_lease_length_and_not_before() -> TestResult {
    let mut dev = dev_holding(record("leased", false))?;

    for now in [0, 1, 500, lease_ms() - 1] {
        let (state, stepped) = step(&mut dev, now)?;
        assert_eq!(state, "leased", "at {now}");
        assert_eq!(stepped.wake, Some(lease_ms()), "at {now}");
        assert_eq!(entered_at(&dev), Some(0), "at {now}");
    }

    assert_eq!(step(&mut dev, lease_ms())?.0, "queued");
    assert_eq!(entered_at(&dev), Some(lease_ms()));
    Ok(())
}

/// **`LOOM-timeout`.** The lease is counted from each entry, not from the
/// first claim: a work item claimed, left unresolved and claimed again has a
/// whole lease the second time. From a queue at T: leased at T, queued a
/// lease after that, leased on the next step, and still leased one
/// millisecond short of a lease later.
#[test]
fn looms_timeout_a_lease_is_counted_from_each_entry() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = dev_holding(record("queued", false))?;
    let lost_at = T + lease_ms();
    let leased_again = lost_at + 1;

    let mut seen = Vec::new();
    for now in [
        T,
        lost_at - 1,
        lost_at,
        leased_again,
        leased_again + lease_ms() - 1,
        leased_again + lease_ms(),
    ] {
        seen.push(step(&mut dev, now)?.0);
    }

    assert_eq!(
        seen,
        ["leased", "leased", "queued", "leased", "leased", "queued"]
    );
    Ok(())
}

/// **`LOOM-timeout`.** No state has to have a timeout. A record parked in a
/// state with none does not move however many steps run or however long it
/// has been there, keeps the time it entered, and asks for no wake: a
/// work-result that is the `candidate`, a work item that is `done`, and one
/// that is `checking`, which has no way out.
#[test]
fn looms_timeout_record_parked_in_a_state_with_no_timeout_never_moves() -> TestResult {
    let parked = [
        record("candidate", false),
        record("done", false),
        record("checking", false),
    ];

    for item in parked {
        let state = item.state().to_string();
        let mut dev = dev_holding(item)?;

        // A thousand steps, a day apart, and one at the end of time.
        let days = (1..=1_000).map(|day| day * 86_400_000);
        for now in days.chain([u64::MAX]) {
            let (stands, stepped) = step(&mut dev, now)?;
            assert_eq!(stands, state, "at {now}");
            assert_eq!(stepped.wake, None, "{state} at {now}");
        }
        assert_eq!(entered_at(&dev), Some(0), "{state}");
    }
    Ok(())
}

/// **`LOOM-ladder`.** A returned work-result that is green becomes the
/// candidate, and there it stays.
#[test]
fn looms_ladder_returned_result_that_is_green_becomes_a_candidate() -> TestResult {
    let mut dev = dev_holding(record("returned", true))?;

    let (first, stepped) = step(&mut dev, 100)?;
    assert_eq!(first, "candidate");
    assert_eq!(stepped.wake, None);

    let (second, _) = step(&mut dev, lease_ms() + 1)?;
    assert_eq!(second, "candidate");
    Ok(())
}

/// **`LOOM-ladder`.** A returned work-result that is not green is
/// `refused`, with no error: its condition is a guard that has not passed,
/// and the way out under it is taken.
#[test]
fn looms_ladder_returned_result_that_is_not_green_is_refused() -> TestResult {
    let mut dev = dev_holding(record("returned", false))?;

    for now in [100, 200, lease_ms() + 1] {
        let (state, _) = step(&mut dev, now)?;
        assert_eq!(state, "refused", "at {now}");
    }
    assert_eq!(entered_at(&dev), Some(100));
    Ok(())
}

/// **`LOOM-ladder`.** A testing candidate with every check green is
/// admitted.
#[test]
fn looms_ladder_testing_candidate_with_green_checks_is_admitted() -> TestResult {
    let mut ci = ci_holding(testing_candidate(true))?;
    assert_eq!(step(&mut ci, 100)?.0, "admitted");
    Ok(())
}

/// **`LOOM-ladder`.** A testing candidate with a red check is rejected, and
/// is not put back in the queue: further steps leave it `rejected`.
#[test]
fn looms_ladder_testing_candidate_with_a_red_check_is_rejected() -> TestResult {
    let mut ci = ci_holding(testing_candidate(false))?;

    let (first, stepped) = step(&mut ci, 100)?;
    assert_eq!(first, "rejected");
    assert_eq!(stepped.wake, None);

    let (second, _) = step(&mut ci, 200)?;
    assert_eq!(second, "rejected");
    Ok(())
}
