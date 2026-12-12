//! A stol's records as REST (decision 0044): the list and its filter, a
//! patch that changes fields and lets the weave move the record, a delete,
//! and the weave itself, each asked of the host alone.

#[path = "support/contract.rs"]
mod contract;

use std::error::Error;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use stol_engine::define::Weave;
use stol_engine::{MemoryStore, Store};
use stol_host::event::LOG_KEEP;
use stol_host::host::{End, Host, Ran, Told, placed, reasons};
use stol_host::keep::Keep;
use stol_host::request::{Request, Response};
use stol_host::serve::WeaveId;
use stol_host::threading::Adapter;

use contract::{Breaker, Flaky};

type TestResult = Result<(), Box<dyn Error>>;

/// A question waits in `asking`, a state with no command, until it has an
/// `answer`; then it is told, by a command, and is done.
const ASKING: &str = r#"{
  "weavecode": 0.1,
  "start": "asking",
  "state": {
    "asking": { "move": [{ "when": { "ne": ["answer", null] }, "go": "answered" }] },
    "answered": { "run": "tell", "move": [{ "completed": "told" }] },
    "told": {}
  }
}"#;

/// The host of [`ASKING`] over `store`, with one adapter that takes every
/// event, holding records read as `R`.
fn host_over<R, S>(store: S) -> Result<Host<R, S>, Box<dyn Error>>
where
    R: Serialize + for<'de> Deserialize<'de> + 'static,
    S: Keep<R>,
{
    let parts = Weave::from_json(ASKING)?
        .parts::<R, ()>("asking")
        .map_err(reasons)?;
    let adapter: Adapter =
        serde_json::from_value(json!({ "url": "https://events.test", "hears": ["trace"] }))?;
    let told = Told {
        weave: WeaveId::of("asking", ASKING.as_bytes()),
        written: Some(ASKING.to_string()),
        token: None,
        adapters: vec![adapter],
        log_keep: LOG_KEEP,
    };
    Ok(Host::new(
        placed(parts, "https://asking.test")?,
        store,
        told,
    ))
}

fn host() -> Result<Host<Value, MemoryStore<Value>>, Box<dyn Error>> {
    host_over(MemoryStore::new())
}

/// Send `request` at `now`, and say its status and its body as JSON,
/// `null` when it has none.
fn ask<R, S>(host: &mut Host<R, S>, request: &Request, now: u64) -> (u16, Value)
where
    R: Serialize + for<'de> Deserialize<'de>,
    S: Keep<R>,
{
    let (response, _) = host.fetch(request, now);
    let body = serde_json::from_str(&response.body).unwrap_or(Value::Null);
    (response.status, body)
}

fn post(record: &Value) -> Request {
    Request::post("/records", record.to_string())
}

fn patch(id: &str, patch: &Value) -> Request {
    Request::patch(&format!("/records/{id}"), patch.to_string())
}

/// Each event said since last asked: its type, and its `data`.
fn events<R, S>(host: &mut Host<R, S>) -> Result<Vec<(String, Value)>, Box<dyn Error>>
where
    R: Serialize + for<'de> Deserialize<'de>,
    S: Keep<R>,
{
    let mut said = Vec::new();
    for delivery in host.deliveries() {
        let event: Value = serde_json::from_str(&delivery.body)?;
        let kind = event["type"].as_str().unwrap_or_default().to_string();
        said.push((kind, event["data"].clone()));
    }
    Ok(said)
}

/// Exit 0, nothing printed.
fn completed() -> Ran {
    Ran {
        end: End::Status(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out: false,
    }
}

/// **`STOL-http-held`** (decision 0044). `GET /records` is every record
/// held; with `?state=` only those in that state, and a state the weave
/// does not have is refused as a post sent to it is, with no event said.
#[test]
fn stol_http_held_records_are_listed_whole_or_by_state() -> TestResult {
    let mut host = host()?;
    ask(&mut host, &post(&json!({ "q": "one" })), 1_000);
    ask(&mut host, &post(&json!({ "q": "two", "answer": 2 })), 1_000);
    host.deliveries();

    let (status, every) = ask(&mut host, &Request::get("/records"), 2_000);
    assert_eq!(status, 200);
    assert_eq!(
        every,
        json!([
            { "id": "1", "state": "asking", "since": "1970-01-01T00:00:01.000Z", "record": { "q": "one" } },
            { "id": "2", "state": "answered", "since": "1970-01-01T00:00:01.000Z", "record": { "q": "two", "answer": 2 } },
        ])
    );
    let (_, asking) = ask(&mut host, &Request::get("/records?state=asking"), 2_000);
    assert_eq!(asking, json!([every[0]]));
    let (_, told) = ask(&mut host, &Request::get("/records?state=told"), 2_000);
    assert_eq!(told, json!([]));

    let (status, refused) = ask(&mut host, &Request::get("/records?state=nowhere"), 2_000);
    assert_eq!(status, 422);
    assert_eq!(
        refused,
        json!({ "error": "\"nowhere\" is not a state the stol has" })
    );
    assert!(events(&mut host)?.is_empty());
    assert_eq!(ask(&mut host, &Request::get("/held"), 2_000).0, 404);
    Ok(())
}

/// **`STOL-patch`** (decision 0044). A record waits in a state with no
/// command; a patch that sets the field its way out reads moves it, by
/// that way out, and the command of the state it enters is started with
/// the record as patched. The reply is the record with its log, which
/// holds the patch and the move. A patch is a step.
#[test]
fn stol_patch_a_field_set_opens_a_way_out() -> TestResult {
    let mut host = host()?;
    ask(&mut host, &post(&json!({ "q": "one" })), 1_000);
    host.deliveries();
    let steps = host.steps();

    let (status, record) = ask(&mut host, &patch("1", &json!({ "answer": 42 })), 5_000);

    assert_eq!(status, 200);
    assert_eq!(
        record,
        json!({
            "id": "1",
            "state": "answered",
            "since": "1970-01-01T00:00:05.000Z",
            "log": [
                { "at": "1970-01-01T00:00:01.000Z", "to": "asking", "reason": "Posted" },
                { "at": "1970-01-01T00:00:05.000Z", "to": "asking", "reason": "Patched" },
                { "at": "1970-01-01T00:00:05.000Z", "from": "asking", "to": "answered", "reason": "When" },
            ],
            "record": { "q": "one", "answer": 42 },
        })
    );
    assert_eq!(host.steps(), steps + 1);
    assert_eq!(
        events(&mut host)?,
        [
            (
                "stol.record.moved".to_string(),
                json!({ "from": "asking", "to": "answered", "reason": "When" })
            ),
            (
                "stol.command.started".to_string(),
                json!({ "from": "answered", "command": "tell" })
            ),
        ]
    );
    let commands = host.commands();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].record, json!({ "q": "one", "answer": 42 }));
    Ok(())
}

/// **`STOL-patch`.** A patch is a JSON Merge Patch (RFC 7396): a field
/// given is set, one given as `null` is removed, an object is laid over
/// the object there. It never sets the state: `state` is a field of the
/// record like any other. A record no way out opens for stays, patched,
/// and the patch is in its log.
#[test]
fn stol_patch_is_a_merge_patch_and_never_sets_the_state() -> TestResult {
    let mut host = host()?;
    let asked = json!({ "q": "one", "by": { "name": "ada", "team": "x" }, "draft": true });
    ask(&mut host, &post(&asked), 1_000);
    host.deliveries();

    let change = json!({ "draft": null, "by": { "team": null, "role": "lead" }, "state": "told" });
    let (status, record) = ask(&mut host, &patch("1", &change), 2_000);

    assert_eq!(status, 200);
    assert_eq!(record["state"], "asking");
    assert_eq!(record["since"], "1970-01-01T00:00:01.000Z");
    assert_eq!(
        record["record"],
        json!({ "q": "one", "by": { "name": "ada", "role": "lead" }, "state": "told" })
    );
    assert_eq!(record["log"][1]["reason"], "Patched");
    assert_eq!(record["log"].as_array().map(Vec::len), Some(2));
    assert!(events(&mut host)?.is_empty());
    assert!(host.commands().is_empty());
    Ok(())
}

/// **`STOL-patch`.** A patch is refused, and nothing changes: a body that
/// is not a JSON object, 400; a record not held, 404, as a `GET` of it;
/// a record whose state's command is running, 409.
#[test]
fn stol_patch_is_refused_with_nothing_changed() -> TestResult {
    let mut host = host()?;
    ask(&mut host, &post(&json!({ "q": "one", "answer": 1 })), 1_000);
    let steps = host.steps();

    for (body, kind) in [(json!([1]), "an array"), (json!(null), "null")] {
        let (status, refused) = ask(&mut host, &patch("1", &body), 2_000);
        assert_eq!(status, 400);
        let words = format!("the body is the patch, and a patch is a JSON object, not {kind}");
        assert_eq!(refused, json!({ "error": words }));
    }
    for kind in [json!(true), json!(1), json!("x")] {
        assert_eq!(ask(&mut host, &patch("1", &kind), 2_000).0, 400);
    }
    let (status, refused) = ask(&mut host, &patch("9", &json!({})), 2_000);
    assert_eq!(status, 404);
    assert_eq!(refused, json!({ "error": "no record is held under \"9\"" }));

    let (status, refused) = ask(&mut host, &patch("1", &json!({ "answer": 2 })), 2_000);
    assert_eq!(status, 409);
    assert_eq!(
        refused,
        json!({ "error": "the command of \"answered\" is running for record \"1\": it was handed the record as it was" })
    );
    let (_, record) = ask(&mut host, &Request::get("/records/1"), 2_000);
    assert_eq!(record["record"], json!({ "q": "one", "answer": 1 }));
    assert_eq!(host.steps(), steps);
    Ok(())
}

/// A question whose answer is a number.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Question {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<u64>,
}

/// **`STOL-patch`.** A record that, patched, is not one this stol can
/// read is refused, 400, and is as it was.
#[test]
fn stol_patch_that_makes_a_record_unreadable_is_refused() -> TestResult {
    let mut host: Host<Question, _> = host_over(MemoryStore::new())?;
    ask(&mut host, &post(&json!({})), 1_000);

    let (status, refused) = ask(&mut host, &patch("1", &json!({ "answer": "x" })), 2_000);

    assert_eq!(status, 400);
    let words = refused["error"].as_str().unwrap_or_default();
    assert!(
        words.starts_with("the record is not one this stol can read"),
        "{words}"
    );
    let (_, record) = ask(&mut host, &Request::get("/records/1"), 2_000);
    assert_eq!(record["record"], json!({}));
    assert_eq!(record["log"].as_array().map(Vec::len), Some(1));
    Ok(())
}

/// **`STOL-delete`** (decision 0044). A record deleted is no longer held:
/// 204, then 404. It is said gone with the reason `Deleted`, which tells
/// it from a record let go, and the log's line says so. One not held is
/// refused as a `GET` of it is.
#[test]
fn stol_delete_a_record_is_gone_and_said_deleted() -> TestResult {
    let mut host = host()?;
    ask(&mut host, &post(&json!({ "q": "one" })), 1_000);
    host.deliveries();
    host.log();

    let (response, _) = host.fetch(&Request::delete("/records/1"), 2_000);
    assert_eq!(response, Response::empty(204, None));

    assert_eq!(
        events(&mut host)?,
        [(
            "stol.record.gone".to_string(),
            json!({ "from": "asking", "reason": "Deleted" })
        )]
    );
    assert_eq!(
        host.log(),
        ["stol: a record in \"asking\" was deleted and is gone"]
    );
    assert!(host.stops().is_empty());
    assert_eq!(ask(&mut host, &Request::get("/records/1"), 2_000).0, 404);
    assert_eq!(
        ask(&mut host, &Request::get("/records"), 2_000).1,
        json!([])
    );
    let (status, refused) = ask(&mut host, &Request::delete("/records/1"), 2_000);
    assert_eq!(status, 404);
    assert_eq!(refused, json!({ "error": "no record is held under \"1\"" }));
    Ok(())
}

/// **`STOL-delete`.** A record whose state's command is running is deleted
/// at once all the same. The host says to stop the command, by its number;
/// its ending, said afterwards, is taken, moves nothing, and is not said.
#[test]
fn stol_delete_while_a_command_runs_drops_its_ending() -> TestResult {
    let mut host = host()?;
    ask(&mut host, &post(&json!({ "q": "one", "answer": 1 })), 1_000);
    let commands = host.commands();
    let number = commands.first().ok_or("no command started")?.number;
    host.deliveries();

    let (response, _) = host.fetch(&Request::delete("/records/1"), 2_000);

    assert_eq!(response.status, 204);
    assert_eq!(host.stops(), [number]);
    assert!(host.stops().is_empty());
    assert_eq!(
        events(&mut host)?,
        [(
            "stol.record.gone".to_string(),
            json!({ "from": "answered", "reason": "Deleted" })
        )]
    );

    let (kept, wake) = host.command_ended(number, &completed(), 3_000);
    assert_eq!((kept, wake), (Ok(()), None));
    assert!(events(&mut host)?.is_empty());
    assert!(host.commands().is_empty());
    assert_eq!(host.store().next_wake()?, None);
    assert_eq!(
        ask(&mut host, &Request::get("/records"), 3_000).1,
        json!([])
    );
    Ok(())
}

/// **`STOL-patch`** / **`STOL-delete`.** A patch or a delete the store
/// could not keep is a 500 in the store's words, and keeps nothing: the
/// record is as it was, and is held.
#[test]
fn stol_patch_and_delete_the_store_could_not_keep_change_nothing() -> TestResult {
    let breaker = Breaker::default();
    let mut host: Host<Value, _> = host_over(Flaky::new(breaker.clone()))?;
    ask(&mut host, &post(&json!({ "q": "one" })), 1_000);
    host.deliveries();
    let broken = json!({ "error": "record store: the write was told to fail" });

    breaker.after(0);
    let (status, refused) = ask(&mut host, &patch("1", &json!({ "answer": 1 })), 2_000);
    assert_eq!((status, refused), (500, broken.clone()));

    breaker.after(0);
    let (status, refused) = ask(&mut host, &Request::delete("/records/1"), 2_000);
    assert_eq!((status, refused), (500, broken));

    let (_, record) = ask(&mut host, &Request::get("/records/1"), 2_000);
    assert_eq!(record["state"], "asking");
    assert_eq!(record["record"], json!({ "q": "one" }));
    assert!(events(&mut host)?.is_empty());
    Ok(())
}

/// **`STOL-http-weave`** (decision 0044). `GET /weave` is the weave the stol runs, the bytes it
/// was handed, as JSON; a host handed a stol's parts and no bytes says so,
/// 404.
#[test]
fn decision_0044_the_weave_is_served_as_it_was_handed() -> TestResult {
    let mut host = host()?;
    let (response, _) = host.fetch(&Request::get("/weave"), 1_000);
    assert_eq!(response.status, 200);
    assert_eq!(response.content_type, Some("application/json"));
    assert_eq!(response.body, ASKING);

    let parts = Weave::from_json(ASKING)?
        .parts::<Value, ()>("asking")
        .map_err(reasons)?;
    let told = Told {
        weave: WeaveId {
            name: "asking".to_string(),
            sha256: None,
        },
        written: None,
        token: None,
        adapters: Vec::new(),
        log_keep: LOG_KEEP,
    };
    let mut bare = Host::new(
        placed(parts, "https://asking.test")?,
        MemoryStore::new(),
        told,
    );
    let (status, refused) = ask(&mut bare, &Request::get("/weave"), 1_000);
    assert_eq!(status, 404);
    assert_eq!(
        refused,
        json!({ "error": "this stol was handed its parts, and no weave" })
    );
    Ok(())
}
