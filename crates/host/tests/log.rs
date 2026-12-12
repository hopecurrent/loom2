//! A record's log as a host serves it (decisions 0024 and 0025, points 7
//! and 8): with the record at `GET /records/{id}`, and not at `GET /records`.

use serde_json::{Value, json};
use stol_core::{Exited, Transition};
use stol_engine::construct::{Stol, StolParts};
use stol_engine::define::Weave;
use stol_engine::record::Entry;
use stol_engine::step::Ending;
use stol_engine::{Arrival, Command, Ended, Engine, Line, MemoryStore, Verb};
use stol_host::serve::{self, Reply, WithLog};

type MemoryEngine = Engine<Value, MemoryStore<Value>>;

/// A change is queued, and goes at once to `checking`, which runs `line`:
/// passed, it lands; failed, it is queued again.
fn checking(line: Line) -> Result<MemoryEngine, String> {
    checking_by(
        line,
        &[(Exited::Completed, "landing"), (Exited::Failed, "queued")],
    )
}

/// As [`checking`], with only the ways out of `checking` in `ways`.
#[rustfmt::skip]
fn checking_by(line: Line, ways: &[(Exited, &str)]) -> Result<MemoryEngine, String> {
    let mut parts: StolParts<Value> = Weave::new()
        .start("queued")
        .state("queued")
            .go("checking")
        .state("checking")
        .state("landing")
        .parts("checks")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://checks.test".to_string();
    parts.commands.push(Command {
        state: "checking".to_string(),
        verb: Verb::Run,
        line,
    });
    for (exited, to) in ways {
        parts.table.push(after(*exited, to));
    }
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    Ok(Engine::new(stol, MemoryStore::new()))
}

/// A way out of `checking` to `to` after its command ended as `exited`.
fn after(exited: Exited, to: &str) -> Transition<Value> {
    Transition {
        from: "checking".to_string(),
        event: format!("checking->{to}"),
        guard: None,
        to: to.to_string(),
        exited: Some(exited),
        timeout: false,
    }
}

/// [`checking`] running `./check`, with a change posted at 10: held as
/// `1`, in `checking`, its command 1.
fn posted() -> Result<MemoryEngine, String> {
    let mut engine = checking("./check".into())?;
    engine
        .step(&[Arrival::handed(json!({ "sha": "abc" }))], &[], 10)
        .map_err(|error| error.to_string())?;
    Ok(engine)
}

/// Command 1 ended as `exited`, the host saying `ending` of it.
fn ended(exited: Exited, ending: Ending) -> Ended {
    Ended {
        number: 1,
        exited,
        printed: Vec::new(),
        ending,
    }
}

/// The log of the record held as `1`.
fn log(engine: &MemoryEngine) -> Vec<Entry> {
    engine
        .store()
        .get("1")
        .map(|held| held.log.clone())
        .unwrap_or_default()
}

/// Decision 0025, points 7 and 8. `GET /records/{id}` serves one record
/// with its log, `{"id", "state", "since", "log", "record"}`, each entry's
/// time written as `since` is, and no `state` written into the record.
/// `GET /records` serves no log. A record not held is a 404.
#[test]
fn one_record_is_served_with_its_log_and_held_serves_none() -> Result<(), String> {
    let engine = posted()?;

    let one = serve::record(&engine, "1").map_err(|error| error.to_string())?;
    let reply = Reply::record("1", Ok::<_, String>(one));
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.body,
        json!({
            "id": "1",
            "state": "checking",
            "since": "1970-01-01T00:00:00.010Z",
            "log": [
                { "at": "1970-01-01T00:00:00.010Z", "to": "queued", "reason": "Posted" },
                {
                    "at": "1970-01-01T00:00:00.010Z",
                    "from": "queued",
                    "to": "checking",
                    "reason": "Otherwise",
                },
            ],
            "record": { "sha": "abc" },
        })
    );
    let read: WithLog = serde_json::from_value(reply.body).map_err(|error| error.to_string())?;
    assert_eq!(read.log.len(), 2);

    let held = serve::held(&engine, None).map_err(|error| error.to_string())?;
    let held = serde_json::to_value(held).map_err(|error| error.to_string())?;
    assert_eq!(held.pointer("/0/log"), None);

    let none = serve::record(&engine, "2").map_err(|error| error.to_string())?;
    assert_eq!(none, None);
    let reply = Reply::record("2", Ok::<_, String>(none));
    assert_eq!(reply.status, 404);
    assert_eq!(
        reply.body,
        json!({ "error": "no record is held under \"2\"" })
    );
    let failed = Reply::record("1", Err::<Option<WithLog>, _>("record store: down"));
    assert_eq!(failed.status, 500);
    assert_eq!(failed.body, json!({ "error": "record store: down" }));
    Ok(())
}

/// Decision 0024, "the log goes when the record goes": a record whose
/// command ended with no way out open is let go, and nothing of it, its
/// log included, is served.
#[test]
fn a_record_let_go_takes_its_log_with_it() -> Result<(), String> {
    let mut engine = checking_by("./check".into(), &[(Exited::Completed, "landing")])?;
    engine
        .step(&[Arrival::handed(json!({}))], &[], 10)
        .map_err(|error| error.to_string())?;
    assert_eq!(log(&engine).len(), 2);

    let stepped = engine
        .step(&[], &[ended(Exited::Failed, Ending::default())], 20)
        .map_err(|error| error.to_string())?;

    assert_eq!(stepped.gone.len(), 1);
    assert!(log(&engine).is_empty());
    let served = serve::record(&engine, "1").map_err(|error| error.to_string())?;
    assert_eq!(served, None);
    Ok(())
}
