//! The host, written once, driven as any place drives it: a request, the
//! time to wake, how a command ended, the time handed in, and the store in
//! memory under it (decision 0035, point 1).
//!
//! **`STOL-host`.** The host is plain Rust over a store, so these tests are
//! a place without its IO: `fetch` is a request arriving, `alarm` is the
//! time to wake coming, and `command_ended` is a command's ending said.
//! What a Worker makes of what the host says is in `crates/worker/tests`.

use std::error::Error;

use serde_json::{Value, json};
use stol_core::Expr;
use stol_engine::define::{Weave, minutes};
use stol_engine::{MemoryStore, Store};
use stol_host::AsItStands;
use stol_host::event::{CUT, Kind, LOG_KEEP};
use stol_host::host::{End, Host, Ran, Told, placed, reasons};
use stol_host::request::{Request, Response};
use stol_host::serve::WeaveId;
use stol_host::threading::{Adapter, Threading, Token};

type TestResult = Result<(), Box<dyn Error>>;

type Hosted = Host<Value, MemoryStore<Value>>;

const ENDPOINT: &str = "https://stol.test";

/// The document of a dev stol: a work item is placed at the start,
/// `queued`, and leased at once; a lease that runs out, after thirty
/// minutes, puts it back in the queue.
fn dev() -> String {
    Weave::from(
        Weave::new()
            .start("queued")
            .state("queued")
            .go("leased")
            .state("leased")
            .after(minutes(30))
            .go("queued"),
    )
    .to_json()
}

/// The document of a ci stol: a candidate is queued, then tested, and is
/// admitted when its merge, type and lint checks are all green, or else
/// rejected.
fn ci() -> String {
    let green = |check: &str| Expr::field(check);
    Weave::from(
        Weave::new()
            .start("queued")
            .state("queued")
            .go("testing")
            .state("testing")
            .when(
                green("merge_ok")
                    .and(green("type_ok"))
                    .and(green("lint_ok")),
            )
            .go("admitted")
            .otherwise("rejected"),
    )
    .to_json()
}

/// The document of a stol whose start, `waiting`, lets a record go on to
/// `done` a minute after it entered.
fn minute() -> String {
    Weave::from(
        Weave::new()
            .start("waiting")
            .state("waiting")
            .after(minutes(1))
            .go("done")
            .state("done"),
    )
    .to_json()
}

/// The document of a stol whose start, `checking`, runs `./check`: it goes
/// to `landing` when the command passed and to `queued` when it failed.
fn checks() -> String {
    json!({
        "weavecode": 0.1,
        "start": "checking",
        "state": {
            "checking": {
                "run": "./check",
                "move": [{ "completed": "landing" }, { "failed": "queued" }]
            },
            "landing": {},
            "queued": {}
        }
    })
    .to_string()
}

/// What a host is told of the stol called `name`, with `adapters`.
fn told(name: &str, weave: &str, adapters: Vec<Adapter>) -> Told {
    Told {
        weave: WeaveId::of(name, weave.as_bytes()),
        written: Some(weave.to_string()),
        token: None,
        adapters,
        log_keep: LOG_KEEP,
    }
}

/// The host for the stol the document `weave` makes, called `name`, as
/// `told` says, over a store in memory.
fn host_told(name: &str, weave: &str, told: Told) -> Result<Hosted, Box<dyn Error>> {
    let parts = Weave::from_json(weave)?
        .parts::<Value, ()>(name)
        .map_err(reasons)?;
    let stol = placed(parts, ENDPOINT)?;
    Ok(Host::new(stol, MemoryStore::new(), told))
}

/// The host for the stol `stol`, `dev` or `ci`, told nothing more.
fn host(stol: &str) -> Result<Hosted, Box<dyn Error>> {
    let weave = if stol == "ci" { ci() } else { dev() };
    host_told(stol, &weave, told(stol, &weave, Vec::new()))
}

/// `POST /records` of `record`, with the key `key`, as a Structured Field
/// String.
fn post(key: &str, record: &Value) -> Request {
    let mut request = Request::post("/records", record.to_string());
    request.idempotency_key = Some(format!("\"{key}\""));
    request
}

fn work_item(id: &str) -> Request {
    post(
        id,
        &json!({ "id": id, "repository": "stol", "red_tests": ["a"] }),
    )
}

fn candidate(id: &str) -> Request {
    post(
        id,
        &json!({ "id": id, "merge_ok": true, "type_ok": true, "lint_ok": true }),
    )
}

fn body(response: &Response) -> Result<Value, serde_json::Error> {
    serde_json::from_str(&response.body)
}

/// The records the host holds: what `GET /records` serves.
fn held(host: &mut Hosted) -> Result<Vec<Value>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get("/records"), 0);
    assert_eq!(response.status, 200);
    Ok(serde_json::from_str(&response.body)?)
}

/// The state of each record the host holds.
fn states(host: &mut Hosted) -> Result<Vec<String>, Box<dyn Error>> {
    let records = held(host)?;
    Ok(records
        .iter()
        .filter_map(|one| one["state"].as_str())
        .map(str::to_string)
        .collect())
}

// ---------------------------------------------------------------------------
// the HTTP surface
// ---------------------------------------------------------------------------

/// **`STOL-http-manifest`.** The manifest is the weave's, with where
/// the stol runs filled in.
#[test]
fn stol_http_manifest_names_the_stol_and_where_it_is() -> TestResult {
    let mut host = host("dev")?;

    let (response, _) = host.fetch(&Request::get("/.well-known/stol.json"), 0);

    assert_eq!(response.status, 200);
    assert_eq!(response.content_type, Some("application/json"));
    let manifest = body(&response)?;
    assert_eq!(manifest["name"], "dev");
    assert_eq!(manifest["id"], "dev::https://stol.test");
    assert_eq!(manifest["endpoint"], ENDPOINT);
    // **`STOL-manifest`.** A stol says nothing of what it consumes.
    assert_eq!(manifest.get("consumes"), None);
    assert_eq!(host.manifest().name, "dev");
    Ok(())
}

/// **`STOL-http-submit`.** A post is a call to `step`: the record is
/// placed and takes its first way out before the result is sent.
#[test]
fn stol_http_submit_posted_record_is_stepped_and_served() -> TestResult {
    let mut host = host("dev")?;

    let (response, _) = host.fetch(&work_item("w1"), 2_000);

    assert_eq!(response.status, 201);
    // The reply is the ID the store handed out for the record.
    assert_eq!(body(&response)?, json!({ "id": "1" }));
    let held = held(&mut host)?;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["state"], "leased");
    assert_eq!(held[0]["since"], "1970-01-01T00:00:02.000Z");
    assert_eq!(held[0]["record"].get("entered_at"), None);
    assert_eq!(held[0]["id"], "1");
    let (one, _) = host.fetch(&Request::get("/records/1"), 2_000);
    assert_eq!(one.status, 200);
    assert_eq!(body(&one)?["state"], "leased");
    Ok(())
}

/// **`STOL-http-submit`.** What is wrong with a post is replied to as the
/// native host replies to it: 400, in words, for a body that is not a JSON
/// object or an `Idempotency-Key` that is not a Structured Field String
/// (decision 0025, the standing rule), and 422 for a state the stol does
/// not have. A record needs no `type`: a `weather` record is placed at the
/// start as a work item is (R13).
#[test]
fn stol_http_submit_shape_and_gate_errors() -> TestResult {
    let mut host = host("dev")?;
    let mut results = Vec::new();
    let not_an_object = post("w", &json!(7));
    let a_list = post("w", &json!([{ "id": "w" }]));
    let mut unquoted = work_item("w");
    unquoted.idempotency_key = Some("w".to_string());

    for request in [not_an_object, a_list, unquoted] {
        let (response, alarm) = host.fetch(&request, 2_000);
        assert_eq!(alarm, None);
        results.push((response.status, body(&response)?["error"].clone()));
    }

    assert_eq!(
        results[0],
        (
            400,
            json!("the body is the record, and a record is a JSON object, not a number")
        )
    );
    assert_eq!(
        results[1],
        (
            400,
            json!("the body is the record, and a record is a JSON object, not an array")
        )
    );
    assert_eq!(
        results[2],
        (
            400,
            json!(
                "Idempotency-Key is a string in double quotes, as Idempotency-Key: \"8e03978e\", not w"
            )
        )
    );
    assert!(held(&mut host)?.is_empty());

    let mut nowhere = work_item("w2");
    nowhere.query = Some("state=nowhere".to_string());
    let (refused, _) = host.fetch(&nowhere, 2_000);
    assert_eq!(
        (refused.status, body(&refused)?["error"].clone()),
        (422, json!("\"nowhere\" is not a state the stol has"))
    );
    assert!(held(&mut host)?.is_empty());
    let (weather, _) = host.fetch(&post("x", &json!({ "type": "weather" })), 2_000);
    assert_eq!(weather.status, 201, "{:?}", body(&weather));
    assert_eq!(states(&mut host)?, ["leased"]);
    Ok(())
}

/// **`STOL-arrival`.** A post with no `Idempotency-Key` is always new: the
/// same record posted twice with none is two records, under two IDs. The
/// old seven-field body is a record like any other: it is held as it was
/// posted, its `id` and `record` fields as its own (decision 0025, the
/// standing rule). A post whose key was handed to `step` before is replied
/// to with the ID its record was held under, and is not held again (R16).
#[test]
fn stol_arrival_a_post_with_no_key_is_always_new() -> TestResult {
    let mut host = host("dev")?;
    let mut keyless = work_item("w");
    keyless.idempotency_key = None;
    let (first, _) = host.fetch(&keyless, 2_000);
    let (second, _) = host.fetch(&keyless, 2_000);
    assert_eq!(body(&first)?, json!({ "id": "1" }));
    assert_eq!(body(&second)?, json!({ "id": "2" }));

    let old = json!({
        "id": "w9", "type": "work-item", "schemaVersion": 1, "producedBy": "inbox",
        "producedAt": 1_000, "dependsOn": [], "record": { "id": "w9" }
    });
    let (third, _) = host.fetch(&Request::post("/records", old.to_string()), 2_000);
    assert_eq!(body(&third)?, json!({ "id": "3" }));
    let records = held(&mut host)?;
    assert_eq!(records.len(), 3);
    assert_eq!(records[2]["record"]["record"], json!({ "id": "w9" }));
    assert_eq!(records[2]["record"]["producedBy"], json!("inbox"));

    let (keyed, _) = host.fetch(&work_item("k"), 2_000);
    let (again, _) = host.fetch(&work_item("k"), 2_500);
    assert_eq!(body(&keyed)?, json!({ "id": "4" }));
    assert_eq!(again.status, 201);
    assert_eq!(body(&again)?, json!({ "id": "4" }));
    assert_eq!(held(&mut host)?.len(), 4);
    Ok(())
}

/// **`STOL-http-held`.** What a stol holds is read whole at `/records`, each
/// record with its ID, with no `since`. **`STOL-no-produce`.** Nothing
/// produced is served, by type or otherwise: `GET /records/x` asks for the
/// record held under `x`, and is 404 when none is.
#[test]
fn stol_http_held_is_read_whole_and_nothing_is_produced() -> TestResult {
    let mut host = host("dev")?;
    host.fetch(&work_item("w1"), 2_000);
    host.fetch(&work_item("w2"), 4_000);

    let ids = |host: &mut Hosted, target: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let (response, _) = host.fetch(&Request::get(target), 5_000);
        let held: Vec<AsItStands> = serde_json::from_str(&response.body)?;
        Ok(held.into_iter().map(|held| held.id).collect())
    };

    // Each under the ID the store handed out, in the order posted.
    assert_eq!(ids(&mut host, "/records")?, ["1", "2"]);
    assert_eq!(ids(&mut host, "/records?since=3000")?, ["1", "2"]);
    for by_type in [
        "/records/work-item",
        "/records/lease",
        "/records/x",
        "/records/lease?since=0",
    ] {
        let (response, _) = host.fetch(&Request::get(by_type), 5_000);
        assert_eq!(response.status, 404, "{by_type}");
    }
    Ok(())
}

/// The dev example's weave, as a place is handed it.
const DEV: &str = include_str!("../../../examples/weaves/dev.stol.json");

/// **`STOL-side-channel`** / **`STOL-http-submit`.** A post with `?state=`
/// lands in that state; a post with none lands at the start; a post to a
/// state the stol does not have is 422, names the state, and nothing is held
/// for it. A record placed where the dev example runs a command stays there
/// until the command is said to end.
#[test]
fn stol_side_channel_a_post_lands_in_the_state_it_names() -> TestResult {
    let mut host = host_told("dev", DEV, told("dev", DEV, Vec::new()))?;
    let mut send = |query: &str, id: &str| {
        let record = json!({
            "id": id,
            "kind": "fix",
            "red_tests": ["weave-login"],
            "allowed_paths": [],
            "state": "queued"
        });
        let mut request = post(id, &record);
        request.query = Some(query.to_string());
        host.fetch(&request, 2_000).0
    };

    assert_eq!(send("state=done", "wi-named").status, 201);
    assert_eq!(send("state=%63hecking", "wi-escaped").status, 201);
    assert_eq!(send("", "wi-unnamed").status, 201);
    let refused = send("state=nowhere", "wi-nowhere");
    assert_eq!(refused.status, 422);
    assert_eq!(
        body(&refused)?["error"],
        "\"nowhere\" is not a state the stol has"
    );

    let (response, _) = host.fetch(&Request::get("/records"), 2_000);
    assert_eq!(response.status, 200);
    let held: Vec<AsItStands> = serde_json::from_str(&response.body)?;
    let mut states: Vec<(String, Value)> = held
        .into_iter()
        .map(|one| (one.id, Value::String(one.state)))
        .collect();
    states.sort_by(|a, b| a.0.cmp(&b.0));
    // Held under the IDs the store handed out, in the order posted. Sent
    // to no state: placed at the start, `queued`, where `work` is started.
    assert_eq!(
        states,
        [
            ("1".to_string(), json!("done")),
            ("2".to_string(), json!("checking")),
            ("3".to_string(), json!("queued")),
        ]
    );
    Ok(())
}

/// **`STOL-entry`** / **`STOL-start`** / **`STOL-http-held`.** A post
/// needs no `type`, and its type is not read: a record posted with none,
/// or with one the stol was never told of, is placed at the start as a work
/// item is (R13). `GET /records` serves every record the stol holds, each as
/// it stands, with its ID and its state; `GET /records/{a type}` is 404, as
/// no record is held under a type.
#[test]
fn stol_http_held_serves_every_record_and_a_post_needs_no_type() -> TestResult {
    let mut host = host_told("dev", DEV, told("dev", DEV, Vec::new()))?;
    let mut held_as = Vec::new();
    for (id, record_type) in [
        ("wi-typed", "work-item"),
        ("wi-untyped", ""),
        ("wi-weather", "weather"),
    ] {
        let mut record =
            json!({ "id": id, "kind": "fix", "red_tests": ["weave-login"], "allowed_paths": [] });
        if !record_type.is_empty() {
            record["type"] = json!(record_type);
        }
        let (response, _) = host.fetch(&post(id, &record), 2_000);
        assert_eq!(response.status, 201, "{id}: {}", response.body);
        held_as.push(body(&response)?["id"].clone());
    }
    // Each reply is the ID the store handed out for the record.
    assert_eq!(held_as, [json!("1"), json!("2"), json!("3")]);

    let (response, _) = host.fetch(&Request::get("/records"), 2_000);
    assert_eq!(response.status, 200);
    let held: Vec<AsItStands> = serde_json::from_str(&response.body)?;
    let mut states: Vec<(String, Value)> = held
        .into_iter()
        .map(|one| (one.id, Value::String(one.state)))
        .collect();
    states.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        states,
        [
            ("1".to_string(), json!("queued")),
            ("2".to_string(), json!("queued")),
            ("3".to_string(), json!("queued")),
        ]
    );
    for by_type in [
        "/records/work-item",
        "/records/weather",
        "/records/anything",
    ] {
        let (response, _) = host.fetch(&Request::get(by_type), 2_000);
        assert_eq!(response.status, 404, "{by_type}");
    }
    Ok(())
}

/// **Decision 0025, point 7.** A record ID that is not UTF-8 once its
/// escapes are read is 400, in words, and was 404 on the Worker before the
/// owner chose (2026-12-11): "400 - it's an \"i don't get you\", right?"
#[test]
fn stol_http_a_record_id_not_utf8_is_400() -> TestResult {
    let mut host = host_told("dev", DEV, told("dev", DEV, Vec::new()))?;
    let (response, _) = host.fetch(&Request::get("/records/%E2%82"), 2_000);
    assert_eq!(
        (
            response.status,
            response.content_type,
            response.body.as_str()
        ),
        (
            400,
            Some("text/plain; charset=utf-8"),
            "Failed to read the record ID in the path: %E2%82 is not UTF-8 once its escapes are read"
        )
    );
    Ok(())
}

/// Decision 0025, point 9. With a token, every request but `GET /health`
/// that does not carry `Authorization: Bearer <token>` is answered 401
/// with `WWW-Authenticate: Bearer`, no body and no time to wake, and
/// nothing is done: a post refused is not held. One that carries it is
/// served as before. `GET /health` is not refused for want of it.
#[test]
fn token_guards_every_request() -> TestResult {
    let weave = dev();
    let guarded = Told {
        token: Token::new("s3cret"),
        ..told("dev", &weave, Vec::new())
    };
    let mut host = host_told("dev", &weave, guarded)?;
    let carrying = |mut request: Request, authorization: &str| {
        request.authorization = Some(authorization.to_string());
        request
    };
    let item = |id: &str| json!({ "id": id, "kind": "fix" }).to_string();

    for request in [
        Request::get("/records"),
        Request::get("/.well-known/stol.json"),
        Request::post("/records", item("wi-refused")),
        Request::get("/nowhere"),
        Request::post("/health", Vec::new()),
        carrying(Request::get("/records"), "Bearer wrong"),
        carrying(Request::get("/records"), "Basic s3cret"),
        carrying(Request::post("/records", item("wi-wrong")), "Bearer s3cre"),
    ] {
        let (response, alarm) = host.fetch(&request, 2_000);
        assert_eq!(response.status, 401, "{request:?}");
        assert_eq!(response.challenge, Some("Bearer"), "{request:?}");
        assert_eq!(response.body, "", "{request:?}");
        assert_eq!(alarm, None, "{request:?}");
    }

    let (health, _) = host.fetch(&Request::get("/health"), 2_000);
    assert_ne!(health.status, 401);

    let sent = carrying(Request::post("/records", item("wi-1")), "Bearer s3cret");
    let (posted, _) = host.fetch(&sent, 2_000);
    assert_eq!(posted.status, 201);
    assert_eq!(posted.challenge, None);
    let (held, _) = host.fetch(&carrying(Request::get("/records"), "bearer s3cret"), 2_000);
    assert_eq!(held.status, 200);
    let held: Vec<AsItStands> = serde_json::from_str(&held.body)?;
    // Only the post that carried the token was taken.
    assert_eq!(held.len(), 1, "{held:?}");
    Ok(())
}

// ---------------------------------------------------------------------------
// waking
// ---------------------------------------------------------------------------

/// **`STOL-step`.** A post that leaves a record with a wake time says to
/// wake at it; waking is a step, and moves the record on.
#[test]
fn stol_step_post_sets_the_alarm_and_the_alarm_moves_the_record() -> TestResult {
    let mut host = host("dev")?;

    let (_, alarm) = host.fetch(&work_item("w1"), 2_000);

    // Leased: it times out a lease after it was entered.
    assert_eq!(alarm, Some(1_802_000));
    assert_eq!(states(&mut host)?, ["leased"]);

    // Woken early, it moves nothing, and asks for the same time.
    let next = host.alarm(2_005);

    assert_eq!(states(&mut host)?, ["leased"]);
    assert_eq!(next, Some(1_802_000));

    let last = host.alarm(1_802_000);

    // Queued again, with a way out that is open at once: the step returns
    // now.
    assert_eq!(states(&mut host)?, ["queued"]);
    assert_eq!(last, Some(1_802_000));

    let claimed = host.alarm(1_802_001);

    assert_eq!(states(&mut host)?, ["leased"]);
    assert_eq!(claimed, Some(3_602_001));
    Ok(())
}

/// **`STOL-step`.** An idle stol needs no waking: none before anything
/// arrives, and none once nothing it holds can move.
#[test]
fn stol_step_idle_stol_leaves_no_alarm_set() -> TestResult {
    let mut host = host("ci")?;

    let (_, untouched) = host.fetch(&Request::get("/records/candidate"), 1_000);
    assert_eq!(untouched, None);
    assert_eq!(host.alarm(1_000), None);

    let (_, alarm) = host.fetch(&candidate("c1"), 2_000);
    assert_eq!(alarm, Some(2_000));
    assert_eq!(states(&mut host)?, ["testing"]);

    let after = host.alarm(2_001);

    assert_eq!(states(&mut host)?, ["admitted"]);
    assert_eq!(after, None);
    let (_, later) = host.fetch(&Request::get("/records/candidate"), 9_000);
    assert_eq!(later, None);
    Ok(())
}

/// The time to wake is said only when the host needs waking sooner than
/// the time it last said: a request does not push a waiting time back.
#[test]
fn stol_step_request_does_not_move_an_alarm_that_is_soon_enough() -> TestResult {
    let mut host = host("dev")?;
    let (_, first) = host.fetch(&work_item("w1"), 2_000);
    assert_eq!(first, Some(1_802_000));

    let (_, waiting) = host.fetch(&Request::get("/records/lease"), 3_000);
    assert_eq!(waiting, None);

    // A new record needs a step later than the time that is said.
    let (_, later) = host.fetch(&work_item("w2"), 4_000);
    assert_eq!(later, None);

    // That time has come, so it is not one to wait for: until the host
    // has been woken, a request asks for it again.
    let (_, due) = host.fetch(&Request::get("/records/lease"), 1_802_001);
    assert_eq!(due, Some(1_802_000));
    Ok(())
}

/// Finding 126. A post refused is a step like any other: a record that
/// was due moves in it, and the move is kept and said, with the `refused`
/// before it. Nothing of the refused post itself is kept: no record, no ID
/// handed out, no key.
#[test]
fn finding_126_a_refused_post_keeps_the_moves_of_records_due() -> TestResult {
    let weave = minute();
    let every = Threading::from_json(
        &json!({ "adapters": [{ "url": "https://adapter.test/events", "hears": ["trace"] }] })
            .to_string(),
    )?
    .adapters;
    let mut host = host_told("minute", &weave, told("minute", &weave, every))?;
    let (posted, alarm) = host.fetch(&post("a", &json!({ "id": "a" })), 0);
    assert_eq!(posted.status, 201);
    assert_eq!(alarm, Some(60_000));
    host.deliveries();

    let mut nowhere = post("b", &json!({ "id": "b" }));
    nowhere.query = Some("state=nowhere".to_string());
    let (refused, _) = host.fetch(&nowhere, 61_000);

    assert_eq!(refused.status, 422);
    assert_eq!(states(&mut host)?, ["done"]);
    let kinds: Vec<Kind> = host
        .deliveries()
        .iter()
        .map(|delivery| delivery.event.kind)
        .collect();
    assert_eq!(kinds, [Kind::Refused, Kind::Moved]);
    // The key of the post refused was not kept: sent again to a state the
    // stol has, it is held, under the next ID.
    let (again, _) = host.fetch(&post("b", &json!({ "id": "b" })), 62_000);
    assert_eq!(again.status, 201);
    assert_eq!(body(&again)?, json!({ "id": "2" }));
    Ok(())
}

// ---------------------------------------------------------------------------
// a state's command, and the events
// ---------------------------------------------------------------------------

/// **`STOL-verb`** / **`STOL-exit`.** A command a step starts is said to
/// start as the engine's `Started`, once. How it ended comes back with its
/// number as plain things: status 0 moves the record by `completed`. The
/// ending is delivered as an event `ended`, after `started`, to each
/// adapter that takes it, by its place in the list the host was told.
#[test]
fn stol_exit_ending_moves_the_record_and_is_delivered() -> TestResult {
    let weave = checks();
    let adapters = Threading::from_json(
        &json!({ "adapters": [
            { "url": "https://one.test", "hears": ["stol.record.moved"] },
            { "url": "https://every.test", "hears": ["trace"] }
        ] })
        .to_string(),
    )?
    .adapters;
    let mut host = host_told("checks", &weave, told("checks", &weave, adapters))?;
    host.fetch(&post("c1", &json!({ "id": "c1" })), 2_000);
    let started = host.commands();
    assert_eq!(started.len(), 1);
    assert!(host.commands().is_empty());
    let number = started[0].number;
    assert_eq!(started[0].id, "1");

    let ran = Ran {
        end: End::Status(0),
        stdout: Vec::new(),
        stderr: b"all green\n".to_vec(),
        timed_out: false,
    };
    let (kept, alarm) = host.command_ended(number, &ran, 5_000);

    assert_eq!(kept, Ok(()));
    assert_eq!(alarm, None);
    assert_eq!(states(&mut host)?, ["landing"]);
    assert_eq!(host.log(), [format!("stol: command {number}: all green")]);
    let deliveries = host.deliveries();
    let said: Vec<(Kind, Vec<usize>)> = deliveries
        .iter()
        .map(|delivery| (delivery.event.kind, delivery.to.clone()))
        .collect();
    assert_eq!(
        said,
        [
            (Kind::Posted, vec![1]),
            (Kind::Started, vec![1]),
            (Kind::Ended, vec![1]),
            (Kind::Moved, vec![0, 1]),
        ]
    );
    let ended: Value = serde_json::from_str(&deliveries[2].body)?;
    assert_eq!(ended["source"], "checks");
    assert_eq!(ended["data"]["exit"], 0);
    assert_eq!(ended["data"]["stderr"], "all green");
    assert_eq!(ended["data"]["duration_ms"], 3_000);
    let first: Value = serde_json::from_str(&deliveries[0].body)?;
    let last: Value = serde_json::from_str(&deliveries[3].body)?;
    assert_eq!(first["id"], "2000-0");
    assert_eq!(last["id"], "2000-3");
    Ok(())
}

/// **`STOL-exit`.** A command that ran to its end with no exit status, as
/// one killed by a signal, has failed: its stderr is kept, and the event
/// says it in the place's words. One not waited for has failed too, with no
/// stderr, and its words are the log's line; one past its limit says
/// `TimedOut`.
#[test]
fn stol_exit_an_ending_with_no_status_has_failed() -> TestResult {
    let signal = Ran {
        end: End::Otherwise("signal: 9 (SIGKILL)".to_string()),
        stdout: b"ignored".to_vec(),
        stderr: b"half way\n".to_vec(),
        timed_out: false,
    };
    let limit = Ran {
        end: End::Unwaited("it ran out of time".to_string()),
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out: true,
    };
    let weave = checks();
    let every = Threading::from_json(
        &json!({ "adapters": [{ "url": "https://every.test", "hears": ["trace"] }] }).to_string(),
    )?
    .adapters;
    for (ran, message, reason) in [
        (&signal, "signal: 9 (SIGKILL)", "Failed"),
        (&limit, "it ran out of time", "TimedOut"),
    ] {
        let mut host = host_told("checks", &weave, told("checks", &weave, every.clone()))?;
        host.fetch(&post("c1", &json!({ "id": "c1" })), 2_000);
        let number = host.commands().remove(0).number;
        host.deliveries();

        let (kept, _) = host.command_ended(number, ran, 3_000);

        assert_eq!(kept, Ok(()));
        assert_eq!(states(&mut host)?, ["queued"]);
        let said = if ran.end == signal.end {
            "half way"
        } else {
            message
        };
        assert_eq!(host.log(), [format!("stol: command {number}: {said}")]);
        let deliveries = host.deliveries();
        let ended: Value = serde_json::from_str(&deliveries[0].body)?;
        assert_eq!(ended["type"], "stol.command.ended", "{ended}");
        assert_eq!(ended["data"]["message"], message);
        assert_eq!(ended["data"].get("exit"), None);
        let moved: Value = serde_json::from_str(&deliveries[1].body)?;
        assert_eq!(moved["data"]["reason"], reason, "{moved}");
        if ran.end == signal.end {
            assert_eq!(ended["data"]["stderr"], "half way");
        } else {
            assert_eq!(ended["data"].get("stderr"), None);
            assert_eq!(ended["data"]["reason"], "TimedOut");
        }
    }
    Ok(())
}

/// **`STOL-exit`** (R4). An ending for a number no record holds is shown
/// to nothing: `step` is told, nothing moves, and no event is said.
#[test]
fn stol_exit_an_ending_for_no_record_moves_nothing() -> TestResult {
    let mut host = host("dev")?;
    let ran = Ran {
        end: End::Status(1),
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out: false,
    };

    let (kept, alarm) = host.command_ended(99, &ran, 1_000);

    assert_eq!(kept, Ok(()));
    assert_eq!(alarm, None);
    assert!(host.log().is_empty());
    assert!(host.deliveries().is_empty());
    assert!(held(&mut host)?.is_empty());
    assert_eq!(host.store().next_wake().ok(), Some(None));
    Ok(())
}

/// **`STOL-exit`**; decision 0025, point 5. An ending is built once, by
/// the host, from the plain things a place hands it (finding 121): the
/// exit, the end of the stderr the threading's `log_keep` keeps, said as
/// cut, and whether it ran past its limit. A place builds no `Ending`.
#[test]
fn stol_exit_the_host_builds_an_ending_from_what_a_place_hands_it() -> TestResult {
    let weave = checks();
    let every = Threading::from_json(
        &json!({ "adapters": [{ "url": "https://every.test", "hears": ["trace"] }] }).to_string(),
    )?
    .adapters;
    let kept_little = Told {
        log_keep: 5,
        ..told("checks", &weave, every)
    };
    let mut host = host_told("checks", &weave, kept_little)?;
    host.fetch(&post("c1", &json!({ "id": "c1" })), 2_000);
    let number = host.commands().remove(0).number;
    host.deliveries();
    let ran = Ran {
        end: End::Status(3),
        stdout: Vec::new(),
        stderr: b"first line\nlast\n".to_vec(),
        timed_out: true,
    };

    let (kept, _) = host.command_ended(number, &ran, 2_500);

    assert_eq!(kept, Ok(()));
    let deliveries = host.deliveries();
    let ended: Value = serde_json::from_str(&deliveries[0].body)?;
    assert_eq!(ended["type"], "stol.command.ended", "{ended}");
    assert_eq!(ended["data"]["exit"], 3);
    assert_eq!(ended["data"]["stderr"], format!("{CUT}last"));
    assert_eq!(ended["data"]["reason"], "TimedOut");
    assert_eq!(ended["data"]["duration_ms"], 500);
    Ok(())
}

// ---------------------------------------------------------------------------
// what a place asks of the host
// ---------------------------------------------------------------------------

/// **`STOL-host`.** The host counts its calls to `step`: a post, a time to
/// wake and an ending each make one. A post whose key was handed to `step`
/// before, a request that only reads, and a post refused before the gate
/// make none.
#[test]
fn stol_host_counts_its_calls_to_step() -> TestResult {
    let mut host = host("dev")?;
    assert_eq!(host.steps(), 0);

    host.fetch(&work_item("w1"), 2_000);
    assert_eq!(host.steps(), 1);
    host.fetch(&work_item("w1"), 2_001);
    host.fetch(&Request::get("/records"), 2_002);
    host.fetch(&Request::post("/records", "7"), 2_003);
    assert_eq!(host.steps(), 1);

    host.alarm(2_004);
    assert_eq!(host.steps(), 2);
    let ran = Ran {
        end: End::Status(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out: false,
    };
    let (kept, _) = host.command_ended(9, &ran, 2_005);
    assert_eq!(kept, Ok(()));
    assert_eq!(host.steps(), 3);
    Ok(())
}

/// Decision 0035, point 4. A place reads a request's body only when the
/// host reads one: a post of JSON to `/records`, or a patch of JSON to a
/// record (`STOL-patch`), that carries the token. Any
/// other request, a post that does not carry the token among them, is
/// answered without its body.
#[test]
fn decision_0035_the_host_says_which_body_it_reads() -> TestResult {
    let weave = dev();
    let guarded = Told {
        token: Token::new("s3cret"),
        ..told("dev", &weave, Vec::new())
    };
    let open = host("dev")?;
    let host = host_told("dev", &weave, guarded)?;
    let carrying = |mut request: Request| {
        request.authorization = Some("Bearer s3cret".to_string());
        request
    };
    let mut text = Request::post("/records", Vec::new());
    text.content_type = Some("text/plain".to_string());
    let mut held = Request::get("/records");
    held.content_type = Some("application/json".to_string());

    assert!(open.reads_body(&Request::post("/records", Vec::new())));
    assert!(host.reads_body(&carrying(Request::post("/records", Vec::new()))));
    assert!(!host.reads_body(&Request::post("/records", Vec::new())));
    assert!(!open.reads_body(&text));
    assert!(!open.reads_body(&held));
    assert!(!open.reads_body(&Request::post("/weave", Vec::new())));
    assert!(open.reads_body(&Request::patch("/records/1", Vec::new())));
    assert!(host.reads_body(&carrying(Request::patch("/records/1", Vec::new()))));
    assert!(!host.reads_body(&Request::patch("/records/1", Vec::new())));
    assert!(!open.reads_body(&Request::delete("/records/1")));
    Ok(())
}
