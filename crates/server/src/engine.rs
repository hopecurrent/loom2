//! The main loop — one pass: poll upstreams, ingest, try each record's
//! transitions, apply effects.
//!
//! `LOOM-loop`: one pass MUST poll upstreams and, for each record, take the
//! first transition out of its state whose guard passes, and apply its
//! effects. `LOOM-effects`: the effects of a winning row MUST be applied in
//! declaration order, through the adapter. A transition is committed only
//! when every effect succeeded.
//!
//! A record that enters a state the definition produces a record type on
//! (`produces(type).on_entering(state)`) has that envelope written by the
//! pass, through the adapter. No row names an effect for it.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::future::Future;

use loom_core::{Envelope, Stateful, Step, Transition, WalkResult, step};

use crate::construct::Produced;
use crate::failure::{Action, FailureKind, FailurePolicy};

/// What a pass reads of a loom's definition: its table, and what it produces
/// on entering which state.
pub struct Defined<'a, R, P = ()> {
    /// The transitions the loom allows.
    pub table: &'a [Transition<R, P>],
    /// The record types the loom produces, each with the state a record
    /// enters to produce it.
    pub produces_on_entering: &'a [Produced],
}

impl<'a, R, P> Defined<'a, R, P> {
    /// A loom that is `table` and produces nothing.
    #[must_use]
    pub fn table(table: &'a [Transition<R, P>]) -> Self {
        Self {
            table,
            produces_on_entering: &[],
        }
    }

    /// The same loom, producing what `produces_on_entering` says.
    #[must_use]
    pub fn producing(mut self, produces_on_entering: &'a [Produced]) -> Self {
        self.produces_on_entering = produces_on_entering;
        self
    }
}

/// Every record this loom holds, plus the cursor saying how far upstream has
/// been polled.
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

    /// Hold `record` under `id`, for a record that was handed to this loom
    /// and not polled from an upstream: the cursor does not move, so a
    /// submitted record cannot make a poll skip what an upstream produced
    /// before it.
    ///
    /// Duplicate IDs are idempotent, as in [`RecordSet::ingest`]: the first
    /// record wins. Returns whether the record was taken.
    pub fn insert(&mut self, id: String, record: R) -> bool {
        match self.entries.entry(id) {
            Entry::Vacant(free) => {
                free.insert(record);
                true
            }
            Entry::Occupied(_) => false,
        }
    }

    /// Take in every record of `passed`, a copy of this set that a pass has
    /// worked on: each record of the copy replaces the one held under its
    /// ID, and the cursor goes as far as the copy's.
    ///
    /// A record this set took while the pass ran is not in the copy, and
    /// stays as it is.
    pub fn absorb(&mut self, passed: Self) {
        self.cursor = self.cursor.max(passed.cursor);
        self.entries.extend(passed.entries);
    }

    /// The highest `producedAt` ingested so far. Poll upstreams from here.
    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// Borrow one record by ID.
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

/// The reason an effect could not be applied, or an envelope not written.
///
/// `FailureKind::Local`: it did not happen, so the record must not be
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
    /// The adapter could not write the envelope a record produces on
    /// entering a state.
    NotProduced {
        /// The record type that was to be produced.
        record_type: String,
        /// The record that was to produce it.
        record: String,
        /// Why it was not written.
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
            Self::NotProduced {
                record_type,
                record,
                cause,
            } => write!(
                f,
                "record {record:?} did not produce its {record_type:?}: {cause}"
            ),
        }
    }
}

impl std::error::Error for EffectError {}

/// The IO boundary: applies one named effect from a transition row, and
/// writes the envelope a record produces on entering a state.
pub trait EffectAdapter<R, P> {
    /// Apply `effect` to `record`, which the loop holds under `record_id` and
    /// which is entering the state `entering` at the time `now`, in Unix
    /// milliseconds, with the pass's params.
    ///
    /// The loop calls this once per effect, in the order the winning row
    /// declares them (`LOOM-effects`). `record` still carries the state it is
    /// leaving; the loop sets the new one once every effect of the row has
    /// answered `Ok`. An effect may change the record — stamp a lease on it,
    /// say — and what it changes is kept only if the transition is. An effect
    /// that did not happen answers with an [`EffectError`].
    fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        record: &mut R,
        entering: &str,
        params: &P,
        now: u64,
    ) -> impl Future<Output = Result<(), EffectError>> + Send;

    /// Write the envelope of type `record_type` that `record`, held under
    /// `record_id`, produces at the time `now`, and answer with the ID of
    /// the envelope written.
    ///
    /// The loop calls this once for each record type the definition produces
    /// on entering the state the record has just entered, after every effect
    /// of the row has answered `Ok`. `record` is the record as it stands in
    /// its new state. The transition is committed only when this answers
    /// `Ok` too; an envelope that was not written answers with an
    /// [`EffectError`].
    fn produce(
        &mut self,
        record_type: &str,
        record_id: &str,
        record: &R,
        params: &P,
        now: u64,
    ) -> impl Future<Output = Result<String, EffectError>> + Send;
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
/// arrives, ingesting nothing from an upstream whose poll fails; then, for
/// each record in ID order, ask [`step`] for the first transition out of the
/// record's state whose guard passes at `now`, apply that row's effects in
/// declaration order to a copy of the record, set the copy's state, have the
/// adapter write each envelope the definition produces on entering that
/// state, and keep the copy.
///
/// Nothing names an event: the table says what a record in each state may
/// do, and its guards, handed `params` and `now`, say whether it does. The
/// rows out of one state are a ladder, tried in the order written; two that
/// pass for one record are not an error, and the first is taken. A record
/// with no passing row stays where it is and yields no result; that is not
/// an error either. Each record takes at most one transition in a pass, so a
/// pass always ends.
///
/// The copy is kept only when every effect returned `Ok` and every envelope
/// was written. A failed effect leaves the record as it was — its state, and
/// every field an earlier effect of the row had set on the copy — and yields
/// an `Error` naming the effect; an envelope that could not be written does
/// the same, naming the record type. What an earlier effect did outside the
/// record stays done.
///
/// **`LOOM-failure-kinds`.** Each failure the pass meets — an upstream that
/// could not be polled, an effect that did not happen — goes to `policy` with
/// its kind and message, and the pass does what the answer says:
///
/// - [`Action::Retry`]: the pass carries on. Nothing was ingested or
///   committed for the step that failed, so the next pass takes it again.
/// - any other action: the pass stops here. A pass stopped at an upstream
///   tries no record and yields no result; a pass stopped at an effect does
///   not try the records after it.
///
/// `run_once` returns only walk results, so it cannot itself stop the process
/// or answer a caller: [`Action::Exit`] and [`Action::Answer`] stop the pass,
/// and what follows is the caller's.
///
/// Every record that did not simply stay yields exactly one [`WalkResult`],
/// in record ID order: `Allowed` when its transition was committed, `Error`
/// when an effect failed.
pub async fn run_once<R, P, U, A, F>(
    loom: &Defined<'_, R, P>,
    records: &mut RecordSet<R>,
    upstreams: &[U],
    adapter: &mut A,
    policy: &mut F,
    params: &P,
    now: u64,
) -> Vec<WalkResult>
where
    R: Stateful + Clone,
    U: Upstream<R>,
    A: EffectAdapter<R, P>,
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

    // The records as they stand after ingestion, in ID order so a pass is
    // the same pass every time it is run.
    let mut ids: Vec<String> = records.iter().map(|(id, _)| id.to_string()).collect();
    ids.sort_unstable();

    let mut results = Vec::new();
    for record_id in ids {
        let Some(record) = records.get(&record_id) else {
            continue;
        };

        // The first row out of the record's state whose guard passes. A
        // record with none stays where it is.
        let Step::Moved {
            new_state, effects, ..
        } = step(loom.table, record, params, now)
        else {
            continue;
        };

        // Effects first, on a copy of the record, then what entering the
        // state produces. The copy is kept, and so the transition committed,
        // only when every one of them happened.
        let mut entered = record.clone();
        let mut failed = None;
        for effect in &effects {
            let applied = adapter
                .apply(effect, &record_id, &mut entered, &new_state, params, now)
                .await;
            if let Err(error) = applied {
                failed = Some(error);
                break;
            }
        }
        if failed.is_none() {
            entered.set_state(new_state.clone());
            let produced = loom
                .produces_on_entering
                .iter()
                .filter(|produced| produced.on_entering == new_state);
            for produced in produced {
                let written = adapter
                    .produce(&produced.record_type, &record_id, &entered, params, now)
                    .await;
                if let Err(error) = written {
                    failed = Some(error);
                    break;
                }
            }
        }
        let Some(error) = failed else {
            if let Some(stored) = records.get_mut(&record_id) {
                *stored = entered;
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

    /// An adapter that records what it was asked to apply and to produce.
    #[derive(Debug, Default)]
    struct Recorder {
        applied: Vec<(String, String)>,
        /// The record type, the record's ID and the record's state, for each
        /// envelope it was asked to write.
        produced: Vec<(String, String, String)>,
    }

    impl EffectAdapter<WorkItem, ()> for Recorder {
        async fn apply(
            &mut self,
            effect: &str,
            record_id: &str,
            _record: &mut WorkItem,
            _entering: &str,
            _params: &(),
            _now: u64,
        ) -> Result<(), EffectError> {
            self.applied
                .push((effect.to_string(), record_id.to_string()));
            Ok(())
        }

        async fn produce(
            &mut self,
            record_type: &str,
            record_id: &str,
            record: &WorkItem,
            _params: &(),
            _now: u64,
        ) -> Result<String, EffectError> {
            self.produced.push((
                record_type.to_string(),
                record_id.to_string(),
                record.state.clone(),
            ));
            Ok(format!("{record_id}::{record_type}"))
        }
    }

    /// An adapter that fails one named effect and records the rest. It
    /// writes no envelope: asked for one, it fails.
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

    impl EffectAdapter<WorkItem, ()> for FailsOn {
        async fn apply(
            &mut self,
            effect: &str,
            record_id: &str,
            _record: &mut WorkItem,
            _entering: &str,
            _params: &(),
            _now: u64,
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

        async fn produce(
            &mut self,
            record_type: &str,
            record_id: &str,
            _record: &WorkItem,
            _params: &(),
            _now: u64,
        ) -> Result<String, EffectError> {
            Err(EffectError::NotProduced {
                record_type: record_type.to_string(),
                record: record_id.to_string(),
                cause: "adapter refused".to_string(),
            })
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
            from: "queued".to_string(),
            event: "claim".to_string(),
            guard: None,
            to: Some("leased".to_string()),
            effects: vec![
                "stamp_fence".to_string(),
                "notify_worker".to_string(),
                "emit_envelope".to_string(),
            ],
        }]
    }

    /// `queued` is claimed and `leased` is started, each with its own effect.
    fn two_row_table() -> Vec<Transition<WorkItem>> {
        vec![
            Transition {
                from: "queued".to_string(),
                event: "claim".to_string(),
                guard: None,
                to: Some("leased".to_string()),
                effects: vec!["notify_worker".to_string()],
            },
            Transition {
                from: "leased".to_string(),
                event: "start".to_string(),
                guard: None,
                to: Some("running".to_string()),
                effects: vec!["stamp_fence".to_string()],
            },
        ]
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
            from: "queued".to_string(),
            event: "claim".to_string(),
            guard: Some(Box::new(always_pass)),
            to: Some("leased".to_string()),
            effects: vec!["stamp_fence".to_string()],
        }]
    }

    // -----------------------------------------------------------------------
    // **`LOOM-loop`.** One pass MUST: poll upstreams, and for each record
    // take the first transition from its state whose guard passes and apply
    // its effects.
    // -----------------------------------------------------------------------

    /// **`LOOM-loop`.** One pass polls the upstream, ingests the envelope, and
    /// leaves the record in the target state of the table row.
    #[tokio::test]
    async fn looms_loop_one_pass_moves_queued_to_leased() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let mut adapter = Recorder::default();

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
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

    /// **`LOOM-loop`.** A record ingested in a pass is tried in that same
    /// pass, and takes one transition only: the row from its new state waits
    /// for the next pass, so a pass always ends.
    #[tokio::test]
    async fn looms_loop_one_transition_for_each_record_in_a_pass() {
        let table = two_row_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let mut adapter = Recorder::default();

        let first = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
            100,
        )
        .await;

        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));

        run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
            200,
        )
        .await;

        assert_eq!(records.get("w1").map(Stateful::state), Some("running"));
    }

    /// **`LOOM-loop`** (with **`LOOM-effects`**). Every effect of the winning
    /// row is applied, in declaration order.
    #[tokio::test]
    async fn looms_loop_applies_effects_in_order() {
        let table: Vec<Transition<WorkItem>> = vec![Transition {
            from: "queued".to_string(),
            event: "claim".to_string(),
            guard: None,
            to: Some("leased".to_string()),
            effects: vec![
                "stamp_fence".to_string(),
                "notify_worker".to_string(),
                "emit_envelope".to_string(),
            ],
        }];
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let mut adapter = Recorder::default();

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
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

    /// **`LOOM-loop`.** A record with no row from its state stays where it
    /// is: the pass yields no result for it, applies no effect, and asks the
    /// policy nothing, because staying is not an error.
    #[tokio::test]
    async fn looms_loop_record_with_no_row_from_its_state_stays() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "leased")])];
        let mut adapter = Recorder::default();
        let mut policy = Asked::answering(Action::AbortPass, Action::AbortPass);

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut policy,
            &(),
            100,
        )
        .await;

        assert!(results.is_empty(), "{results:?}");
        assert!(adapter.applied.is_empty());
        assert!(policy.failures.is_empty());
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));
    }

    /// **`LOOM-loop`.** A record whose only row has a guard that errors stays
    /// where it is, however many passes run, and moves on the pass in which
    /// the guard passes: the guard is handed the pass's `now`.
    #[tokio::test]
    async fn looms_loop_record_waits_until_its_guard_passes() {
        let table: Vec<Transition<WorkItem>> = vec![Transition {
            from: "leased".to_string(),
            event: "timeout".to_string(),
            guard: Some(Box::new(|_item: &WorkItem, _params: &(), now: u64| {
                (now <= 300).then(|| "the lease still stands".to_string())
            })),
            to: Some("lost".to_string()),
            effects: vec!["stamp_fence".to_string()],
        }];
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "leased")])];
        let mut adapter = Recorder::default();

        for now in [100, 200, 300] {
            let results = run_once(
                &Defined::table(&table),
                &mut records,
                &upstreams,
                &mut adapter,
                &mut DefaultPolicy,
                &(),
                now,
            )
            .await;

            assert!(results.is_empty(), "{results:?}");
        }
        assert!(adapter.applied.is_empty());
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));

        run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
            301,
        )
        .await;

        assert_eq!(records.get("w1").map(Stateful::state), Some("lost"));
    }

    /// **`LOOM-loop`.** A record with two open ways out takes the first
    /// written: it moves, the first row's effect is applied and not the
    /// second's, and the policy is asked nothing, because that is no failure.
    #[tokio::test]
    async fn looms_loop_two_open_rows_take_the_first_and_fail_nothing() {
        let table: Vec<Transition<WorkItem>> = vec![
            Transition {
                from: "queued".to_string(),
                event: "claim".to_string(),
                guard: None,
                to: Some("leased".to_string()),
                effects: vec!["stamp_fence".to_string()],
            },
            Transition {
                from: "queued".to_string(),
                event: "drop".to_string(),
                guard: None,
                to: Some("lost".to_string()),
                effects: vec!["notify_worker".to_string()],
            },
        ];
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![
            envelope("w1", 10, "queued"),
            envelope("w2", 20, "queued"),
        ])];
        let mut adapter = Recorder::default();
        let mut policy = Asked::answering(Action::AbortPass, Action::AbortPass);

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut policy,
            &(),
            100,
        )
        .await;

        assert!(
            matches!(
                results.as_slice(),
                [WalkResult::Allowed { .. }, WalkResult::Allowed { .. }]
            ),
            "{results:?}"
        );
        assert!(policy.failures.is_empty());
        assert_eq!(
            adapter.applied,
            vec![
                ("stamp_fence".to_string(), "w1".to_string()),
                ("stamp_fence".to_string(), "w2".to_string()),
            ]
        );
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));
        assert_eq!(records.get("w2").map(Stateful::state), Some("leased"));
    }

    /// **`LOOM-loop`.** A second pass polls from the cursor and does not
    /// re-ingest what it already holds.
    #[tokio::test]
    async fn looms_loop_second_pass_polls_from_the_cursor() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let mut adapter = Recorder::default();

        run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
            100,
        )
        .await;
        assert_eq!(records.cursor(), 10);

        // A second pass sees the world as it now stands, not as it arrived.
        run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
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

        let down = vec![FakeUpstream {
            envelopes: vec![envelope("w1", 10, "queued")],
            down: true,
        }];
        run_once(
            &Defined::table(&table),
            &mut records,
            &down,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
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
            &Defined::table(&table),
            &mut records,
            &mixed,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
            200,
        )
        .await;

        assert_eq!(records.len(), 1);
        assert!(records.get("w2").is_some());
        assert_eq!(records.cursor(), 20);
    }

    /// What `claim_table` produces: a `lease` on entering `leased`, and two
    /// things on entering a state no row of it reaches.
    fn produces() -> Vec<Produced> {
        let on = |record_type: &str, state: &str| Produced {
            record_type: record_type.to_string(),
            on_entering: state.to_string(),
        };
        vec![
            on("candidate", "candidate"),
            on("lease", "leased"),
            on("notice", "leased"),
        ]
    }

    /// **`LOOM-effects`.** A record entering a state the definition produces
    /// on has each of those envelopes written, in the order the definition
    /// names them, after the row's effects and from the record as it stands
    /// in its new state. No row names an effect for it, and the result lists
    /// only the effects the row names.
    #[tokio::test]
    async fn looms_effects_entering_a_state_produces_what_the_definition_says() {
        let table = claim_table();
        let produces = produces();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let mut adapter = Recorder::default();

        let results = run_once(
            &Defined::table(&table).producing(&produces),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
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
        assert_eq!(
            adapter.applied,
            vec![("stamp_fence".to_string(), "w1".to_string())]
        );
        let leased = |record_type: &str| {
            (
                record_type.to_string(),
                "w1".to_string(),
                "leased".to_string(),
            )
        };
        assert_eq!(adapter.produced, vec![leased("lease"), leased("notice")]);
    }

    /// **`LOOM-effects`.** An envelope that could not be written leaves the
    /// record where it was, as a failed effect does: the result is an error
    /// naming the record type, and the policy is asked as for a local
    /// failure.
    #[tokio::test]
    async fn looms_effects_envelope_not_written_leaves_the_record_in_its_old_state() {
        let table = claim_table();
        let produces = produces();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let mut adapter = FailsOn::new("nothing");
        let mut policy = Asked::answering(Action::Retry, Action::AbortPass);

        let results = run_once(
            &Defined::table(&table).producing(&produces),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut policy,
            &(),
            100,
        )
        .await;

        assert_eq!(
            results,
            vec![WalkResult::Error {
                reason: "record \"w1\" did not produce its \"lease\": adapter refused".to_string(),
            }]
        );
        assert_eq!(policy.kinds(), vec![FailureKind::Local]);
        assert_eq!(records.get("w1").map(Stateful::state), Some("queued"));
    }

    // -----------------------------------------------------------------------
    // **`LOOM-effects`.** Effects are applied after a *successful* transition.
    // A transition whose effect failed is not one: the record is not committed
    // and the pass stops.
    // -----------------------------------------------------------------------

    /// **`LOOM-effects`.** When the second of three effects fails, the record
    /// stays in its old state, the third effect is never applied, and the
    /// record's result is an error naming the effect.
    #[tokio::test]
    async fn looms_effects_failed_effect_leaves_the_record_in_its_old_state() {
        let table = three_effect_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![envelope("w1", 10, "queued")])];
        let mut adapter = FailsOn::new("notify_worker");

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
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

    /// **`LOOM-effects`.** A failed effect stops the pass: the records after
    /// it are not tried, so they do not move and yield no result.
    #[tokio::test]
    async fn looms_effects_failed_effect_stops_the_pass() {
        let table = three_effect_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![
            envelope("w1", 10, "queued"),
            envelope("w2", 20, "queued"),
        ])];
        let mut adapter = FailsOn::new("notify_worker");

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut DefaultPolicy,
            &(),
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
        let mut adapter = FailsOn::new("notify_worker");
        let mut policy = Asked::answering(Action::Retry, Action::AbortPass);

        run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut policy,
            &(),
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
        let mut adapter = Recorder::default();
        let mut policy = Asked::answering(Action::AbortPass, Action::AbortPass);

        run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut policy,
            &(),
            100,
        )
        .await;

        assert!(policy.failures.is_empty());
        assert_eq!(records.get("w1").map(Stateful::state), Some("leased"));
    }

    /// **`LOOM-failure-kinds`.** A policy answering `AbortPass` for an
    /// upstream failure stops the pass: the upstreams after it are not polled,
    /// no record is tried, and there are no results.
    #[tokio::test]
    async fn looms_failure_kinds_abort_pass_on_upstream_failure_stops_the_pass() {
        let table = claim_table();
        let mut records = RecordSet::new();
        let upstreams = vec![
            down_upstream(),
            FakeUpstream::holding(vec![envelope("w1", 10, "queued")]),
        ];
        let mut adapter = Recorder::default();
        let mut policy = Asked::answering(Action::AbortPass, Action::AbortPass);

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut policy,
            &(),
            100,
        )
        .await;

        assert_eq!(policy.kinds(), vec![FailureKind::Upstream]);
        assert!(results.is_empty());
        assert!(records.is_empty());
        assert!(adapter.applied.is_empty());
    }

    /// **`LOOM-failure-kinds`.** A policy answering `Retry` for a failed
    /// effect leaves that record uncommitted for the next pass and carries on:
    /// the records after it are tried.
    #[tokio::test]
    async fn looms_failure_kinds_retry_on_effect_failure_carries_on_with_the_pass() {
        let table = two_row_table();
        let mut records = RecordSet::new();
        let upstreams = vec![FakeUpstream::holding(vec![
            envelope("w1", 10, "queued"),
            envelope("w2", 20, "leased"),
        ])];
        let mut adapter = FailsOn::new("notify_worker");
        let mut policy = Asked::answering(Action::Retry, Action::Retry);

        let results = run_once(
            &Defined::table(&table),
            &mut records,
            &upstreams,
            &mut adapter,
            &mut policy,
            &(),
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
