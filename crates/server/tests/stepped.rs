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
//! dev loom's lease is `after(lease)` on `leased` and on `running`, and a
//! state with no timeout parks its records for as long as nothing arrives
//! for them.

use std::error::Error;

use loom_core::{Envelope, Stateful};
use loom_engine::{Answer, Arrival, Engine, MemoryStore, Stepped};
use loom_server::construct::{Loom, LoomParts};
use loom_server::define::Definition;
use loom_server::domains::ci::{self, Candidate};
use loom_server::domains::dev::{self, LEASE, WorkItem};
use loom_server::effects::{Lease, dev_payloads};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// How long the dev loom's lease lasts, in milliseconds: a record held from
/// the time 0 has been in its state that long at this time.
fn lease_ms() -> u64 {
    u64::try_from(LEASE.as_millis()).unwrap_or(u64::MAX)
}

/// The loom `definition` makes, built and checked.
fn loom<R: Serialize + 'static>(definition: Definition) -> Result<Loom<R>, String> {
    let mut parts: LoomParts<R> = definition.parts().map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = format!("{}::stepped-test", parts.manifest.name);
    parts.manifest.endpoint = "http://loom.test".to_string();
    Loom::new(parts).map_err(|errors| format!("{errors:?}"))
}

/// The dev loom with nothing held.
fn dev_engine() -> Result<Engine<WorkItem, MemoryStore<WorkItem>>, String> {
    let mut parts: LoomParts<WorkItem> = dev::definition(LEASE)
        .parts()
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.id = "dev::stepped-test".to_string();
    parts.manifest.endpoint = "http://dev.test".to_string();
    parts.payloads = dev_payloads(LEASE);
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    Ok(Engine::new(loom, MemoryStore::new()))
}

/// The dev loom holding `item` alone, under the ID `r1`, in a state it
/// entered at the time 0.
fn dev_holding(item: WorkItem) -> Result<Engine<WorkItem, MemoryStore<WorkItem>>, String> {
    let mut store = MemoryStore::new();
    store.insert("r1", item, 0);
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

/// A work item in `state`.
fn work_item(state: &str, red: &[&str], green: &[&str]) -> WorkItem {
    let mut item = WorkItem::new(
        "work-1",
        "fix",
        red.iter().map(|test| (*test).to_string()).collect(),
        vec!["src/".to_string()],
    );
    item.state = state.to_string();
    item.green_tests = green.iter().map(|test| (*test).to_string()).collect();
    item.changed_files = vec!["src/login.rs".to_string()];
    item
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

/// **`LOOM-step`** / **`LOOM-host`** / **`LOOM-timeout`.** A whole dev loom
/// driven by a hand-held clock, with no sleeping, no timer, no HTTP and no
/// upstream: this test is the host. A work item arrives and is claimed; the
/// loom says to wake at once, and the next step starts the work. With the
/// item running, the loom answers the moment its lease ends, and nothing
/// before that moment moves it. The runner's result arrives and the item
/// becomes a candidate; the ci loom's admission arrives and the item is
/// done, and a loom whose every record is parked asks for no wake.
#[test]
fn looms_step_a_whole_dev_loom_is_driven_by_a_hand_held_clock() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = dev_engine()?;
    let state = |dev: &Engine<WorkItem, MemoryStore<WorkItem>>| {
        dev.store()
            .get("wi-1")
            .map(|held| held.record().state.clone())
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
    assert_eq!(state(&dev).as_deref(), Some("leased"));
    assert_eq!(arrived.produced.len(), 1);
    assert_eq!(arrived.produced[0].id, "wi-1::lease");
    let lease: Lease = serde_json::from_value(arrived.produced[0].record.clone())?;
    assert_eq!(lease.lease_expiry, T + lease_ms());
    // A way out of `leased` is open already: wake at once.
    assert_eq!(arrived.wake, Some(T));

    let started = dev.step(&[], T + 1)?;
    assert_eq!(state(&dev).as_deref(), Some("running"));
    assert!(started.produced.is_empty());
    // One running record: the loom answers the moment its lease ends.
    let lease_ends = T + 1 + lease_ms();
    assert_eq!(started.wake, Some(lease_ends));

    // Called early, and often, it moves nothing and answers the same.
    for now in [T + 2, T + 30_000, lease_ends - 1] {
        assert_eq!(dev.step(&[], now)?.wake, Some(lease_ends), "at {now}");
        assert_eq!(state(&dev).as_deref(), Some("running"), "at {now}");
    }

    let result = envelope(
        "wi-1::result",
        "work-result",
        "runner::host-7",
        &["wi-1"],
        json!({ "green_tests": ["login"] }),
    );
    let returned = dev.step(&[Arrival::handed(result)], T + 40_000)?;
    assert_eq!(state(&dev).as_deref(), Some("candidate"));
    assert_eq!(returned.produced.len(), 1);
    assert_eq!(returned.produced[0].id, "wi-1::candidate");
    // A candidate is parked: no timeout, so no wake.
    assert_eq!(returned.wake, None);
    assert_eq!(dev.step(&[], lease_ends)?.wake, None);
    assert_eq!(state(&dev).as_deref(), Some("candidate"));

    let admission = envelope(
        "wi-1::candidate::admission",
        "admission",
        "ci::somewhere",
        &["wi-1::candidate"],
        json!({}),
    );
    let admitted = dev.step(&[Arrival::polled(admission, "ci")], T + 50_000)?;
    assert_eq!(admitted.answers, [Answer::Accepted]);
    assert_eq!(state(&dev).as_deref(), Some("done"));
    assert_eq!(admitted.wake, None);
    assert_eq!(dev.store().len(), 1);
    Ok(())
}

/// **`LOOM-ladder`.** Steps take a queued work item to `running`, one
/// transition a step, with nothing supplied but the definition and the
/// time. A leased item whose lease stands starts on the next step instead of
/// being lost, and in `running` it waits. Each move is an entry: the item
/// has been `running` since the step that took it there.
#[test]
fn looms_ladder_steps_take_a_queued_work_item_to_running() -> TestResult {
    let mut dev = dev_holding(WorkItem::new("work-1", "fix", Vec::new(), Vec::new()))?;

    let mut states = Vec::new();
    for now in [1_000_000, 1_000_001, 1_000_002, 1_000_003] {
        states.push(step(&mut dev, now)?.0);
    }

    assert_eq!(states, ["leased", "running", "running", "running"]);
    assert_eq!(entered_at(&dev), Some(1_000_001));
    Ok(())
}

/// **`LOOM-timeout`.** A work item that has been `leased` for the lease
/// length goes to `lost`, and on the next step back to `queued`: the lease
/// running out is a timeout, and no one has to report it. Not a millisecond
/// before: a step that comes sooner starts the item instead.
#[test]
fn looms_timeout_leased_item_is_lost_after_the_lease_length_and_not_before() -> TestResult {
    let mut early = dev_holding(work_item("leased", &[], &[]))?;
    assert_eq!(step(&mut early, lease_ms() - 1)?.0, "running");

    let mut dev = dev_holding(work_item("leased", &[], &[]))?;
    assert_eq!(step(&mut dev, lease_ms())?.0, "lost");
    assert_eq!(entered_at(&dev), Some(lease_ms()));
    assert_eq!(step(&mut dev, lease_ms() + 1)?.0, "queued");
    Ok(())
}

/// **`LOOM-timeout`.** A running work item inside its lease does not move,
/// however many steps run, and a step that moves nothing produces nothing:
/// staying is not an error. The loom answers the moment the lease ends, and
/// once the item has run for the lease length it is lost.
#[test]
fn looms_timeout_running_item_is_lost_after_the_lease_length_and_not_before() -> TestResult {
    let mut dev = dev_holding(work_item("running", &["login"], &["login"]))?;

    for now in [0, 1, 500, lease_ms() - 1] {
        let (state, stepped) = step(&mut dev, now)?;
        assert_eq!(state, "running", "at {now}");
        assert!(stepped.produced.is_empty(), "at {now}");
        assert_eq!(stepped.wake, Some(lease_ms()), "at {now}");
        assert_eq!(entered_at(&dev), Some(0), "at {now}");
    }

    assert_eq!(step(&mut dev, lease_ms())?.0, "lost");
    assert_eq!(entered_at(&dev), Some(lease_ms()));
    Ok(())
}

/// **`LOOM-timeout`.** The lease is counted from each entry, not from the
/// first claim: a work item claimed, started, lost and claimed again has a
/// whole lease the second time. From a queue at T: leased at T, running at
/// T+1, lost a lease after that, queued, leased, running, and still running
/// one millisecond short of a lease later.
#[test]
fn looms_timeout_a_lease_is_counted_from_each_entry() -> TestResult {
    const T: u64 = 1_700_000_000_000;
    let mut dev = dev_holding(WorkItem::new("work-1", "fix", Vec::new(), Vec::new()))?;
    let lost_at = T + 1 + lease_ms();
    let running_again = lost_at + 3;

    let mut seen = Vec::new();
    for now in [
        T,
        T + 1,
        lost_at - 1,
        lost_at,
        lost_at + 1,
        lost_at + 2,
        running_again,
        running_again + lease_ms() - 1,
        running_again + lease_ms(),
    ] {
        seen.push(step(&mut dev, now)?.0);
    }

    assert_eq!(
        seen,
        [
            "leased", "running", "running", "lost", "queued", "leased", "running", "running",
            "lost"
        ]
    );
    Ok(())
}

/// **`LOOM-timeout`.** No state has to have a timeout. A record parked in a
/// state with none does not move however many steps run or however long it
/// has been there, keeps the time it entered, and asks for no wake: a work
/// item that is a `candidate`, one that is `done`, and a returned one whose
/// tests are still red, which has a way out that is not a timeout and is not
/// open.
#[test]
fn looms_timeout_record_parked_in_a_state_with_no_timeout_never_moves() -> TestResult {
    let parked = [
        work_item("candidate", &[], &[]),
        work_item("done", &[], &[]),
        work_item("returned", &["login"], &[]),
    ];

    for item in parked {
        let state = item.state.clone();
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

/// **`LOOM-ladder`.** A returned work item with every red test green becomes
/// a candidate, and there it stays.
#[test]
fn looms_ladder_returned_item_with_every_red_test_green_becomes_a_candidate() -> TestResult {
    let mut dev = dev_holding(work_item(
        "returned",
        &["login", "signup"],
        &["signup", "login"],
    ))?;

    assert_eq!(step(&mut dev, 100)?.0, "candidate");

    let (second, stepped) = step(&mut dev, lease_ms() + 1)?;
    assert_eq!(second, "candidate");
    assert!(stepped.produced.is_empty());
    Ok(())
}

/// **`LOOM-ladder`.** A returned work item with a red test still red stays
/// `returned`, step after step, with no error: the finish gate is a guard
/// that has not passed.
#[test]
fn looms_ladder_returned_item_with_a_red_test_still_red_stays_returned() -> TestResult {
    let mut dev = dev_holding(work_item("returned", &["login", "signup"], &["login"]))?;

    for now in [100, 200, lease_ms() + 1] {
        let (state, stepped) = step(&mut dev, now)?;
        assert_eq!(state, "returned", "at {now}");
        assert!(stepped.produced.is_empty(), "at {now}");
    }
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
