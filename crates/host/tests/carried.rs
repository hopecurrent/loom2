//! What a weave says of its records (decisions 0039 and 0046), said by the
//! host every place runs: the laptop's and the Worker's alike.
//!
//! A weave names fields of the record under `says.trace`, and every event
//! of the trace carries those it has, in `data.record`, as the record is
//! when the event is said. A way out's `say` is said as its own event,
//! `stol.record.said`, just after the `moved` of that move, with the fields
//! `says` defines for its name and no others. A weave with no `says` says
//! what it said before decision 0039, byte for byte.

use std::error::Error;

use serde_json::{Value, json};
use stol_engine::MemoryStore;
use stol_engine::define::Weave;
use stol_host::event::{LOG_KEEP, RECORD_KEEP};
use stol_host::host::{End, Host, Ran, Told, placed, reasons};
use stol_host::request::Request;
use stol_host::serve::WeaveId;
use stol_host::threading::Threading;

type TestResult = Result<(), Box<dyn Error>>;

type Hosted = Host<Value, MemoryStore<Value>>;

/// A weave that asks a model: `asking` takes the record the command
/// prints, and goes to `answered` when it completed; `once` runs a command
/// with no way out for a failure, so a record whose command fails there is
/// gone. `trace`, when given, is written as `says.trace`; `say`, a name
/// and its fields, is defined under `says` and said by the way out to
/// `answered`.
fn asking(trace: Option<Value>, say: Option<(&str, Value)>) -> String {
    let mut answered = json!({ "completed": "answered" });
    let mut says = serde_json::Map::new();
    if let Some(trace) = trace {
        says.insert("trace".to_string(), trace);
    }
    if let Some((name, fields)) = say {
        answered["say"] = json!(name);
        says.insert(name.to_string(), fields);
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
    if !says.is_empty() {
        weave["says"] = Value::Object(says);
    }
    weave.to_string()
}

/// The host of `weave`, called `asking`, with one adapter that hears the
/// trace and each name the weaves here say.
fn host(weave: &str) -> Result<Hosted, Box<dyn Error>> {
    let adapters = Threading::from_json(
        &json!({ "adapters": [{ "url": "https://adapter.test/events", "hears": ["trace", "answered", "refused"] }] }).to_string(),
    )?
    .adapters;
    let told = Told {
        weave: WeaveId::of("asking", weave.as_bytes()),
        written: Some(weave.to_string()),
        token: None,
        adapters,
        log_keep: LOG_KEEP,
    };
    let parts = Weave::from_json(weave)?
        .parts::<Value, ()>("asking")
        .map_err(reasons)?;
    Ok(Host::new(
        placed(parts, "https://stol.test")?,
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

/// **`STOL-carry`.** Decision 0039, point 8, and decision 0046, point 11. A
/// weave with no `says` says each event exactly as before: these are the
/// bodies the host said before decision 0039 was built, byte for byte.
#[test]
fn stol_carry_a_weave_with_no_says_says_what_it_said() -> TestResult {
    let mut host = host(&asking(None, None))?;
    let bodies = said(&mut host);
    let expected = [
        r#"{"specversion":"1.0","id":"1000-0","source":"asking","type":"stol.record.posted","time":"1970-01-01T00:00:01.000Z","subject":"1","data":{"to":"asking","reason":"Posted"}}"#,
        r#"{"specversion":"1.0","id":"1000-1","source":"asking","type":"stol.command.started","time":"1970-01-01T00:00:01.000Z","subject":"1","data":{"from":"asking","command":"./ask"}}"#,
        r#"{"specversion":"1.0","id":"1000-2","source":"asking","type":"stol.command.ended","time":"1970-01-01T00:00:02.000Z","subject":"1","data":{"from":"asking","command":"./ask","exit":0,"stderr":"","duration_ms":1000}}"#,
        r#"{"specversion":"1.0","id":"1000-3","source":"asking","type":"stol.record.moved","time":"1970-01-01T00:00:02.000Z","subject":"1","data":{"from":"asking","to":"answered","reason":"Completed"}}"#,
        r#"{"specversion":"1.0","id":"1000-4","source":"asking","type":"stol.record.refused","time":"1970-01-01T00:00:03.000Z","subject":"r","data":{"reason":"Refused","message":"\"nowhere\" is not a state the stol has"}}"#,
        r#"{"specversion":"1.0","id":"1000-5","source":"asking","type":"stol.record.posted","time":"1970-01-01T00:00:04.000Z","subject":"2","data":{"to":"once","reason":"Posted"}}"#,
        r#"{"specversion":"1.0","id":"1000-6","source":"asking","type":"stol.command.started","time":"1970-01-01T00:00:04.000Z","subject":"2","data":{"from":"once","command":"./once"}}"#,
        r#"{"specversion":"1.0","id":"1000-7","source":"asking","type":"stol.command.ended","time":"1970-01-01T00:00:05.000Z","subject":"2","data":{"from":"once","command":"./once","exit":1,"stderr":"","duration_ms":1000}}"#,
        r#"{"specversion":"1.0","id":"1000-8","source":"asking","type":"stol.record.gone","time":"1970-01-01T00:00:05.000Z","subject":"2","data":{"from":"once","reason":"Gone"}}"#,
    ];
    assert_eq!(bodies, expected);
    Ok(())
}

/// **`STOL-carry`** / **`STOL-say`.** Decision 0039, points 4, 7, 10 and
/// 11, and decision 0046, points 9 and 10. Every event of the trace carries
/// the fields `says.trace` names, as the record is when it is said:
/// `posted` and `started` as it was posted, `ended`, `moved` and `gone`
/// after a `take`. `refused` carries them from what was posted. The way
/// out's `say` is said as `stol.record.said` just after that move's
/// `moved`, with its name and its own fields, and only those; the `moved`
/// carries no name. A field not named is not carried; a field named that
/// the record has not is left out.
#[test]
fn stol_say_every_event_carries_what_says_names() -> TestResult {
    let weave = asking(
        Some(json!(["repo", "issue", "absent"])),
        Some(("answered", json!(["model", "usage"]))),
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
            "stol.record.posted",
            "stol.command.started",
            "stol.command.ended",
            "stol.record.moved",
            "stol.record.said",
            "stol.record.refused",
            "stol.record.posted",
            "stol.command.started",
            "stol.command.ended",
            "stol.record.gone",
        ]
    );
    for (index, event) in events.iter().enumerate() {
        let data = &event["data"];
        if index == 4 {
            assert_eq!(
                data,
                &json!({ "from": "asking", "to": "answered", "say": "answered",
                         "record": { "model": "m", "usage": { "in": 4100 } } })
            );
        } else {
            assert_eq!(data["record"], named, "{event}");
            assert!(data.get("say").is_none(), "{event}");
        }
        assert!(data.get("event").is_none(), "{event}");
        assert!(data.get("record_cut").is_none(), "{event}");
    }
    Ok(())
}

/// **`STOL-carry`.** Decision 0039, point 9. A record with none of the
/// fields named carries no `record`: it is left out, not written empty.
#[test]
fn stol_carry_nothing_named_that_the_record_has_carries_nothing() -> TestResult {
    let mut host = host(&asking(Some(json!(["absent"])), None))?;
    host.fetch(&post("q", &question(), None), 1_000);
    for delivery in host.deliveries() {
        let event: Value = serde_json::from_str(&delivery.body)?;
        assert!(event["data"].get("record").is_none(), "{event}");
    }
    Ok(())
}

/// **`STOL-carry`.** Decision 0039, point 15. The named fields, written as
/// JSON, are carried up to 16 KiB for one event; past it `record` is left
/// out of that event, `data` says `"record_cut": true`, and the record
/// itself is not touched.
#[test]
fn stol_carry_past_16_kib_the_record_is_cut() -> TestResult {
    let mut host = host(&asking(Some(json!(["text"])), None))?;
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
    let (held, _) = host.fetch(&Request::get("/records"), 2_000);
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

/// The weave decision 0046, point 5, writes, as it writes it.
const DECISION_0046: &str = r#"{
  "weavecode": 0.1,
  "says": { "answered": ["model", "usage"], "refused": ["reason"] },
  "start": "asking",
  "state": {
    "asking": {
      "take": "ask",
      "move": [
        { "completed": "done",   "say": "answered" },
        { "failed":    "broken", "say": "refused" }
      ]
    },
    "done": {}, "broken": {}
  }
}"#;

/// **`STOL-say`.** Decision 0046, point 5. The weave the decision writes is
/// read and built. A record whose `take` completed is said `answered`,
/// with the model and what it used; one whose `take` failed is said
/// `refused`, with the reason it holds. Each is said once, just after its
/// `moved`, and nothing else is said of it.
#[test]
fn stol_say_the_weave_of_decision_0046_says_answered_and_refused() -> TestResult {
    let mut host = host(DECISION_0046)?;
    host.fetch(&post("a", &question(), None), 1_000);
    let refusal = json!({ "repo": "a/b", "issue": 8, "reason": "no model" });
    host.fetch(&post("b", &refusal, None), 1_000);
    let commands = host.commands();
    let (first, second) = (commands.first(), commands.get(1));
    let (Some(first), Some(second)) = (first, second) else {
        return Err("two commands were not started".into());
    };
    let (kept, _) = host.command_ended(first.number, &ran(0, &answer()), 2_000);
    assert_eq!(kept, Ok(()));
    let (kept, _) = host.command_ended(second.number, &ran(1, &json!({})), 3_000);
    assert_eq!(kept, Ok(()));
    let events: Vec<Value> = host
        .deliveries()
        .iter()
        .map(|delivery| serde_json::from_str(&delivery.body))
        .collect::<Result<_, _>>()?;
    let said: Vec<&Value> = events
        .iter()
        .filter(|event| event["type"] == "stol.record.said")
        .collect();
    assert_eq!(said.len(), 2, "{events:?}");
    assert_eq!(said[0]["subject"], "1");
    assert_eq!(
        said[0]["data"],
        json!({ "from": "asking", "to": "done", "say": "answered",
                "record": { "model": "m", "usage": { "in": 4100 } } })
    );
    assert_eq!(said[1]["subject"], "2");
    assert_eq!(
        said[1]["data"],
        json!({ "from": "asking", "to": "broken", "say": "refused",
                "record": { "reason": "no model" } })
    );
    let types: Vec<&str> = events
        .iter()
        .filter_map(|event| event["type"].as_str())
        .collect();
    let moved = types.iter().position(|kind| *kind == "stol.record.moved");
    let first_said = types.iter().position(|kind| *kind == "stol.record.said");
    assert_eq!(moved.map(|at| at + 1), first_said, "{types:?}");
    Ok(())
}
