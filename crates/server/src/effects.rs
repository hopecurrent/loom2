//! The effect adapters behind the tables' effect names.
//!
//! `LOOM-effects`: the tables name three effects. `write_item` is on every
//! row of the dev loom's table and `write_candidate` on every row of the ci
//! loom's; an [`EnvelopeWriter`] is the [`EffectAdapter`] behind both. It is
//! told which envelope type a record produces on entering which state, and
//! writes that envelope with the record's own envelope in `dependsOn` and a
//! `producedAt` that only goes up. `stamp_lease` is on the dev table's
//! `claim` row; [`DevEffects`] sets the lease there and hands every other
//! effect to its writer.
//!
//! [`EffectAdapter::apply`] is handed the record, the state it is entering
//! and the time, so an envelope is written inside the pass, by the effect
//! that produces it. The host takes what was written with
//! [`EnvelopeWriter::take`] and serves it:
//!
//! ```text
//! run_once(table, &mut records, .., &mut writer, ..).await;
//! let produced = writer.take();
//! ```

use loom_core::{Envelope, Stateful};
use serde_json::Value;

use crate::domains::ci::Candidate;
use crate::domains::dev::WorkItem;
use crate::engine::{EffectAdapter, EffectError};

/// The effect every row of the dev loom's table names.
pub const WRITE_ITEM: &str = "write_item";

/// The effect every row of the ci loom's table names.
pub const WRITE_CANDIDATE: &str = "write_candidate";

/// The effect the dev table's `claim` row names first: the claimed work item
/// is given its lease.
pub const STAMP_LEASE: &str = "stamp_lease";

/// The `schemaVersion` of every envelope written here.
const SCHEMA_VERSION: u32 = 1;

/// Builds the `record` of a produced envelope from the record that moved.
pub type Payload<R> = fn(&R) -> Result<Value, serde_json::Error>;

/// One thing a loom produces: under `effect`, a record entering `state`
/// produces an envelope of `record_type`.
struct Production<R> {
    effect: &'static str,
    state: &'static str,
    record_type: &'static str,
    payload: Payload<R>,
}

/// An [`EffectAdapter`] that writes the envelopes a loom produces.
pub struct EnvelopeWriter<R> {
    /// The producing loom's ID, as its manifest names it: `producedBy`.
    loom_id: String,
    productions: Vec<Production<R>>,
    /// Envelopes written and not yet taken, in the order they were written.
    written: Vec<Envelope>,
    /// The `producedAt` of the last envelope written.
    produced_at: u64,
}

impl<R> EnvelopeWriter<R> {
    /// A writer for the loom `loom_id` that declares no effect yet.
    pub fn new(loom_id: impl Into<String>) -> Self {
        Self {
            loom_id: loom_id.into(),
            productions: Vec::new(),
            written: Vec::new(),
            produced_at: 0,
        }
    }

    /// Declare `effect`, and that under it a record entering `state` produces
    /// an envelope of `record_type` whose `record` is `payload` of the record.
    ///
    /// The same effect may be declared for several states.
    #[must_use]
    pub fn produce(
        mut self,
        effect: &'static str,
        state: &'static str,
        record_type: &'static str,
        payload: Payload<R>,
    ) -> Self {
        self.productions.push(Production {
            effect,
            state,
            record_type,
            payload,
        });
        self
    }

    /// The envelopes written since the last take, in the order they were
    /// written. They are handed over once: a second take finds none.
    ///
    /// An effect applied again to the same record entering the same state —
    /// a later effect of its row failed, and the next pass took the row
    /// again — writes an envelope with the same ID again. Whoever serves the
    /// envelopes keeps the first of an ID, as every record store here does.
    pub fn take(&mut self) -> Vec<Envelope> {
        std::mem::take(&mut self.written)
    }

    /// Whether any production declares `effect`.
    fn declares(&self, effect: &str) -> bool {
        self.productions
            .iter()
            .any(|production| production.effect == effect)
    }
}

impl EnvelopeWriter<WorkItem> {
    /// The dev loom's writer: under [`WRITE_ITEM`], a work item entering
    /// `candidate` produces a `candidate` envelope.
    ///
    /// The envelope's record is a queued [`Candidate`] with the work item's
    /// ID. The finish gate has passed by then and nothing yet reports the ci
    /// checks one by one, so all three are set, as the dev loom has always
    /// sent them; real results are plan item 15.12.
    pub fn dev(loom_id: impl Into<String>) -> Self {
        Self::new(loom_id).produce(WRITE_ITEM, "candidate", "candidate", |item| {
            let mut candidate = Candidate::new(item.id.clone());
            candidate.merge_ok = true;
            candidate.type_ok = true;
            candidate.lint_ok = true;
            serde_json::to_value(candidate)
        })
    }
}

impl EnvelopeWriter<Candidate> {
    /// The ci loom's writer: under [`WRITE_CANDIDATE`], a candidate entering
    /// `admitted` produces an `admission` envelope and one entering `rejected`
    /// a `rejection`. Either carries the candidate as it then stands.
    pub fn ci(loom_id: impl Into<String>) -> Self {
        Self::new(loom_id)
            .produce(WRITE_CANDIDATE, "admitted", "admission", |candidate| {
                serde_json::to_value(candidate)
            })
            .produce(WRITE_CANDIDATE, "rejected", "rejection", |candidate| {
                serde_json::to_value(candidate)
            })
    }
}

impl<R, P> EffectAdapter<R, P> for EnvelopeWriter<R>
where
    R: Stateful + Clone + Send,
    P: Sync,
{
    /// Write the envelope `effect` produces for `record` entering `entering`,
    /// when it produces one. The params are not read.
    ///
    /// The envelope has the ID `<record id>::<type>`, the record's own ID in
    /// `dependsOn`, and a `producedAt` that is `now` or, when `now` has not
    /// passed the last envelope written, one past that. Its `record` is the
    /// payload of the record as it will stand once it has entered the state.
    /// An effect that produces nothing on that state writes nothing and
    /// answers `Ok`.
    ///
    /// An effect this writer does not declare is an [`EffectError`]: a table
    /// naming an effect nothing implements must not look as though it ran.
    /// So is a payload that cannot be built; nothing is written for it.
    async fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        record: &mut R,
        entering: &str,
        _params: &P,
        now: u64,
    ) -> Result<(), EffectError> {
        let failed = |cause: String| EffectError::Failed {
            effect: effect.to_string(),
            record: record_id.to_string(),
            cause,
        };

        if !self.declares(effect) {
            return Err(failed("the adapter declares no such effect".to_string()));
        }
        let Some(production) = self
            .productions
            .iter()
            .find(|production| production.effect == effect && production.state == entering)
        else {
            return Ok(());
        };

        let mut entered = record.clone();
        entered.set_state(entering.to_string());
        let payload = (production.payload)(&entered).map_err(|error| failed(error.to_string()))?;

        self.produced_at = now.max(self.produced_at.saturating_add(1));
        self.written.push(Envelope {
            id: format!("{record_id}::{}", production.record_type),
            envelope_type: production.record_type.to_string(),
            schema_version: SCHEMA_VERSION,
            produced_by: self.loom_id.clone(),
            produced_at: self.produced_at,
            depends_on: vec![record_id.to_string()],
            record: payload,
        });
        Ok(())
    }
}

/// The dev loom's [`EffectAdapter`]: it stamps the lease on a claimed work
/// item and writes the envelopes the dev loom produces.
pub struct DevEffects {
    /// How long a lease lasts, in milliseconds.
    lease_ms: u64,
    writer: EnvelopeWriter<WorkItem>,
}

impl DevEffects {
    /// The effects of the dev loom `loom_id`, whose leases last `lease_ms`
    /// milliseconds.
    ///
    /// The lease length is the loom's to choose: the engine knows nothing of
    /// leases, and the table says only that `claim` stamps one.
    pub fn new(loom_id: impl Into<String>, lease_ms: u64) -> Self {
        Self {
            lease_ms,
            writer: EnvelopeWriter::dev(loom_id),
        }
    }

    /// The envelopes written since the last take; see [`EnvelopeWriter::take`].
    pub fn take(&mut self) -> Vec<Envelope> {
        self.writer.take()
    }
}

impl<P: Sync> EffectAdapter<WorkItem, P> for DevEffects {
    /// [`STAMP_LEASE`] sets the work item's `fence` to `now` plus the lease
    /// length, so the lease runs out that long after the claim. Every other
    /// effect is the writer's, which refuses a name it does not declare.
    async fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        record: &mut WorkItem,
        entering: &str,
        params: &P,
        now: u64,
    ) -> Result<(), EffectError> {
        if effect == STAMP_LEASE {
            record.fence = now.saturating_add(self.lease_ms);
            return Ok(());
        }
        self.writer
            .apply(effect, record_id, record, entering, params, now)
            .await
    }
}
