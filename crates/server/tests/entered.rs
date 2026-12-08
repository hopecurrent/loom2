//! **`LOOM-loop`.** The record set keeps when each record entered the state
//! it is in, and a pass hands that time to the guards.
//!
//! The time is set when a record is placed and each time it moves, and at no
//! other time. It is kept beside the record, not in it: the record type here
//! has a state and nothing else. Every pass is `engine::run_once` at a time
//! the test chooses, so no test waits for a clock.

use std::error::Error;

use loom_core::{Envelope, Expr, Op, Stateful, Transition, WalkResult};
use loom_server::engine::{
    Defined, EffectAdapter, EffectError, RecordSet, Upstream, UpstreamError, run_once,
};
use loom_server::failure::DefaultPolicy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// A record with a state and no field for a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Parcel {
    state: String,
}

impl Stateful for Parcel {
    fn state(&self) -> &str {
        &self.state
    }

    fn set_state(&mut self, new_state: String) {
        self.state = new_state;
    }
}

fn parcel(state: &str) -> Parcel {
    Parcel {
        state: state.to_string(),
    }
}

/// An upstream that hands over `envelopes` produced after the cursor.
struct Sends(Vec<Envelope>);

impl Upstream<Value> for Sends {
    async fn poll(&self, since: u64) -> Result<Vec<Envelope>, UpstreamError> {
        Ok(self
            .0
            .iter()
            .filter(|envelope| envelope.produced_at > since)
            .cloned()
            .collect())
    }
}

/// An adapter that applies every effect but the one named `refused`.
struct Applies;

impl EffectAdapter<Parcel, ()> for Applies {
    async fn apply(
        &mut self,
        effect: &str,
        record_id: &str,
        _record: &mut Parcel,
        _entering: &str,
        _params: &(),
        _now: u64,
    ) -> Result<(), EffectError> {
        if effect == "refused" {
            return Err(EffectError::Failed {
                effect: effect.to_string(),
                record: record_id.to_string(),
                cause: "the adapter refused".to_string(),
            });
        }
        Ok(())
    }

    async fn produce(
        &mut self,
        record_type: &str,
        record_id: &str,
        _record: &Parcel,
        _params: &(),
        _now: u64,
    ) -> Result<String, EffectError> {
        Ok(format!("{record_id}::{record_type}"))
    }
}

/// A row from `from` to `to`, open when `guard` holds, naming `effects`.
fn row(from: &str, to: &str, guard: Option<Expr>, effects: &[&str]) -> Transition<Parcel> {
    Transition {
        from: from.to_string(),
        event: format!("{from}->{to}"),
        guard: guard.map(Expr::into_guard),
        to: Some(to.to_string()),
        effects: effects.iter().map(|effect| (*effect).to_string()).collect(),
    }
}

/// The record has been in its state for at least `ms` milliseconds.
fn waited(ms: u64) -> Expr {
    Expr::compare(Op::Ge, Expr::SinceEntered, Expr::literal(ms))
}

/// `sorting` moves on at once, `shelved` after 50 milliseconds there, and
/// `stuck` only by an effect the adapter refuses. `held` has no way out.
fn table() -> Vec<Transition<Parcel>> {
    vec![
        row("sorting", "shelved", None, &[]),
        row("shelved", "held", Some(waited(50)), &[]),
        row("stuck", "held", None, &["refused"]),
    ]
}

/// One pass at `now` over `records`, polling `upstreams`.
async fn pass(records: &mut RecordSet<Parcel>, upstreams: &[Sends], now: u64) -> Vec<WalkResult> {
    let table = table();
    run_once(
        &Defined::new(&table, "held"),
        records,
        upstreams,
        &mut Applies,
        &mut DefaultPolicy,
        &(),
        now,
    )
    .await
}

/// Where `p1` is, and since when.
fn stands(records: &RecordSet<Parcel>) -> Option<(&str, u64)> {
    Some((records.get("p1")?.state(), records.entered_at("p1")?))
}

fn envelope(id: &str, produced_at: u64, depends_on: &[&str]) -> Envelope {
    Envelope {
        id: id.to_string(),
        envelope_type: "parcel".to_string(),
        schema_version: 1,
        produced_by: "post".to_string(),
        produced_at,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record: json!({}),
    }
}

/// **`LOOM-loop`.** A record held from the start entered its state when the
/// loom says it did. The pass that moves it sets the time of entry to the
/// time of that pass; the passes it stays through leave the time alone.
#[tokio::test]
async fn looms_loop_time_of_entry_changes_on_a_move_and_not_on_a_stay() {
    let mut records = RecordSet::new();
    records.insert("p1".to_string(), parcel("sorting"), 100);
    assert_eq!(stands(&records), Some(("sorting", 100)));

    assert_eq!(pass(&mut records, &[], 200).await.len(), 1);
    assert_eq!(stands(&records), Some(("shelved", 200)));

    // Not yet 50 milliseconds on the shelf: it stays, and so does the time.
    for now in [201, 220, 249] {
        assert!(pass(&mut records, &[], now).await.is_empty());
        assert_eq!(stands(&records), Some(("shelved", 200)), "at {now}");
    }

    assert_eq!(pass(&mut records, &[], 250).await.len(), 1);
    assert_eq!(stands(&records), Some(("held", 250)));

    assert!(pass(&mut records, &[], 9_000).await.is_empty());
    assert_eq!(stands(&records), Some(("held", 250)));
    assert_eq!(records.entered_at("nobody"), None);
}

/// **`LOOM-loop`** / **`LOOM-guard`.** The time a way out waits is counted
/// from the record's own entry, not from the pass or from the epoch: two
/// records in one state, entered at different times, leave at different
/// passes.
#[tokio::test]
async fn looms_loop_each_record_waits_from_its_own_time_of_entry() {
    let mut records = RecordSet::new();
    records.insert("early".to_string(), parcel("shelved"), 1_000);
    records.insert("late".to_string(), parcel("shelved"), 1_030);
    let states = |records: &RecordSet<Parcel>| {
        ["early", "late"].map(|id| records.get(id).map(|parcel| parcel.state.clone()))
    };

    pass(&mut records, &[], 1_049).await;
    assert_eq!(
        states(&records).map(Option::unwrap_or_default),
        ["shelved", "shelved"]
    );

    pass(&mut records, &[], 1_050).await;
    assert_eq!(
        states(&records).map(Option::unwrap_or_default),
        ["held", "shelved"]
    );

    pass(&mut records, &[], 1_080).await;
    assert_eq!(
        states(&records).map(Option::unwrap_or_default),
        ["held", "held"]
    );
    assert_eq!(records.entered_at("early"), Some(1_050));
    assert_eq!(records.entered_at("late"), Some(1_080));
}

/// **`LOOM-loop`.** A move that is not committed is not an entry: a record
/// whose effect failed keeps its state and the time it entered it. Nor is a
/// change made to a record by hand.
#[tokio::test]
async fn looms_loop_time_of_entry_stays_when_a_move_is_not_committed() {
    let mut records = RecordSet::new();
    records.insert("p1".to_string(), parcel("stuck"), 100);

    let results = pass(&mut records, &[], 500).await;

    assert!(matches!(results.as_slice(), [WalkResult::Error { .. }]));
    assert_eq!(stands(&records), Some(("stuck", 100)));

    if let Some(held) = records.get_mut("p1") {
        held.state = "held".to_string();
    }
    assert_eq!(stands(&records), Some(("held", 100)));

    // The first record under an ID is the one kept, with its time.
    assert!(!records.insert("p1".to_string(), parcel("sorting"), 900));
    assert_eq!(stands(&records), Some(("held", 100)));
}

/// **`LOOM-entry`** / **`LOOM-loop`.** A record that arrives entered its
/// entry state at the time of the pass that placed it. An envelope about a
/// record already held places it again, and being placed is entering: the
/// time of entry is the later pass's.
#[tokio::test]
async fn looms_entry_placed_record_enters_at_the_time_of_the_pass() {
    let mut records = RecordSet::new();
    let first = [Sends(vec![envelope("p1", 10, &[])])];

    pass(&mut records, &first, 700).await;
    assert_eq!(stands(&records), Some(("held", 700)));

    // Polled again, the same envelope is not placed again.
    pass(&mut records, &[Sends(vec![envelope("p1", 10, &[])])], 800).await;
    assert_eq!(stands(&records), Some(("held", 700)));

    let about = [Sends(vec![envelope("p1::again", 20, &["p1"])])];
    pass(&mut records, &about, 900).await;
    assert_eq!(records.len(), 1);
    assert_eq!(stands(&records), Some(("held", 900)));
}

/// **`LOOM-loop`.** The time of entry is stored with the record: a record
/// set written to a file and read back holds each record with the time it
/// had, and a way out still waits from it.
#[tokio::test]
async fn looms_loop_time_of_entry_survives_the_record_set_being_stored() -> TestResult {
    let path = std::env::temp_dir().join(format!("loom-entered-{}.json", std::process::id()));
    let mut records = RecordSet::new();
    records.insert("p1".to_string(), parcel("sorting"), 100);
    pass(&mut records, &[], 4_000).await;
    assert_eq!(stands(&records), Some(("shelved", 4_000)));

    std::fs::write(&path, serde_json::to_vec(&records)?)?;
    drop(records);
    let read = std::fs::read(&path);
    std::fs::remove_file(&path)?;
    let mut reopened: RecordSet<Parcel> = serde_json::from_slice(&read?)?;

    assert_eq!(stands(&reopened), Some(("shelved", 4_000)));
    assert!(pass(&mut reopened, &[], 4_049).await.is_empty());
    assert_eq!(pass(&mut reopened, &[], 4_050).await.len(), 1);
    assert_eq!(stands(&reopened), Some(("held", 4_050)));
    Ok(())
}
