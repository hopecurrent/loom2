//! **`LOOM-loop`.** The loop moves the records of the dev and ci looms by
//! their tables alone: nothing names a move.
//!
//! A pass is `engine::run_once` over `DEV_TABLE` or `CI_TABLE`, with no
//! upstream and an adapter that accepts every effect — or, where the lease
//! matters, the dev loom's own effects. A record is put in the
//! set in the state the test wants, as a later item will place a record that
//! is sent back; the passes do the rest.

use loom_core::{Envelope, Stateful, Transition, WalkResult};
use loom_server::domains::ci::{CI_TABLE, Candidate};
use loom_server::domains::dev::{DEV_TABLE, WorkItem};
use loom_server::effects::DevEffects;
use loom_server::engine::{
    Defined, EffectAdapter, EffectError, RecordSet, Upstream, UpstreamError, run_once,
};
use loom_server::failure::DefaultPolicy;

/// The time every lease in this file runs out after.
const FENCE: u64 = 1_000;

/// No upstream is polled here; this only names the type of an empty list.
struct NoUpstream;

impl<R: Send> Upstream<R> for NoUpstream {
    async fn poll(&self, _since: u64) -> Result<Vec<Envelope<R>>, UpstreamError> {
        Ok(Vec::new())
    }
}

/// An adapter that accepts every effect and counts them.
#[derive(Default)]
struct Accepts {
    applied: usize,
}

impl<R: Send + Sync> EffectAdapter<R, ()> for Accepts {
    async fn apply(
        &mut self,
        _effect: &str,
        _record_id: &str,
        _record: &mut R,
        _entering: &str,
        _params: &(),
        _now: u64,
    ) -> Result<(), EffectError> {
        self.applied += 1;
        Ok(())
    }

    async fn produce(
        &mut self,
        record_type: &str,
        record_id: &str,
        _record: &R,
        _params: &(),
        _now: u64,
    ) -> Result<String, EffectError> {
        Ok(format!("{record_id}::{record_type}"))
    }
}

/// A set holding `record` alone, under the ID `r1`.
fn holding<R>(record: R) -> RecordSet<R> {
    let mut records = RecordSet::new();
    records.ingest(Envelope {
        id: "r1".to_string(),
        envelope_type: "test".to_string(),
        schema_version: 1,
        produced_by: "test".to_string(),
        produced_at: 1,
        depends_on: Vec::new(),
        record,
    });
    records
}

/// Run one pass at `now` and return the state the record is left in, with
/// how many results the pass gave.
async fn pass<R: Stateful + Clone + Send + Sync>(
    table: &[Transition<R>],
    records: &mut RecordSet<R>,
    now: u64,
) -> (Option<String>, Vec<WalkResult>) {
    let upstreams: [NoUpstream; 0] = [];
    let results = run_once(
        &Defined::table(table),
        records,
        &upstreams,
        &mut Accepts::default(),
        &mut DefaultPolicy,
        &(),
        now,
    )
    .await;
    let state = records.get("r1").map(|record| record.state().to_string());
    (state, results)
}

/// A work item in `state`, with a lease that runs out after [`FENCE`]. The
/// lease is set here because stamping it is the `stamp_lease` effect's part,
/// and [`Accepts`] does not play it.
fn work_item(state: &str, red: &[&str], green: &[&str]) -> WorkItem {
    let mut item = WorkItem::new(
        "work-1",
        "fix",
        red.iter().map(|test| (*test).to_string()).collect(),
        vec!["src/".to_string()],
    );
    item.state = state.to_string();
    item.fence = FENCE;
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

/// **`LOOM-loop`** / **`LOOM-effects`.** Passes take a queued work item to
/// `running`, one transition a pass, with nothing supplied but the table,
/// the dev loom's effects and the time. No fence is set by hand: the claim
/// stamps the lease, so the item starts on the next pass instead of being
/// lost, and there it waits while the lease stands.
#[tokio::test]
async fn looms_loop_passes_take_a_queued_work_item_to_running() {
    const LEASE_MS: u64 = 60_000;
    let mut records = holding(WorkItem::new("work-1", "fix", Vec::new(), Vec::new()));
    let mut effects = DevEffects::new("dev-loom::loop-test", LEASE_MS);
    let upstreams: [NoUpstream; 0] = [];

    let mut states = Vec::new();
    for now in [1_000_000, 1_000_001, 1_000_002, 1_000_003] {
        run_once(
            &Defined::table(&DEV_TABLE),
            &mut records,
            &upstreams,
            &mut effects,
            &mut DefaultPolicy,
            &(),
            now,
        )
        .await;
        states.extend(records.get("r1").map(|item| item.state.clone()));
    }

    assert_eq!(states, ["leased", "running", "running", "running"]);
    assert_eq!(
        records.get("r1").map(|item| item.fence),
        Some(1_000_000 + LEASE_MS)
    );
}

/// **`LOOM-loop`.** A leased work item past its lease goes to `lost`, and on
/// the next pass back to `queued`: the lease running out is a guard, and no
/// one has to report it.
#[tokio::test]
async fn looms_loop_leased_item_past_its_lease_is_lost_then_queued() {
    let mut records = holding(work_item("leased", &[], &[]));

    let (first, _) = pass(&DEV_TABLE, &mut records, FENCE + 1).await;
    assert_eq!(first.as_deref(), Some("lost"));

    let (second, _) = pass(&DEV_TABLE, &mut records, FENCE + 2).await;
    assert_eq!(second.as_deref(), Some("queued"));
}

/// **`LOOM-loop`.** A running work item inside its lease does not move,
/// however many passes run, and a pass that moves nothing gives no result:
/// staying is not an error.
#[tokio::test]
async fn looms_loop_running_item_inside_its_lease_does_not_move() {
    let mut records = holding(work_item("running", &["login"], &["login"]));

    for now in [0, 1, 500, FENCE - 1, FENCE] {
        let (state, results) = pass(&DEV_TABLE, &mut records, now).await;

        assert_eq!(state.as_deref(), Some("running"), "at {now}");
        assert!(results.is_empty(), "at {now}: {results:?}");
    }
}

/// **`LOOM-loop`.** A returned work item with every red test green becomes a
/// candidate, and there it stays.
#[tokio::test]
async fn looms_loop_returned_item_with_every_red_test_green_becomes_a_candidate() {
    let mut records = holding(work_item(
        "returned",
        &["login", "signup"],
        &["signup", "login"],
    ));

    let (first, _) = pass(&DEV_TABLE, &mut records, 100).await;
    assert_eq!(first.as_deref(), Some("candidate"));

    let (second, results) = pass(&DEV_TABLE, &mut records, FENCE + 1).await;
    assert_eq!(second.as_deref(), Some("candidate"));
    assert!(results.is_empty(), "{results:?}");
}

/// **`LOOM-loop`.** A returned work item with a red test still red stays
/// `returned`, pass after pass, with no error: the finish gate is a guard
/// that has not passed.
#[tokio::test]
async fn looms_loop_returned_item_with_a_red_test_still_red_stays_returned() {
    let mut records = holding(work_item("returned", &["login", "signup"], &["login"]));

    for now in [100, 200, FENCE + 1] {
        let (state, results) = pass(&DEV_TABLE, &mut records, now).await;

        assert_eq!(state.as_deref(), Some("returned"), "at {now}");
        assert!(results.is_empty(), "at {now}: {results:?}");
    }
}

/// **`LOOM-loop`.** A testing candidate with every check green is admitted.
#[tokio::test]
async fn looms_loop_testing_candidate_with_green_checks_is_admitted() {
    let mut records = holding(testing_candidate(true));

    let (state, _) = pass(&CI_TABLE, &mut records, 100).await;

    assert_eq!(state.as_deref(), Some("admitted"));
}

/// **`LOOM-loop`.** A testing candidate with a red check is rejected, and is
/// not put back in the queue: further passes leave it `rejected`.
#[tokio::test]
async fn looms_loop_testing_candidate_with_a_red_check_is_rejected() {
    let mut records = holding(testing_candidate(false));

    let (first, _) = pass(&CI_TABLE, &mut records, 100).await;
    assert_eq!(first.as_deref(), Some("rejected"));

    let (second, results) = pass(&CI_TABLE, &mut records, 200).await;
    assert_eq!(second.as_deref(), Some("rejected"));
    assert!(results.is_empty(), "{results:?}");
}

/// **`LOOM-http-submit`.** A record handed to the loom is held once: a
/// second under the same ID is not taken and the first stays. The poll
/// cursor does not move for it, so it cannot make a poll skip what an
/// upstream produced before it.
#[test]
fn looms_http_submit_inserted_record_keeps_the_first_and_the_cursor() {
    let mut records = holding(testing_candidate(true));
    let cursor = records.cursor();

    assert!(records.insert("r2".to_string(), testing_candidate(true)));
    assert!(!records.insert("r2".to_string(), testing_candidate(false)));

    assert_eq!(records.len(), 2);
    assert_eq!(records.get("r2").map(|held| held.lint_ok), Some(true));
    assert_eq!(records.cursor(), cursor);
}

/// **`LOOM-loop`.** A pass may work on a copy of the record set. Taking the
/// copy back in keeps what the pass moved and how far it polled, and keeps a
/// record that arrived while the pass ran, which the copy never held.
#[tokio::test]
async fn looms_loop_absorb_takes_what_the_pass_moved_and_keeps_what_arrived_meanwhile() {
    let mut records = holding(testing_candidate(true));
    let mut copy = records.clone();

    let (moved, _) = pass(&CI_TABLE, &mut copy, 100).await;
    copy.ingest(Envelope {
        id: "polled".to_string(),
        envelope_type: "candidate".to_string(),
        schema_version: 1,
        produced_by: "dev".to_string(),
        produced_at: 700,
        depends_on: Vec::new(),
        record: Candidate::new("cand-polled"),
    });
    assert!(records.insert("arrived".to_string(), Candidate::new("cand-arrived")));
    records.absorb(copy);

    assert_eq!(moved.as_deref(), Some("admitted"));
    assert_eq!(
        records.get("r1").map(|held| held.state.as_str()),
        Some("admitted")
    );
    assert!(records.get("polled").is_some());
    assert!(records.get("arrived").is_some());
    assert_eq!(records.cursor(), 700);
}
