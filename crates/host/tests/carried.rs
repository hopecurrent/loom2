//! What a weave says its events carry of a record (decision 0039), said by
//! the host every place runs: the laptop's and the Worker's alike.
//!
//! A weave names fields of the record under `event` at its top, and every
//! event about a record carries those it has, in `data.record`, as the
//! record is when the event is said. A way out's `event` adds its name and
//! its own fields to the `moved` of that move. A weave with no `event` says
//! what it said before, byte for byte.

use std::error::Error;

use serde_json::{Value, json};
use stoe_engine::MemoryStore;
use stoe_engine::define::Weave;
use stoe_host::event::{LOG_KEEP, RECORD_KEEP};
use stoe_host::host::{End, Host, Ran, Told, placed, reasons};
use stoe_host::request::Request;
use stoe_host::serve::WeaveId;
use stoe_host::threading::Threading;

type TestResult = Result<(), Box<dyn Error>>;

type Hosted = Host<Value, MemoryStore<Value>>;

/// A weave that asks a model: `asking` takes the record the command
/// prints, and goes to `answered` when it completed; `once` runs a command
/// with no way out for a failure, so a record whose command fails there is
/// gone. `event`, when given, is written at the top, and `way` on the way
/// out to `answered`.
fn asking(event: Option<Value>, way: Option<Value>) -> String {
    let mut answered = json!({ "completed": "answered" });
    if let Some(way) = way {
        answered["event"] = way;
    }
    let mut weave = json!({
        "weavecode": 0.1,
        "start": "asking",
        "state": {
            "asking": { "take": "./ask", "move": [answered, { "failed": "stuck" }] },
            "once": { "run": "./once", "move": [{ "completed": "answered" }] },
            "answered": {},
            "stuck": {}
        }
    });
    if let Some(event) = event {
        weave["event"] = event;
    }
    weave.to_string()
}

/// The host of `weave`, called `asking`, with one adapter that takes every
/// event.
fn host(weave: &str) -> Result<Hosted, Box<dyn Error>> {
    let adapters = Threading::from_json(
        &json!({ "adapters": [{ "url": "https://adapter.test/events" }] }).to_string(),
    )?
    .adapters;
    let told = Told {
        weave: WeaveId::of("asking", weave.as_bytes()),
        token: None,
        adapters,
        log_keep: LOG_KEEP,
    };
    let parts = Weave::from_json(weave)?
        .parts::<Value, ()>("asking")
        .map_err(reasons)?;
    Ok(Host::new(
        placed(parts, "https://stoe.test")?,
        MemoryStore::new(),
        told,
    ))
}

/// `POST /records` of `record` with the key `key`, sent to `state` when
/// one is named.
fn post(key: &str, record: &Value, state: Option<&str>) -> Request {
    let mut request = Request::post("/records", record.to_string());
    request.idempotency_key = Some(format!("\"{key}\""));
    request.query = state.map(|state| format!("state={state}"));
    request
}

/// A command that exited with `status` and printed `stdout`.
fn ran(status: i32, stdout: &Value) -> Ran {
    Ran {
        end: End::Status(status),
        stdout: stdout.to_string().into_bytes(),
        stderr: Vec::new(),
        timed_out: false,
    }
}

/// The record asked about: a repository and an issue, and a field no
/// weave here names.
fn question() -> Value {
    json!({ "repo": "a/b", "issue": 7, "secret": "not carried" })
}

/// What the model's command prints: the record, with the model and what
/// the call used.
fn answer() -> Value {
    json!({ "repo": "a/b", "issue": 7, "secret": "not carried",
            "model": "m", "usage": { "in": 4100 } })
}

/// Every event `host` says of one run: a question posted and answered, a
/// post refused, and a record whose command failed in `once`, gone. Each
/// event's body, as an adapter is posted it.
fn said(host: &mut Hosted) -> Vec<String> {
    host.fetch(&post("q", &question(), None), 1_000);
    let asked = host.commands();
    for started in &asked {
        let (kept, _) = host.command_ended(started.number, &ran(0, &answer()), 2_000);
        assert_eq!(kept, Ok(()));
    }
    host.fetch(&post("r", &question(), Some("nowhere")), 3_000);
    host.fetch(&post("g", &question(), Some("once")), 4_000);
    for started in host.commands() {
        let (kept, _) = host.command_ended(started.number, &ran(1, &json!({})), 5_000);
        assert_eq!(kept, Ok(()));
    }
    host.deliveries()
        .into_iter()
        .map(|delivery| delivery.body)
        .collect()
}

/// Decision 0039, point 8. A weave with no `event` says each event exactly
/// as before: these are the bodies the host said before decision 0039 was
/// built, byte for byte.
#[test]
fn decision_0039_a_weave_with_no_event_says_what_it_said() -> TestResult {
    let mut host = host(&asking(None, None))?;
    let bodies = said(&mut host);
    let expected = [
        r#"{"specversion":"1.0","id":"1000-0","source":"asking","type":"stoelzl.record.posted","time":"1970-01-01T00:00:01.000Z","subject":"1","data":{"to":"asking","reason":"Posted"}}"#,
        r#"{"specversion":"1.0","id":"1000-1","source":"asking","type":"stoelzl.command.started","time":"1970-01-01T00:00:01.000Z","subject":"1","data":{"from":"asking","command":"./ask"}}"#,
        r#"{"specversion":"1.0","id":"1000-2","source":"asking","type":"stoelzl.command.ended","time":"1970-01-01T00:00:02.000Z","subject":"1","data":{"from":"asking","command":"./ask","exit":0,"stderr":"","duration_ms":1000}}"#,
        r#"{"specversion":"1.0","id":"1000-3","source":"asking","type":"stoelzl.record.moved","time":"1970-01-01T00:00:02.000Z","subject":"1","data":{"from":"asking","to":"answered","reason":"Completed"}}"#,
        r#"{"specversion":"1.0","id":"1000-4","source":"asking","type":"stoelzl.record.refused","time":"1970-01-01T00:00:03.000Z","subject":"r","data":{"reason":"Refused","message":"\"nowhere\" is not a state the stoe has"}}"#,
        r#"{"specversion":"1.0","id":"1000-5","source":"asking","type":"stoelzl.record.posted","time":"1970-01-01T00:00:04.000Z","subject":"2","data":{"to":"once","reason":"Posted"}}"#,
        r#"{"specversion":"1.0","id":"1000-6","source":"asking","type":"stoelzl.command.started","time":"1970-01-01T00:00:04.000Z","subject":"2","data":{"from":"once","command":"./once"}}"#,
        r#"{"specversion":"1.0","id":"1000-7","source":"asking","type":"stoelzl.command.ended","time":"1970-01-01T00:00:05.000Z","subject":"2","data":{"from":"once","command":"./once","exit":1,"stderr":"","duration_ms":1000}}"#,
        r#"{"specversion":"1.0","id":"1000-8","source":"asking","type":"stoelzl.record.gone","time":"1970-01-01T00:00:05.000Z","subject":"2","data":{"from":"once","reason":"Gone"}}"#,
    ];
    assert_eq!(bodies, expected);
    Ok(())
}

/// Decision 0039, points 4, 6, 7, 9, 10 and 11. Every event about a record
/// carries the fields the weave names, as the record is when it is said:
/// `posted` and `started` as it was posted, `ended`, `moved` and `gone` after
/// a `take`. `refused` carries them from what was posted. The way out's
/// `event` adds its name and its own fields to that move's `moved`, and to
/// nothing else. A field not named is not carried; a field named that the
/// record has not is left out. No seventh type is said.
#[test]
fn decision_0039_every_event_carries_the_named_fields() -> TestResult {
    let weave = asking(
        Some(json!({ "fields": ["repo", "issue", "absent"] })),
        Some(json!({ "name": "model-answered", "fields": ["model", "usage"] })),
    );
    let mut host = host(&weave)?;
    let events: Vec<Value> = said(&mut host)
        .iter()
        .map(|body| serde_json::from_str(body))
        .collect::<Result<_, _>>()?;
    let named = json!({ "repo": "a/b", "issue": 7 });
    let types: Vec<&str> = events
        .iter()
        .filter_map(|event| event["type"].as_str())
        .collect();
    assert_eq!(
        types,
        [
            "stoelzl.record.posted",
            "stoelzl.command.started",
            "stoelzl.command.ended",
            "stoelzl.record.moved",
            "stoelzl.record.refused",
            "stoelzl.record.posted",
            "stoelzl.command.started",
            "stoelzl.command.ended",
            "stoelzl.record.gone",
        ]
    );
    for (index, event) in events.iter().enumerate() {
        let data = &event["data"];
        if index == 3 {
            assert_eq!(
                data,
                &json!({ "from": "asking", "to": "answered", "reason": "Completed",
                         "event": "model-answered",
                         "record": { "repo": "a/b", "issue": 7,
                                     "model": "m", "usage": { "in": 4100 } } })
            );
        } else {
            assert_eq!(data["record"], named, "{event}");
            assert!(data.get("event").is_none(), "{event}");
        }
        assert!(data.get("record_cut").is_none(), "{event}");
    }
    Ok(())
}

/// Decision 0039, point 9. A record with none of the fields named carries
/// no `record`: it is left out, not written empty.
#[test]
fn decision_0039_nothing_named_that_the_record_has_carries_nothing() -> TestResult {
    let mut host = host(&asking(Some(json!({ "fields": ["absent"] })), None))?;
    host.fetch(&post("q", &question(), None), 1_000);
    for delivery in host.deliveries() {
        let event: Value = serde_json::from_str(&delivery.body)?;
        assert!(event["data"].get("record").is_none(), "{event}");
    }
    Ok(())
}

/// Decision 0039, point 15. The named fields, written as JSON, are carried
/// up to 16 KiB for one event; past it `record` is left out of that event,
/// `data` says `"record_cut": true`, and the record itself is not touched.
#[test]
fn decision_0039_point_15_past_16_kib_the_record_is_cut() -> TestResult {
    let mut host = host(&asking(Some(json!({ "fields": ["text"] })), None))?;
    // `{"text":"…"}` is eleven bytes and the text.
    let fits = "x".repeat(RECORD_KEEP - 11);
    let over = "x".repeat(RECORD_KEEP - 10);
    host.fetch(
        &post("a", &json!({ "text": fits }), Some("answered")),
        1_000,
    );
    host.fetch(
        &post("b", &json!({ "text": over }), Some("answered")),
        1_000,
    );
    let events: Vec<Value> = host
        .deliveries()
        .iter()
        .map(|delivery| serde_json::from_str(&delivery.body))
        .collect::<Result<_, _>>()?;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["data"]["record"]["text"], fits);
    assert!(events[0]["data"].get("record_cut").is_none());
    assert!(events[1]["data"].get("record").is_none());
    assert_eq!(events[1]["data"]["record_cut"], true);
    let (held, _) = host.fetch(&Request::get("/held"), 2_000);
    let held: Value = serde_json::from_str(&held.body)?;
    let texts: Vec<usize> = held
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|record| record["record"]["text"].as_str().map(str::len))
        .collect();
    assert_eq!(texts, [fits.len(), over.len()]);
    Ok(())
}
