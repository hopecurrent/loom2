//! **`LOOM-step`.** The dev and ci looms, stepped by hand.
//!
//! Each test builds the loom from its definition, keeps its records in a
//! store in memory, and calls `Engine::step` at times the test chooses. No
//! test here sleeps, sets a timer, speaks HTTP or has an upstream: what
//! would be polled is handed in as an arrival, and the clock is a number.
//!
//! A record a test wants in a given state is held there from the time 0, as
//! a loom holds the records it starts with; the steps do the rest.
//!
//! **`LOOM-timeout`.** A timeout is one more way out (decision 0011): the
//! dev loom's lease is `after(lease)` on `leased`, and a state with no
//! timeout parks its records for as long as nothing arrives for them.

use std::error::Error;

use loom_core::{Envelope, Stateful};
use loom_engine::{Answer, Arrival, Engine, MemoryStore, Stepped};
use loom_server::construct::{Binding, Loom, LoomParts};
use loom_server::define::Definition;
use loom_server::domains::ci::{self, Candidate};
use loom_server::domains::dev::{self, LEASE, WorkItem};
use loom_server::effects::Lease;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

type Dev = Engine<Value, MemoryStore<Value>>;

/// How long the dev loom's lease lasts, in milliseconds: a record held from
/// the time 0 has been in its state that long at this time.
fn lease_ms() -> u64 {
    u64::try_from(LEASE.as_millis()).unwrap_or(u64::MAX)
}

/// The address of a ci loom, an upstream of the dev loom here.
const CI: &str = "http://ci.test";

/// The loom `definition` makes, built and checked. A posted `work-item` is
/// placed in `queued` and a posted `work-result` in `returned`, and the ci
/// loom's `admission` in `admitted`, when the definition names those entry
/// states: the dev loom's does.
fn loom<R: Serialize + 'static>(definition: Definition) -> Result<Loom<R>, String> {
    let mut parts: LoomParts<R> = definition.parts().map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = format!("{}::stepped-test", parts.manifest.name);
    parts.manifest.endpoint = "http://loom.test".to_string();
    let bindings = [
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "returned"),
        Binding::upstream(CI, "admission", "admitted"),
    ];
    parts.bindings = bindings
        .into_iter()
        .filter(|binding| parts.entries.contains(&binding.state))
        .collect();
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// The dev loom with nothing held.
fn dev_engine() -> Result<Dev, String> {
    Ok(Engine::new(
        loom(dev::definition(LEASE))?,
        MemoryStore::new(),
    ))
}

/// The dev loom holding `record` alone, under the ID `r1`, in a state it
/// entered at the time 0.
fn dev_holding(record: Value) -> Result<Dev, String> {
    let mut store = MemoryStore::new();
    store.insert("r1", record, 0);
    Ok(Engine::new(loom(dev::definition(LEASE))?, store))
}

/// The ci loom holding `candidate` alone, under the ID `r1`.
fn ci_holding(candidate: Candidate) -> Result<Engine<Candidate, MemoryStore<Candidate>>, String> {
    let mut store = MemoryStore::new();
    store.insert("r1", candidate, 0);
    Ok(Engine::new(loom(ci::definition())?, store))
}

/// Step with nothing arriving at `now`, and return the state `r1` is left
/// in with what the step answered.
fn step<R>(
    engine: &mut Engine<R, MemoryStore<R>>,
    now: u64,
) -> Result<(String, Stepped), Box<dyn Error>>
where
    R: Stateful + Clone + Serialize + DeserializeOwned,
{
    let stepped = engine.step(&[], now)?;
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
/// the ones a work-result adds.
fn record(state: &str, red: &[&str], green: &[&str]) -> Value {
    json!({
        "id": "work-1",
        "state": state,
        "kind": "fix",
        "red_tests": red,
        "allowed_paths": ["src/"],
        "green_tests": green,
        "changed_files": ["src/login.rs"],
    })
}

/// A candidate in `testing` whose lint check is `lint_ok`.
fn testing_candidate(lint_ok: bool) -> Candidate {
    let mut candidate = Candidate::new("cand-1");
    candidate.state = "testing".to_string();
    candidate.merge_ok = true;
    candidate.type_ok = true;
    candidate.lint_ok = lint_ok;
    candidate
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

/// **`LOOM-step`** / **`LOOM-host`** / **`LOOM-timeout`** / **`LOOM-input`.**
/// A whole dev loom driven by a hand-held clock, with no sleeping, no timer,
/// no HTTP and no upstream: this test is the host. A work item arrives and
/// is claimed; the loom answers the moment its lease ends, and nothing
/// before that moment moves it. The runner's result arrives, is held as a
/// record of its own and becomes the candidate, and the work item it names
/// is answered. The ci loom's admission arrives, is held, and the work item
/// is done; a loom whose every record is parked asks for no wake.
#[test]
fn looms_step_a_whole_dev_loom_is_driven_by_a_hand_held_clock() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = dev_engine()?;
    let state = |dev: &Dev, id: &str| {
        let held = dev.store().get(id)?;
        Some(held.record().state().to_string())
    };

    let item = serde_json::to_value(WorkItem::new("wi-1", "fix", vec!["login".into()], vec![]))?;
    let arrived = dev.step(
        &[Arrival::handed(envelope(
            "wi-1",
            "work-item",
            "inbox",
            &[],
            item,
        ))],
        T,
    )?;
    assert_eq!(arrived.answers, [Answer::Accepted]);
    assert_eq!(state(&dev, "wi-1").as_deref(), Some("leased"));
    assert_eq!(arrived.produced.len(), 1);
    assert_eq!(arrived.produced[0].id, "wi-1::lease");
    let lease: Lease = serde_json::from_value(arrived.produced[0].record.clone())?;
    assert_eq!(lease.lease_expiry, T + lease_ms());
    // One leased record: the loom answers the moment its lease ends.
    let lease_ends = T + lease_ms();
    assert_eq!(arrived.wake, Some(lease_ends));

    // Called early, and often, it moves nothing and answers the same.
    for now in [T + 2, T + 30_000, lease_ends - 1] {
        assert_eq!(dev.step(&[], now)?.wake, Some(lease_ends), "at {now}");
        assert_eq!(state(&dev, "wi-1").as_deref(), Some("leased"), "at {now}");
    }

    let result = envelope(
        "wi-1::result",
        "work-result",
        "runner::host-7",
        &["wi-1::lease"],
        json!({
            "id": "wi-1",
            "red_tests": ["login"],
            "allowed_paths": [],
            "green_tests": ["login"],
            "changed_files": [],
        }),
    );
    let returned = dev.step(&[Arrival::handed(result)], T + 40_000)?;
    assert_eq!(state(&dev, "wi-1::result").as_deref(), Some("candidate"));
    assert_eq!(state(&dev, "wi-1").as_deref(), Some("answered"));
    assert_eq!(returned.produced.len(), 1);
    assert_eq!(returned.produced[0].id, "wi-1::result::candidate");
    // Both are parked: no timeout, so no wake.
    assert_eq!(returned.wake, None);
    assert_eq!(dev.step(&[], lease_ends)?.wake, None);
    assert_eq!(state(&dev, "wi-1").as_deref(), Some("answered"));

    let admission = envelope(
        "wi-1::result::candidate::admission",
        "admission",
        "ci::somewhere",
        &["wi-1::result::candidate"],
        json!({}),
    );
    let admitted = dev.step(&[Arrival::polled(admission, CI)], T + 50_000)?;
    assert_eq!(admitted.answers, [Answer::Accepted]);
    assert_eq!(state(&dev, "wi-1").as_deref(), Some("done"));
    assert_eq!(
        state(&dev, "wi-1::result::candidate::admission").as_deref(),
        Some("admitted")
    );
    assert_eq!(admitted.wake, None);
    // The work item, its result and the admission: three records.
    assert_eq!(dev.store().len(), 3);
    Ok(())
}

/// **`LOOM-ladder`.** A step takes a queued work item to `leased`, with
/// nothing supplied but the definition and the time, and there it waits.
/// The move is an entry: the item has been `leased` since the step that took
/// it there.
#[test]
fn looms_ladder_a_step_takes_a_queued_work_item_to_leased() -> TestResult {
    let mut dev = dev_holding(record("queued", &[], &[]))?;

    let mut states = Vec::new();
    for now in [1_000_000, 1_000_001, 1_000_002] {
        states.push(step(&mut dev, now)?.0);
    }

    assert_eq!(states, ["leased", "leased", "leased"]);
    assert_eq!(entered_at(&dev), Some(1_000_000));
    Ok(())
}

/// **`LOOM-timeout`.** A leased work item inside its lease does not move,
/// however many steps run, and a step that moves nothing produces nothing:
/// staying is not an error. The loom answers the moment the lease ends, and
/// once the item has been leased for the lease length it is queued again:
/// the lease running out is a timeout, and no one has to report it.
#[test]
fn looms_timeout_leased_item_is_queued_after_the_lease_length_and_not_before() -> TestResult {
    let mut dev = dev_holding(record("leased", &["login"], &[]))?;

    for now in [0, 1, 500, lease_ms() - 1] {
        let (state, stepped) = step(&mut dev, now)?;
        assert_eq!(state, "leased", "at {now}");
        assert!(stepped.produced.is_empty(), "at {now}");
        assert_eq!(stepped.wake, Some(lease_ms()), "at {now}");
        assert_eq!(entered_at(&dev), Some(0), "at {now}");
    }

    assert_eq!(step(&mut dev, lease_ms())?.0, "queued");
    assert_eq!(entered_at(&dev), Some(lease_ms()));
    Ok(())
}

/// **`LOOM-timeout`.** The lease is counted from each entry, not from the
/// first claim: a work item claimed, left unanswered and claimed again has a
/// whole lease the second time. From a queue at T: leased at T, queued a
/// lease after that, leased on the next step, and still leased one
/// millisecond short of a lease later.
#[test]
fn looms_timeout_a_lease_is_counted_from_each_entry() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = dev_holding(record("queued", &[], &[]))?;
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

/// **`LOOM-timeout`** / **`LOOM-input`.** No state has to have a timeout. A
/// record parked in a state with none does not move however many steps run
/// or however long it has been there, keeps the time it entered, and asks
/// for no wake: a work-result that is the `candidate`, a work item that is
/// `done`, and one that is `answered`, which has ways out that listen for a
/// record and are open at no time.
#[test]
fn looms_timeout_record_parked_in_a_state_with_no_timeout_never_moves() -> TestResult {
    let parked = [
        record("candidate", &[], &[]),
        record("done", &[], &[]),
        record("answered", &["login"], &[]),
    ];

    for item in parked {
        let state = item.state().to_string();
        let mut dev = dev_holding(item)?;

        // A thousand steps, a day apart, and one at the end of time.
        let days = (1..=1_000).map(|day| day * 86_400_000);
        for now in days.chain([u64::MAX]) {
            let (stands, stepped) = step(&mut dev, now)?;
            assert_eq!(stands, state, "at {now}");
            assert!(stepped.produced.is_empty(), "{state} at {now}");
            assert_eq!(stepped.wake, None, "{state} at {now}");
        }
        assert_eq!(entered_at(&dev), Some(0), "{state}");
    }
    Ok(())
}

/// **`LOOM-ladder`.** A returned work-result with every red test green
/// becomes the candidate, and there it stays.
#[test]
fn looms_ladder_returned_result_with_every_red_test_green_becomes_a_candidate() -> TestResult {
    let mut dev = dev_holding(record(
        "returned",
        &["login", "signup"],
        &["signup", "login"],
    ))?;

    let (first, stepped) = step(&mut dev, 100)?;
    assert_eq!(first, "candidate");
    assert_eq!(stepped.produced.len(), 1);
    assert_eq!(stepped.produced[0].envelope_type, "candidate");

    let (second, stepped) = step(&mut dev, lease_ms() + 1)?;
    assert_eq!(second, "candidate");
    assert!(stepped.produced.is_empty());
    Ok(())
}

/// **`LOOM-ladder`.** A returned work-result with a red test still red is
/// `refused`, with no error and nothing produced: the finish gate is a guard
/// that has not passed, and the way out under it is taken.
#[test]
fn looms_ladder_returned_result_with_a_red_test_still_red_is_refused() -> TestResult {
    let mut dev = dev_holding(record("returned", &["login", "signup"], &["login"]))?;

    for now in [100, 200, lease_ms() + 1] {
        let (state, stepped) = step(&mut dev, now)?;
        assert_eq!(state, "refused", "at {now}");
        assert!(stepped.produced.is_empty(), "at {now}");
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
    // With no payload of its own, a rejection carries the candidate.
    assert_eq!(stepped.produced.len(), 1);
    assert_eq!(stepped.produced[0].envelope_type, "rejection");

    let (second, stepped) = step(&mut ci, 200)?;
    assert_eq!(second, "rejected");
    assert!(stepped.produced.is_empty());
    Ok(())
}
