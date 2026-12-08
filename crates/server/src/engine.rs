//! The main loop — one pass: poll upstreams, ingest, decide, walk, apply effects.
//!
//! `LOOM-loop`: one pass MUST poll upstreams, build the view, call `decide()`,
//! and for each event call `walk()` and apply effects. `LOOM-effects`: the
//! effects of a winning row MUST be applied in declaration order, through the
//! adapter. A transition is committed only when every effect succeeded.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;

use loom_core::{Envelope, Event, Stateful, Transition, WalkResult, walk};

use crate::failure::{Action, FailureKind, FailurePolicy};

/// The view `decide()` reads: every record this loom holds, plus the cursor
/// saying how far upstream has been polled.
///
/// Keyed by envelope ID, so a record's own type needs no ID accessor.
#[derive(Debug, Clone)]
pub struct RecordSet<R> {
    /// Records by envelope ID.
    entries: HashMap<String, R>,
    /// Highest `producedAt` ingested so far — the upstream poll cursor.
    cursor: u64,
}

impl<R> Default for RecordSet<R> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            cursor: 0,
        }
    }
}

impl<R> RecordSet<R> {
    /// An empty record set, with the poll cursor at the epoch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ingest one envelope.
    ///
    /// Duplicate IDs are idempotent: the first record wins, and the later
    /// envelope is ignored. The cursor advances to `produced_at`.
    pub fn ingest(&mut self, envelope: Envelope<R>) {
        self.cursor = self.cursor.max(envelope.produced_at);
        self.entries.entry(envelope.id).or_insert(envelope.record);
    }

    /// The highest `producedAt` ingested so far. Poll upstreams from here.
    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// Borrow one record by ID, as an event names it.
    pub fn get(&self, id: &str) -> Option<&R> {
        self.entries.get(id)
    }

    /// Borrow one record by ID, mutably, so the loop can commit a transition.
    pub fn get_mut(&mut self, id: &str) -> Option<&mut R> {
        self.entries.get_mut(id)
    }

    /// Every record, with its ID, in unspecified order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &R)> {
        self.entries
            .iter()
            .map(|(id, record)| (id.as_str(), record))
    }

    /// How many records are held.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no record is held.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The reason an upstream could not be polled.
///
/// Both variants are `FailureKind::Upstream`: the cursor has not moved, so the
/// next pass asks again from the same point.
#[derive(Debug)]
pub enum UpstreamError {
    /// The upstream could not be reached.
    Unreachable {
        /// The upstream's endpoint, as the manifest names it.
        endpoint: String,
        /// Why the connection did not answer.
        cause: String,
    },
    /// The upstream did not answer in time.
    Timeout {
        /// The upstream's endpoint, as the manifest names it.
        endpoint: String,
    },
}

impl UpstreamError {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Upstream
    }
}

impl fmt::Display for UpstreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { endpoint, cause } => {
                write!(f, "upstream {endpoint} unreachable: {cause}")
            }
            Self::Timeout { endpoint } => write!(f, "upstream {endpoint} timed out"),
        }
    }
}

impl std::error::Error for UpstreamError {}

/// An upstream loom this loom polls for envelopes.
///
/// Discovery is by manifest (`LOOM-weave-no-orchestrator`); this trait is only
/// the poll edge.
pub trait Upstream<R> {
    /// Envelopes produced strictly after `since`, and of a type this loom
    /// consumes (`LOOM-envelope-poll`). An upstream that could not be asked
    /// answers with an [`UpstreamError`].
    fn poll(
        &self,
        since: u64,
    ) -> impl Future<Output = Result<Vec<Envelope<R>>, UpstreamError>> + Send;
}

/// The reason an effect could not be applied.
///
/// `FailureKind::Local`: the effect did not happen, so the record must not be
/// committed as though it had.
#[derive(Debug)]
pub enum EffectError {
    /// The adapter refused or failed the effect.
    Failed {
        /// The effect's name, as the transition row declares it.
        effect: String,
        /// The record the effect was to be applied to.
        record: String,
        /// Why it failed.
        cause: String,
    },
}

impl EffectError {
    /// The kind this failure reaches.
    #[must_use]
    pub fn kind(&self) -> FailureKind {
        FailureKind::Local
    }
}

impl fmt::Display for EffectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed {
                effect,
                record,
                cause,
            } => write!(f, "effect {effect:?} failed on record {record:?}: {cause}"),
        }
    }
}

impl std::error::Error for EffectError {}

/// The IO boundary: applies one named effect from a transition row.
pub trait EffectAdapter<P> {
    /// Apply `effect` to record `record_id`, with the event's params.
    ///
    /// The loop calls this once per effect, in the order the winning row
    /// declares them (`LOOM-effects`). An effect that did not happen answers
    /// with an [`EffectError`].
    fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        params: &P,
    ) -> impl Future<Output = Result<(), EffectError>> + Send;
}

/// Whether a pass carries on after a failure answered with `action`.
///
/// The match has no wildcard: a fifth action fails to compile here until the
/// loop is taught what it means.
const fn carries_on(action: Action) -> bool {
    match action {
        Action::Retry => true,
        Action::AbortPass | Action::Exit | Action::Answer => false,
    }
}

/// Run one pass of the main loop.
///
/// In order: poll every upstream from the record set's cursor and ingest what
/// arrives, ingesting nothing from an upstream whose poll fails; build the view; call `decide_fn(view, now)`; then for each event,
/// call `walk()` on the named record and, when the transition is allowed,
/// apply the row's effects in declaration order and then set the record's
/// state.
///
/// The state is set only when every effect returned `Ok`. A failed effect
/// leaves the record where it was and yields an `Error` naming the effect.
/// Effects of that row already applied stay applied.
///
/// **`LOOM-failure-kinds`.** Each failure the pass meets — an upstream that
/// could not be polled, an effect that did not happen — goes to `policy` with
/// its kind and message, and the pass does what the answer says:
///
/// - [`Action::Retry`]: the pass carries on. Nothing was ingested or
///   committed for the step that failed, so the next pass takes it again.
/// - any other action: the pass stops here. A pass stopped at an upstream
///   decides nothing and yields no result; a pass stopped at an effect does
///   not walk the events after it.
///
/// `run_once` returns only walk results, so it cannot itself stop the process
/// or answer a caller: [`Action::Exit`] and [`Action::Answer`] stop the pass,
/// and what follows is the caller's.
///
/// Every event walked yields exactly one [`WalkResult`], in event order. An
/// event naming a record this loom does not hold yields an `Error`, since
/// [`WalkResult`] has no other channel for that.
pub async fn run_once<R, P, D, U, A, F>(
    table: &[Transition<R, P>],
    records: &mut RecordSet<R>,
    upstreams: &[U],
    decide_fn: D,
    adapter: &mut A,
    policy: &mut F,
    now: u64,
) -> Vec<WalkResult>
where
    R: Stateful + Clone,
    D: Fn(&RecordSet<R>, u64) -> Vec<Event<P>>,
    U: Upstream<R>,
    A: EffectAdapter<P>,
    F: FailurePolicy,
{
    // Poll upstreams. Ingestion is idempotent by ID, so a re-poll is harmless.
    // An upstream that fails gives nothing, and the cursor stays where it was;
    // the policy says whether the pass carries on without it.
    for upstream in upstreams {
        match upstream.poll(records.cursor()).await {
            Ok(envelopes) => {
                for envelope in envelopes {
                    records.ingest(envelope);
                }
            }
            Err(error) => {
                if !carries_on(policy.on(error.kind(), &error.to_string())) {
                    return Vec::new();
                }
            }
        }
    }

    // Build the view and decide.
    let events = decide_fn(records, now);

    // Walk each event; apply effects in declaration order.
    let mut results = Vec::with_capacity(events.len());
    for event in events {
        let Event {
            record_id,
            kind,
            params,
        } = event;

        let Some(record) = records.get(&record_id) else {
            results.push(WalkResult::Error {
                reason: format!("no record {record_id:?} to act on"),
            });
            continue;
        };

        match walk(table, record, &kind, &params, now) {
            WalkResult::Allowed { new_state, effects } => {
                // Effects first. The transition is committed only when every
                // one of them happened.
                let mut failed = None;
                for effect in &effects {
                    if let Err(error) = adapter.apply(effect, &record_id, &params).await {
                        failed = Some(error);
                        break;
                    }
                }
                let Some(error) = failed else {
                    if let Some(stored) = records.get_mut(&record_id) {
                        stored.set_state(new_state.clone());
                    }
                    results.push(WalkResult::Allowed { new_state, effects });
                    continue;
                };

                // Not committed. The policy says whether the pass carries on.
                let reason = error.to_string();
                let action = policy.on(error.kind(), &reason);
                results.push(WalkResult::Error { reason });
                if !carries_on(action) {
                    return results;
                }
            }
            error => results.push(error),
        }
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::failure::DefaultPolicy;

    const fn always_pass(_r: &WorkItem, _p: &(), _now: u64) -> Option<String> {
        None
    }

    /// A record that carries a state, as every loom record does.
    #[derive(Debug, Clone)]
    struct WorkItem {
        state: String,
    }

    impl Stateful for WorkItem {
        fn state(&self) -> &str {
            &self.state
        }

        fn set_state(&mut self, new_state: String) {
            self.state = new_state;
        }
    }

    /// An upstream holding a fixed batch of envelopes.
    struct FakeUpstream {
        envelopes: Vec<Envelope<WorkItem>>,
        /// When set, every poll fails.
        down: bool,
    }

    impl FakeUpstream {
        fn holding(envelopes: Vec<Envelope<WorkItem>>) -> Self {
            Self {
                envelopes,
                down: false,
            }
        }
    }

    impl Upstream<WorkItem> for FakeUpstream {
        async fn poll(&self, since: u64) -> Result<Vec<Envelope<WorkItem>>, UpstreamError> {
            if self.down {
                return Err(UpstreamError::Timeout {
                    endpoint: "http://upstream.test".to_string(),
                });
            }
            Ok(self
                .envelopes
                .iter()
                .filter(|env| env.produced_at > since)
                .cloned()
                .collect())
        }
    }

    /// An adapter that records what it was asked to apply.
    #[derive(Debug, Default)]
    struct Recorder {
        applied: Vec<(String, String)>,
    }

    impl EffectAdapter<()> for Recorder {
        async fn apply(
            &mut self,
            effect: &str,
            record_id: &str,
            _params: &(),
        ) -> Result<(), EffectError> {
            self.applied
                .push((effect.to_string(), record_id.to_string()));
            Ok(())
        }
    }

    /// An adapter that fails one named effect and records the rest.
    #[derive(Debug)]
    struct FailsOn {
        effect: &'static str,
        applied: Vec<(String, String)>,
    }

    impl FailsOn {
        fn new(effect: &'static str) -> Self {
            Self {
                effect,
                applied: Vec::new(),
            }
        }
    }

    impl EffectAdapter<()> for FailsOn {
        async fn apply(
            &mut self,
            effect: &str,
            record_id: &str,
            _params: &(),
        ) -> Result<(), EffectError> {
            if effect == self.effect {
                return Err(EffectError::Failed {
                    effect: effect.to_string(),
                    record: record_id.to_string(),
                    cause: "adapter refused".to_string(),
                });
            }
            self.applied
                .push((effect.to_string(), record_id.to_string()));
            Ok(())
        }
    }

    /// A policy double: records every failure it is asked about, and answers
    /// one action for upstream failures and one for local ones.
    #[derive(Debug)]
    struct Asked {
        upstream: Action,
        local: Action,
        failures: Vec<(FailureKind, String)>,
    }

    impl Asked {
        fn answering(upstream: Action, local: Action) -> Self {
            Self {
                upstream,
                local,
                failures: Vec::new(),
            }
        }

        fn kinds(&self) -> Vec<FailureKind> {
            self.failures.iter().map(|(kind, _)| *kind).collect()
        }
    }

    impl FailurePolicy for Asked {
        fn on(&mut self, kind: FailureKind, message: &str) -> Action {
            self.failures.push((kind, message.to_string()));
            if kind == FailureKind::Upstream {
                self.upstream
            } else {
                self.local
            }
        }
    }

    fn down_upstream() -> FakeUpstream {
        FakeUpstream {
            envelopes: Vec::new(),
            down: true,
        }
    }

    fn three_effect_table() -> Vec<Transition<WorkItem>> {
        vec![Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &["stamp_fence", "notify_worker", "emit_envelope"],
            trigger: None,
        }]
    }

    fn claim(record_id: &str) -> Event<()> {
        Event {
            record_id: record_id.to_string(),
            kind: "claim".to_string(),
            params: (),
        }
    }

    fn envelope(id: &str, produced_at: u64, state: &str) -> Envelope<WorkItem> {
        Envelope {
            id: id.to_string(),
            envelope_type: "work-item".to_string(),
            schema_version: 1,
            produced_by: "inbox".to_string(),
            produced_at,
            depends_on: Vec::new(),
            record: WorkItem {
                state: state.to_string(),
            },
        }
    }

    fn claim_table() -> Vec<Transition<WorkItem>> {
        vec![Transition {
            from: "queued",
            event: "claim",
            guard: Some(Box::new(always_pass)),
            to: Some("leased"),
            effects: &["stamp_fence"],
            trigger: None,
        }]
    }

    fn claim_event() -> Event<()> {
        Event {
            record_id: "w1".to_string(),
            kind: "claim".to_string(),
            params: (),
        }
    }

    // -----------------------------------------------------------------------
    // **`LOOM-loop`.** One pass MUST: poll upstreams, build view, call
    // `decide()`, for each event call `walk()` and apply effects.
    // -----------------------------------------------------------------------

    /// **`LOOM-loop`.** One pass polls the upstream, ingests the envelope, and
    /// leaves the record in the target state of the table row.
    #[tokio::test]
    async fn looms_loop_one_pass_moves_queued_to_leased() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim_event()];
        let mut adapter = Recorder::default();

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert_eq!(
            results,
            vec![WalkResult::Allowed {
                new_state: "leased".to_string(),
                effects: vec!["stamp_fence".to_string()],
            }]
        );
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));
    }

    /// **`LOOM-loop`.** One pass polls upstreams and builds the view before
    /// `decide()` runs: decide sees the ingested record.
    #[tokio::test]
    async fn looms_loop_builds_the_view_before_deciding() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let seen = std::cell::Cell::new(usize::MAX);
        let decide = |view: &RecordSet<WorkItem>, _now: u64| {
            seen.set(view.len());
            Vec::new()
        };
        let mut adapter = Recorder::default();

        run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert_eq!(seen.get(), 1);
    }

    /// **`LOOM-loop`** (with **`LOOM-effects`**). Every effect of the winning
    /// row is applied, in declaration order.
    #[tokio::test]
    async fn looms_loop_applies_effects_in_order() {
        let table: Vec<Transition<WorkItem>> = vec![Transition {
            from: "queued",
            event: "claim",
            guard: None,
            to: Some("leased"),
            effects: &["stamp_fence", "notify_worker", "emit_envelope"],
            trigger: None,
        }];
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim_event()];
        let mut adapter = Recorder::default();

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert!(matches!(results.as_slice(), [WalkResult::Allowed { .. }]));
        assert_eq!(
            adapter.applied,
            vec![
                ("stamp_fence".to_string(), "w1".to_string()),
                ("notify_worker".to_string(), "w1".to_string()),
                ("emit_envelope".to_string(), "w1".to_string()),
            ]
        );
    }

    /// **`LOOM-loop`.** When `decide()` returns no events, one pass yields no
    /// results and applies no effect.
    #[tokio::test]
    async fn looms_loop_no_events_when_decide_returns_empty() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| Vec::new();
        let mut adapter = Recorder::default();

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert!(results.is_empty());
        assert!(adapter.applied.is_empty());
        assert_eq!(records.get("w1").map(Stateful::state), Some("queued"));
    }

    /// **`LOOM-loop`.** A walk that errors changes nothing and applies no effect.
    #[tokio::test]
    async fn looms_loop_error_event_applies_no_effect() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "leased")])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim_event()];
        let mut adapter = Recorder::default();

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert!(matches!(results.as_slice(), [WalkResult::Error { .. }]));
        assert!(adapter.applied.is_empty());
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));
    }

    /// **`LOOM-loop`.** A second pass polls from the cursor and does not
    /// re-ingest what it already holds.
    #[tokio::test]
    async fn looms_loop_second_pass_polls_from_the_cursor() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim_event()];
        let mut adapter = Recorder::default();

        run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;
        assert_eq!(records.cursor(), 10);

        // A second pass sees the world as it now stands, not as it arrived.
        run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            200,
        )
        .await;

        assert_eq!(records.len(), 1);
        assert_eq!(records.cursor(), 10);
    }

    /// **`LOOM-loop`.** An upstream whose poll fails gives the pass nothing:
    /// no record is ingested from it and the cursor stays where it was, while
    /// a healthy upstream beside it is still ingested.
    #[tokio::test]
    async fn looms_loop_failed_upstream_ingests_nothing_and_keeps_the_cursor() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let mut adapter = Recorder::default();
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| Vec::new();

        let down = vec![FakeUpstream {
            envelopes: vec![envelope("w1", 10, "queued")],
            down: true,
        }];
        run_once(
            &table,
            &mut records,
            &down,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert!(records.is_empty());
        assert_eq!(records.cursor(), 0);

        let mixed = vec![
            FakeUpstream {
                envelopes: vec![envelope("w1", 10, "queued")],
                down: true,
            },
            FakeUpstream::holding(vec![envelope("w2", 20, "queued")]),
        ];
        run_once(
            &table,
            &mut records,
            &mixed,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            200,
        )
        .await;

        assert_eq!(records.len(), 1);
        assert!(records.get("w2").is_some());
        assert_eq!(records.cursor(), 20);
    }

    // -----------------------------------------------------------------------
    // **`LOOM-effects`.** Effects are applied after a *successful* transition.
    // A transition whose effect failed is not one: the record is not committed
    // and the pass stops.
    // -----------------------------------------------------------------------

    /// **`LOOM-effects`.** When the second of three effects fails, the record
    /// stays in its old state, the third effect is never applied, and the
    /// event's result is an error naming the effect.
    #[tokio::test]
    async fn looms_effects_failed_effect_leaves_the_record_in_its_old_state() {
        let table = three_effect_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim("w1")];
        let mut adapter = FailsOn::new("notify_worker");

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert_eq!(records.get("w1").map(Stateful::state), Some("queued"));
        assert_eq!(
            adapter.applied,
            vec![("stamp_fence".to_string(), "w1".to_string())]
        );
        assert!(
            matches!(
                results.as_slice(),
                [WalkResult::Error { reason }] if reason.contains("notify_worker")
            ),
            "{results:?}"
        );
    }

    /// **`LOOM-effects`.** A failed effect stops the pass: the events after it
    /// are not walked, so their records do not move and yield no result.
    #[tokio::test]
    async fn looms_effects_failed_effect_stops_the_pass() {
        let table = three_effect_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![
            envelope("w1", 10, "queued"),
            envelope("w2", 20, "queued"),
        ])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim("w1"), claim("w2")];
        let mut adapter = FailsOn::new("notify_worker");

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut DefaultPolicy,
            100,
        )
        .await;

        assert_eq!(results.len(), 1, "{results:?}");
        assert_eq!(records.get("w2").map(Stateful::state), Some("queued"));
        assert!(adapter.applied.iter().all(|(_, record)| record == "w1"));
    }

    // -----------------------------------------------------------------------
    // **`LOOM-failure-kinds`.** A failure reaches exactly one kind, and that
    // kind determines the answer: the loop asks the policy and does what it
    // says.
    // -----------------------------------------------------------------------

    /// **`LOOM-failure-kinds`.** The policy is asked once per failure, with
    /// the failure's own kind: upstream for a poll that failed, local for an
    /// effect that failed. The message names what failed.
    #[tokio::test]
    async fn looms_failure_kinds_policy_is_asked_once_per_failure_with_its_kind() {
        let table = three_effect_table();
        let mut records = RecordSet::new();
        let upstreams = vec![
            down_upstream(),
            FakeUpstream::holding(vec![envelope("w1", 10, "queued")]),
        ];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim("w1")];
        let mut adapter = FailsOn::new("notify_worker");
        let mut policy = Asked::answering(Action::Retry, Action::AbortPass);

        run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut policy,
            100,
        )
        .await;

        assert_eq!(
            policy.kinds(),
            vec![FailureKind::Upstream, FailureKind::Local]
        );
        let messages: Vec<&str> = policy
            .failures
            .iter()
            .map(|(_, message)| message.as_str())
            .collect();
        assert!(
            matches!(
                messages.as_slice(),
                [upstream, effect]
                    if upstream.contains("http://upstream.test")
                        && effect.contains("notify_worker")
            ),
            "{messages:?}"
        );
    }

    /// **`LOOM-failure-kinds`.** A pass with no failure asks the policy
    /// nothing.
    #[tokio::test]
    async fn looms_failure_kinds_policy_is_not_asked_when_nothing_fails() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| vec![claim_event()];
        let mut adapter = Recorder::default();
        let mut policy = Asked::answering(Action::AbortPass, Action::AbortPass);

        run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut policy,
            100,
        )
        .await;

        assert!(policy.failures.is_empty());
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));
    }

    /// **`LOOM-failure-kinds`.** A policy answering `AbortPass` for an
    /// upstream failure stops the pass: the upstreams after it are not polled,
    /// `decide()` is not called, and there are no results.
    #[tokio::test]
    async fn looms_failure_kinds_abort_pass_on_upstream_failure_stops_the_pass() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![
            down_upstream(),
            FakeUpstream::holding(vec![envelope("w1", 10, "queued")]),
        ];
        let decided = std::cell::Cell::new(false);
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| {
            decided.set(true);
            vec![claim_event()]
        };
        let mut adapter = Recorder::default();
        let mut policy = Asked::answering(Action::AbortPass, Action::AbortPass);

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut policy,
            100,
        )
        .await;

        assert_eq!(policy.kinds(), vec![FailureKind::Upstream]);
        assert!(results.is_empty());
        assert!(!decided.get());
        assert!(records.is_empty());
        assert!(adapter.applied.is_empty());
    }

    /// **`LOOM-failure-kinds`.** A policy answering `Retry` for a failed
    /// effect leaves that record uncommitted for the next pass and carries on:
    /// the events after it are walked.
    #[tokio::test]
    async fn looms_failure_kinds_retry_on_effect_failure_carries_on_with_the_pass() {
        let table: Vec<Transition<WorkItem>> = vec![
            Transition {
                from: "queued",
                event: "claim",
                guard: None,
                to: Some("leased"),
                effects: &["notify_worker"],
                trigger: None,
            },
            Transition {
                from: "leased",
                event: "start",
                guard: None,
                to: Some("running"),
                effects: &["stamp_fence"],
                trigger: None,
            },
        ];
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![
            envelope("w1", 10, "queued"),
            envelope("w2", 20, "leased"),
        ])];
        let decide = |_view: &RecordSet<WorkItem>, _now: u64| {
            vec![
                claim("w1"),
                Event {
                    record_id: "w2".to_string(),
                    kind: "start".to_string(),
                    params: (),
                },
            ]
        };
        let mut adapter = FailsOn::new("notify_worker");
        let mut policy = Asked::answering(Action::Retry, Action::Retry);

        let results = run_once(
            &table,
            &mut records,
            &upstreams,
            decide,
            &mut adapter,
            &mut policy,
            100,
        )
        .await;

        assert_eq!(policy.kinds(), vec![FailureKind::Local]);
        assert!(
            matches!(
                results.as_slice(),
                [WalkResult::Error { .. }, WalkResult::Allowed { .. }]
            ),
            "{results:?}"
        );
        assert_eq!(records.get("w1").map(Stateful::state), Some("queued"));
        assert_eq!(records.get("w2").map(Stateful::state), Some("running"));
    }

    /// **`LOOM-failure-kinds`.** Only `Retry` lets a pass carry on; every
    /// other action stops it.
    #[test]
    fn looms_failure_kinds_only_retry_carries_the_pass_on() {
        assert!(carries_on(Action::Retry));
        assert!(!carries_on(Action::AbortPass));
        assert!(!carries_on(Action::Exit));
        assert!(!carries_on(Action::Answer));
    }

    /// **`LOOM-failure-kinds`.** An upstream error's message names the
    /// endpoint, so the policy and the log can say which upstream failed.
    #[test]
    fn looms_failure_kinds_upstream_error_message_names_the_endpoint() {
        let unreachable = UpstreamError::Unreachable {
            endpoint: "http://upstream.test".to_string(),
            cause: "connection refused".to_string(),
        };
        assert_eq!(
            unreachable.to_string(),
            "upstream http://upstream.test unreachable: connection refused"
        );
    }
}
