//! An effect adapter that writes envelopes — what a loom produces.
//!
//! `LOOM-effects`: the tables name two effects, `write_item` on the dev loom's
//! rows and `write_candidate` on the ci loom's. An [`EnvelopeWriter`] is the
//! [`EffectAdapter`] behind both. It is told which envelope type a record
//! produces on entering which state, and writes that envelope with the
//! record's own envelope in `dependsOn` and a `producedAt` that only goes up.
//!
//! # Two steps, and why
//!
//! [`EffectAdapter::apply`] is given an effect name and a record ID. It is not
//! given the record, and the loop sets the record's new state only after every
//! effect of the row has answered `Ok`. So `apply` cannot know which state the
//! record is entering. It notes the record and answers; the envelope is
//! written by [`EnvelopeWriter::write`], which the host calls after the pass
//! with the record set the pass has just moved:
//!
//! ```text
//! run_once(table, &mut records, .., &mut writer, ..).await;
//! let produced = writer.write(&records, now)?;
//! ```
//!
//! `write` reads each noted record's state as it stands then. A record that
//! did not move after all — a later effect of its row failed — is still in the
//! state it was in, and is read as that.

use loom_core::{Envelope, Stateful};
use serde_json::Value;

use crate::domains::ci::Candidate;
use crate::domains::dev::WorkItem;
use crate::engine::{EffectAdapter, EffectError, RecordSet};

/// The effect every row of the dev loom's table names.
pub const WRITE_ITEM: &str = "write_item";

/// The effect every row of the ci loom's table names.
pub const WRITE_CANDIDATE: &str = "write_candidate";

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
    /// Effects applied and not yet written: effect name, record ID.
    noted: Vec<(String, String)>,
    /// The `producedAt` of the last envelope written.
    produced_at: u64,
}

impl<R> EnvelopeWriter<R> {
    /// A writer for the loom `loom_id` that declares no effect yet.
    pub fn new(loom_id: impl Into<String>) -> Self {
        Self {
            loom_id: loom_id.into(),
            productions: Vec::new(),
            noted: Vec::new(),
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

    /// Whether any production declares `effect`.
    fn declares(&self, effect: &str) -> bool {
        self.productions
            .iter()
            .any(|production| production.effect == effect)
    }
}

impl<R: Stateful> EnvelopeWriter<R> {
    /// Write the envelopes for every effect applied since the last write.
    ///
    /// For each noted record, in the order the effects were applied: when the
    /// state it now holds is one its effect produces on, one envelope is
    /// written, with ID `<record id>::<type>`, the record's own ID in
    /// `dependsOn`, and a `producedAt` that is `now` or, when `now` has not
    /// passed the last envelope written, one past that. A record in any other
    /// state, or one `records` does not hold, produces nothing.
    ///
    /// All or nothing: when one payload cannot be built, no envelope is
    /// returned and every noted effect stays noted for the next write.
    pub fn write(
        &mut self,
        records: &RecordSet<R>,
        now: u64,
    ) -> Result<Vec<Envelope>, EffectError> {
        let mut produced_at = self.produced_at;
        let mut envelopes = Vec::new();

        for (effect, record_id) in &self.noted {
            let Some(record) = records.get(record_id) else {
                continue;
            };
            let Some(production) = self.productions.iter().find(|production| {
                production.effect == effect && production.state == record.state()
            }) else {
                continue;
            };

            let payload = (production.payload)(record).map_err(|error| EffectError::Failed {
                effect: effect.clone(),
                record: record_id.clone(),
                cause: error.to_string(),
            })?;
            produced_at = now.max(produced_at.saturating_add(1));
            envelopes.push(Envelope {
                id: format!("{record_id}::{}", production.record_type),
                envelope_type: production.record_type.to_string(),
                schema_version: SCHEMA_VERSION,
                produced_by: self.loom_id.clone(),
                produced_at,
                depends_on: vec![record_id.clone()],
                record: payload,
            });
        }

        self.noted.clear();
        self.produced_at = produced_at;
        Ok(envelopes)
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

impl<R, P: Sync> EffectAdapter<P> for EnvelopeWriter<R> {
    /// Note that `effect` was applied to `record_id`, for the next
    /// [`EnvelopeWriter::write`]. The params are not read.
    ///
    /// An effect this writer does not declare is an [`EffectError`]: a table
    /// naming an effect nothing implements must not look as though it ran.
    async fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        _params: &P,
    ) -> Result<(), EffectError> {
        if !self.declares(effect) {
            return Err(EffectError::Failed {
                effect: effect.to_string(),
                record: record_id.to_string(),
                cause: "the adapter declares no such effect".to_string(),
            });
        }

        let note = (effect.to_string(), record_id.to_string());
        if !self.noted.contains(&note) {
            self.noted.push(note);
        }
        Ok(())
    }
}
