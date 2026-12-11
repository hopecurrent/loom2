//! The Worker's host, driven as a Durable Object drives it: a request, the
//! alarm, the time handed in, and SQLite under it.
//!
//! **`STOE-host`.** The host is plain Rust over a database, so these tests
//! are the object without the Worker: `fetch` is a request arriving,
//! `alarm` is the alarm firing, and dropping the host and starting it again
//! over the same database is the object being dropped from memory.

mod support;

use std::error::Error;
use std::time::Duration;

use serde_json::{Value, json};
use stoe_engine::Line;
use stoe_host::AsItStands;
use stoe_host::threading::DEFAULT_LIMIT;
use stoe_worker::host::{Alarm, Config, Host, name_of};
use stoe_worker::http::{Request, Response};
use stoe_worker::sql::Sql;

use support::{Post, Sqlite, carrying, ci, dev};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://sto.test";

/// The host for the sto `sto`, `dev` or `ci`, over `sql`. The Worker is
/// told the sto's name.
fn host_over(sto: &str, sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let weave = if sto == "ci" { ci() } else { dev() };
    let mut config = Config::read(&weave, ENDPOINT);
    config.name = sto.to_string();
    Host::start(&config, sql.clone())
}

/// A host for `sto` over a database of its own.
fn host(sto: &str) -> Result<(Host<Sqlite>, Sqlite), Box<dyn Error>> {
    let sql = Sqlite::new()?;
    Ok((host_over(sto, &sql)?, sql))
}

/// `POST /records` of `post`'s record, with its key.
fn post(post: &Post) -> Result<Request, serde_json::Error> {
    Ok(post.request())
}

fn body(response: &Response) -> Result<Value, serde_json::Error> {
    serde_json::from_str(&response.body)
}

/// The records the host holds: what `GET /held` serves.
fn held(host: &mut Host<Sqlite>) -> Result<Vec<Value>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get("/held"), 0);
    assert_eq!(response.status, 200);
    Ok(serde_json::from_str(&response.body)?)
}

/// The state of each record the host holds.
fn states(host: &mut Host<Sqlite>) -> Result<Vec<String>, Box<dyn Error>> {
    let records = held(host)?;
    Ok(records
        .iter()
        .filter_map(|one| one["state"].as_str())
        .map(str::to_string)
        .collect())
}

fn work_item(id: &str) -> Post {
    carrying(
        Post::new(id),
        json!({ "id": id, "repository": "stoelzl", "red_tests": ["a"] }),
    )
}

fn candidate(id: &str) -> Post {
    carrying(
        Post::new(id),
        json!({ "id": id, "merge_ok": true, "type_ok": true, "lint_ok": true }),
    )
}

// ---------------------------------------------------------------------------
// 13.5: the HTTP surface
// ---------------------------------------------------------------------------

/// **`STOE-http-manifest`.** The manifest is the weave's, with where
/// the sto runs filled in as the native host fills it in.
#[test]
fn stoe_http_manifest_names_the_sto_and_where_it_is() -> TestResult {
    let (mut host, _) = host("dev")?;

    let (response, _) = host.fetch(&Request::get("/.well-known/stoe.json"), 0);

    assert_eq!(response.status, 200);
    assert_eq!(response.content_type, Some("application/json"));
    let manifest = body(&response)?;
    assert_eq!(manifest["name"], "dev");
    assert_eq!(manifest["id"], "dev::https://sto.test");
    assert_eq!(manifest["endpoint"], ENDPOINT);
    // **`STOE-manifest`.** A sto says nothing of what it consumes.
    assert_eq!(manifest.get("consumes"), None);
    Ok(())
}

/// **`STOE-http-submit`.** A post is a call to `step`: the record is
/// placed and takes its first way out before the result is sent.
#[test]
fn stoe_http_submit_posted_record_is_stepped_and_served() -> TestResult {
    let (mut host, _) = host("dev")?;

    let (response, _) = host.fetch(&post(&work_item("w1"))?, 2_000);

    assert_eq!(response.status, 201);
    // The reply is the ID the store handed out for the record.
    assert_eq!(body(&response)?, json!({ "id": "1" }));
    let held = held(&mut host)?;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["state"], "leased");
    assert_eq!(held[0]["since"], "1970-01-01T00:00:02.000Z");
    assert_eq!(held[0]["record"].get("entered_at"), None);
    assert_eq!(held[0]["id"], "1");
    Ok(())
}

/// **`STOE-http-submit`.** What is wrong with a post is replied to as the
/// native host replies to it: 400, in words, for a body that is not a JSON
/// object or an `Idempotency-Key` that is not a Structured Field String
/// (decision 0025, the standing rule), and 422 for a state the sto does
/// not have. A record needs no `type`: a `weather` record is placed at the
/// start as a work item is (R13).
#[test]
fn stoe_http_submit_shape_and_gate_errors() -> TestResult {
    let (mut host, _) = host("dev")?;
    let mut results = Vec::new();
    let not_an_object = carrying(work_item("w"), json!(7));
    let a_list = carrying(work_item("w"), json!([{ "id": "w" }]));
    let mut unquoted = post(&work_item("w"))?;
    unquoted.idempotency_key = Some("w".to_string());

    for request in [post(&not_an_object)?, post(&a_list)?, unquoted] {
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

    let mut nowhere = post(&work_item("w2"))?;
    nowhere.query = Some("state=nowhere".to_string());
    let (refused, _) = host.fetch(&nowhere, 2_000);
    assert_eq!(
        (refused.status, body(&refused)?["error"].clone()),
        (422, json!("\"nowhere\" is not a state the sto has"))
    );
    assert!(held(&mut host)?.is_empty());
    let weather = carrying(Post::new("x"), json!({ "type": "weather" }));
    let (weather, _) = host.fetch(&post(&weather)?, 2_000);
    assert_eq!(weather.status, 201, "{:?}", body(&weather));
    assert_eq!(states(&mut host)?, ["leased"]);
    Ok(())
}

/// **`STOE-arrival`.** A post with no `Idempotency-Key` is always new: the
/// same record posted twice with none is two records, under two IDs. The
/// old seven-field body is a record like any other: it is held as it was
/// posted, its `id` and `record` fields as its own (decision 0025, the
/// standing rule).
#[test]
fn stoe_arrival_a_post_with_no_key_is_always_new() -> TestResult {
    let (mut host, _) = host("dev")?;
    let mut keyless = post(&work_item("w"))?;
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
    Ok(())
}

/// **`STOE-http-held`.** What a sto holds is read whole at `/held`, each
/// record with its ID, with no `since`; `/held/{type}` is not served.
/// **`STOE-no-produce`.** Nothing produced is served: `GET /records/x` is
/// 404.
#[test]
fn stoe_http_held_is_read_whole_and_nothing_is_produced() -> TestResult {
    let (mut host, _) = host("dev")?;
    host.fetch(&post(&work_item("w1"))?, 2_000);
    host.fetch(&post(&work_item("w2"))?, 4_000);

    let ids = |host: &mut Host<Sqlite>, target: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let (response, _) = host.fetch(&Request::get(target), 5_000);
        let held: Vec<AsItStands> = serde_json::from_str(&response.body)?;
        Ok(held.into_iter().map(|held| held.id).collect())
    };

    // Each under the ID the store handed out, in the order posted.
    assert_eq!(ids(&mut host, "/held")?, ["1", "2"]);
    assert_eq!(ids(&mut host, "/held?since=3000")?, ["1", "2"]);
    for by_type in [
        "/held/work-item",
        "/held/lease",
        "/records/x",
        "/records/lease?since=0",
    ] {
        let (response, _) = host.fetch(&Request::get(by_type), 5_000);
        assert_eq!(response.status, 404, "{by_type}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 13.6: the store survives the object
// ---------------------------------------------------------------------------

/// **`STOE-host`.** Three records posted are read back after everything
/// the host held in memory is gone. **`STOE-arrival`.** The same key
/// posted again then is replied to with the ID its record was held under,
/// and is not held again: the store kept its ID (R16).
#[test]
fn stoe_host_three_posted_are_held_after_the_object_is_dropped() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = host_over("dev", &sql)?;
    for id in ["w1", "w2", "w3"] {
        let (response, _) = before.fetch(&post(&work_item(id))?, 2_000);
        assert_eq!(response.status, 201);
    }
    // One more step moves nothing: all three wait out a lease.
    before.alarm(2_000);
    let held_before = held(&mut before)?;
    drop(before);

    let mut after = host_over("dev", &sql)?;

    assert_eq!(held(&mut after)?, held_before);
    assert_eq!(held_before.len(), 3);

    let (again, _) = after.fetch(&post(&work_item("w2"))?, 2_500);

    assert_eq!(again.status, 201);
    assert_eq!(body(&again)?, json!({ "id": "2" }));
    assert_eq!(held(&mut after)?, held_before);
    Ok(())
}

/// **`STOE-host`.** A host started again knows when it next needs its
/// alarm from the store alone.
#[test]
fn stoe_host_started_again_asks_for_the_alarm_its_records_need() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = host_over("dev", &sql)?;
    before.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(before.alarm(2_000), Alarm::At(1_802_000));
    drop(before);

    let mut after = host_over("dev", &sql)?;
    let (_, alarm) = after.fetch(&Request::get("/.well-known/stoe.json"), 3_000);

    assert_eq!(alarm, Some(1_802_000));
    Ok(())
}

// ---------------------------------------------------------------------------
// 13.7: `step` on the alarm
// ---------------------------------------------------------------------------

/// **`STOE-step`.** A post that leaves a record with a wake time sets the
/// alarm to it; the alarm firing is a step, and moves the record on.
#[test]
fn stoe_step_post_sets_the_alarm_and_the_alarm_moves_the_record() -> TestResult {
    let (mut host, _) = host("dev")?;

    let (_, alarm) = host.fetch(&post(&work_item("w1"))?, 2_000);

    // Leased: it times out a lease after it was entered.
    assert_eq!(alarm, Some(1_802_000));
    assert_eq!(states(&mut host)?, ["leased"]);

    // An alarm that fires early moves nothing, and asks for the same time.
    let next = host.alarm(2_005);

    assert_eq!(states(&mut host)?, ["leased"]);
    assert_eq!(next, Alarm::At(1_802_000));

    let last = host.alarm(1_802_000);

    // Queued again, with a way out that is open at once: the step returns
    // now.
    assert_eq!(states(&mut host)?, ["queued"]);
    assert_eq!(last, Alarm::At(1_802_000));

    let claimed = host.alarm(1_802_001);

    assert_eq!(states(&mut host)?, ["leased"]);
    assert_eq!(claimed, Alarm::At(3_602_001));
    Ok(())
}

/// **`STOE-step`.** An idle sto has no alarm: none before anything
/// arrives, and none once nothing it holds can move.
#[test]
fn stoe_step_idle_sto_leaves_no_alarm_set() -> TestResult {
    let (mut host, _) = host("ci")?;

    let (_, untouched) = host.fetch(&Request::get("/records/candidate"), 1_000);
    assert_eq!(untouched, None);
    assert_eq!(host.alarm(1_000), Alarm::None);

    let (_, alarm) = host.fetch(&post(&candidate("c1"))?, 2_000);
    assert_eq!(alarm, Some(2_000));
    assert_eq!(states(&mut host)?, ["testing"]);

    let after = host.alarm(2_001);

    assert_eq!(states(&mut host)?, ["admitted"]);
    assert_eq!(after, Alarm::None);
    let (_, later) = host.fetch(&Request::get("/records/candidate"), 9_000);
    assert_eq!(later, None);
    Ok(())
}

/// The alarm is set only when the host needs one sooner than the one it
/// last set: a request does not push a waiting alarm back.
#[test]
fn stoe_step_request_does_not_move_an_alarm_that_is_soon_enough() -> TestResult {
    let (mut host, _) = host("dev")?;
    let (_, first) = host.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(first, Some(1_802_000));

    let (_, waiting) = host.fetch(&Request::get("/records/lease"), 3_000);
    assert_eq!(waiting, None);

    // A new record needs a step later than the alarm that is set.
    let (_, later) = host.fetch(&post(&work_item("w2"))?, 4_000);
    assert_eq!(later, None);

    // That alarm's time has come, so it is not one to wait for: until it
    // has fired, a request asks for it again.
    let (_, due) = host.fetch(&Request::get("/records/lease"), 1_802_001);
    assert_eq!(due, Some(1_802_000));
    Ok(())
}

// ---------------------------------------------------------------------------
// a store that fails
// ---------------------------------------------------------------------------

/// **`STOE-http-submit`** / **`STOE-http-held`.** A post the store could
/// not keep is a 500, as a read of `/held` it could not make is; both
/// carry the store's own words, and the alarm is asked for a second
/// on.
#[test]
fn stoe_host_store_that_fails_is_said_and_tried_again() -> TestResult {
    let (mut host, sql) = host("dev")?;
    sql.fail_after(0);

    let (posted, alarm) = host.fetch(&post(&work_item("w1"))?, 2_000);
    let (read, _) = host.fetch(&Request::get("/held"), 2_000);

    assert_eq!(posted.status, 500);
    assert_eq!(
        body(&posted)?,
        json!({ "error": "record store: sql: the disk is gone" })
    );
    assert_eq!(alarm, Some(3_000));
    assert_eq!(read.status, 500);
    assert_eq!(body(&read)?, json!({ "error": "sql: the disk is gone" }));
    assert_eq!(host.alarm(2_500), Alarm::At(3_500));

    sql.mend();
    assert!(held(&mut host)?.is_empty());
    assert_eq!(host.alarm(3_500), Alarm::None);
    Ok(())
}

/// **`STOE-arrival`** (R16; finding 72). A post whose `sent` row cannot be
/// written keeps nothing of its step: no record, no ID handed out, no
/// `sent` row. The reply is a 500, and the same post sent again is held
/// once, under the ID the first would have had.
#[test]
fn stoe_host_post_whose_sent_row_fails_keeps_nothing_of_its_step() -> TestResult {
    let (mut host, sql) = host("dev")?;
    sql.refuse("INTO sent");

    let (posted, _) = host.fetch(&post(&work_item("w1"))?, 2_000);

    assert_eq!(posted.status, 500);
    assert_eq!(
        body(&posted)?,
        json!({ "error": "record store: sql: the disk is gone" })
    );
    sql.mend();
    for table in ["records", "ids", "numbers", "sent"] {
        let rows = sql.exec(&format!("SELECT * FROM {table}"), Vec::new())?;
        assert!(rows.is_empty(), "{table} holds {rows:?}");
    }
    assert!(held(&mut host)?.is_empty());

    let (again, _) = host.fetch(&post(&work_item("w1"))?, 2_500);

    assert_eq!(again.status, 201);
    assert_eq!(body(&again)?, json!({ "id": "1" }));
    assert_eq!(held(&mut host)?.len(), 1);
    Ok(())
}

/// Finding 126. On a Worker, a post refused is a step like any other: a
/// record that was due moves in it, and the move is kept. Nothing of the
/// refused post itself is written: no record, no ID handed out, no `sent`
/// row; the next record held takes the next ID.
#[test]
fn finding_126_a_refused_post_keeps_the_moves_due_and_nothing_of_itself() -> TestResult {
    let (mut host, sql) = host("dev")?;
    host.fetch(&post(&work_item("w1"))?, 2_000);
    let ids = sql.exec("SELECT * FROM ids", Vec::new())?;

    let mut nowhere = post(&work_item("w2"))?;
    nowhere.query = Some("state=nowhere".to_string());
    let (refused, _) = host.fetch(&nowhere, 1_802_000);

    assert_eq!(refused.status, 422);
    assert_eq!(states(&mut host)?, ["queued"]);
    assert_eq!(sql.exec("SELECT * FROM ids", Vec::new())?, ids);
    assert_eq!(sql.exec("SELECT * FROM records", Vec::new())?.len(), 1);
    assert_eq!(sql.exec("SELECT id FROM sent", Vec::new())?.len(), 1);
    let (again, _) = host.fetch(&post(&work_item("w2"))?, 1_802_001);
    assert_eq!(body(&again)?, json!({ "id": "2" }));
    Ok(())
}

// ---------------------------------------------------------------------------
// what a host is told
// ---------------------------------------------------------------------------

/// **`STOE-host`** / **`STOE-entry`.** What a host is told is data: a
/// weave, as its document, and an address. **`STOE-start`.** A
/// posted record is placed at the start.
#[test]
fn stoe_host_config_reads_the_workers_variables() -> TestResult {
    let config = Config::read(&ci(), " https://ci.test/ ");

    assert!(config.weave.contains("\"admitted\""));
    assert_eq!(config.name, "ci");
    assert_eq!(config.endpoint, "https://ci.test");
    assert!(Host::start(&config, Sqlite::new()?).is_ok());

    let mut dev = Host::start(&Config::read(&dev(), ENDPOINT), Sqlite::new()?)?;
    let (placed, alarm) = dev.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(placed.status, 201, "{:?}", body(&placed));
    // Placed at the start, `queued`, and leased at once: the lease's
    // timeout sets the alarm.
    assert!(alarm.is_some());

    // A Worker knows no weave by name: a name is no weave, and
    // the host does not start.
    let named = Config::read("dev", ENDPOINT);
    let refused = Host::start(&named, Sqlite::new()?)
        .err()
        .unwrap_or_default();
    assert!(refused.starts_with("weave: "), "{refused}");
    Ok(())
}

/// **`STOE-construct`.** A host that cannot start says every reason.
#[test]
fn stoe_host_that_cannot_start_says_why() -> TestResult {
    let sql = Sqlite::new()?;
    let reason = |config: &Config| Host::start(config, sql.clone()).err().unwrap_or_default();
    let config = Config::read(&dev(), ENDPOINT);

    let not_json = Config {
        weave: "{".to_string(),
        ..config.clone()
    };
    // A name that is not one and an endpoint that is not one are two
    // reasons, and both are said.
    let unnamed = Config {
        name: "Not A Name".to_string(),
        endpoint: "ftp://sto.test".to_string(),
        ..config.clone()
    };
    let reasons = reason(&unnamed);
    assert!(reasons.contains("; "), "{reasons}");
    assert!(
        reasons.starts_with("manifest name \"Not A Name\" is empty or is not [a-z0-9-]+"),
        "{reasons}"
    );

    assert!(reason(&not_json).starts_with("weave: "));

    // A weave that does not say its weavecode is not started (decision
    // 0025, point 12).
    let unversioned = Config {
        weave: r#"{ "start": "a", "state": { "a": { "move": [{ "go": "b" }] } } }"#.to_string(),
        ..config.clone()
    };
    assert!(
        reason(&unversioned).starts_with(
            "weave: a weave says the weavecode it is written in, at the top: write \"weavecode\": 1"
        ),
        "{}",
        reason(&unversioned)
    );

    sql.fail_after(0);
    assert_eq!(reason(&config), "record store: sql: the disk is gone");
    Ok(())
}

/// **`STOE-http-manifest`** / **`STOE-host`.** A weave has no name
/// (decision 0020). A Worker names the sto it serves after the endpoint
/// its configuration gives: the first label of its host, which on
/// workers.dev is the Worker's name. The manifest carries it, and a name
/// set on the configuration stands over it.
#[test]
fn stoe_host_worker_names_its_sto_after_its_endpoint() -> TestResult {
    assert_eq!(name_of("https://stoe-dev.example.workers.dev"), "stoe-dev");
    assert_eq!(name_of(" https://ci.test/ "), "ci");
    assert_eq!(name_of("http://runner:8787/"), "runner");
    assert_eq!(name_of("desk.test"), "desk");

    let config = Config::read(&dev(), "https://stoe-dev.example.workers.dev");
    assert_eq!(config.name, "stoe-dev");
    let host = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(host.manifest().name, "stoe-dev");
    assert_eq!(
        host.manifest().id,
        "stoe-dev::https://stoe-dev.example.workers.dev"
    );

    let mut told = config;
    told.name = "dev".to_string();
    assert_eq!(Host::start(&told, Sqlite::new()?)?.manifest().name, "dev");
    Ok(())
}

// ---------------------------------------------------------------------------
// 22.16: a state's command
// ---------------------------------------------------------------------------

/// A change is placed in `checking`, the start, whose command is
/// `command`, run with `run`: it goes to `landing` when the command passed
/// and to `queued` when it failed.
fn checks(command: &Value) -> String {
    json!({
        "weavecode": 1,
        "start": "checking",
        "state": {
            "checking": {
                "run": command,
                "move": [{ "completed": "landing" }, { "failed": "queued" }]
            },
            "landing": {},
            "queued": {}
        }
    })
    .to_string()
}

/// The host for [`checks`] with `command`, given `leaves` in its
/// threading, over `sql`.
fn checking_over(command: &Value, leaves: &Value, sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let document = json!({ "leaves": leaves });
    let config = Config::document(&document.to_string(), &checks(command), ENDPOINT)?;
    Host::start(&config, sql.clone())
}

/// A change of ID `id`.
fn change(id: &str) -> Post {
    carrying(Post::new(id), json!({ "id": id, "size": 3 }))
}

/// **`STOE-verb`** / **`STOE-host`.** A weave whose start has a
/// command gives one container start for each record placed there: named
/// by the command's number, with the line as written, the record as it
/// stands in the state, and the default limit, the threading giving no
/// leaf for the line. It is said once: asked again, there is nothing to
/// start. The record waits in its state.
#[test]
fn stoe_verb_start_with_a_command_is_a_container_start_on_a_worker() -> TestResult {
    let sql = Sqlite::new()?;
    let mut host = checking_over(&json!("./check --strict"), &json!({}), &sql)?;

    let (response, _) = host.fetch(&post(&change("c1"))?, 2_000);
    assert_eq!(response.status, 201, "{}", response.body);
    let (response, _) = host.fetch(&post(&change("c2"))?, 2_000);
    assert_eq!(response.status, 201, "{}", response.body);

    let commands = host.commands();
    assert_eq!(commands.len(), 2);
    let first = &commands[0];
    assert_eq!(first.name(), first.number.to_string());
    assert_ne!(first.number, commands[1].number);
    assert_eq!(first.command, Line::from("./check --strict"));
    assert_eq!(first.file, None);
    assert_eq!(first.limit, DEFAULT_LIMIT);
    assert_eq!(first.record["id"], "c1");
    assert_eq!(first.record["size"], 3);
    let body: Value = serde_json::from_str(&first.body())?;
    assert_eq!(body["number"], first.number);
    assert_eq!(body["command"], "./check --strict");
    assert_eq!(body["file"], Value::Null);
    assert_eq!(body["record"], first.record);
    assert_eq!(body["limit_ms"], 30 * 60 * 1_000);
    assert!(host.commands().is_empty());
    assert_eq!(states(&mut host)?, ["checking", "checking"]);
    Ok(())
}

/// **`STOE-command`** / **`STOE-host`.** The line is looked up as a name in
/// the threading's leaves (R8): the leaf's command and its limit are
/// what the container is told. A leaf that writes only a limit keeps the
/// line, its limit, and the file `leaves/<line>` for the container to look
/// for. A list is told as a list.
#[test]
fn stoe_command_threadings_leaf_is_the_containers_command_on_a_worker() -> TestResult {
    let leaves = json!({ "check": { "command": "scripts/check", "limit": "5m" } });
    let mut host = checking_over(&json!("check"), &leaves, &Sqlite::new()?)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let told = host.commands().remove(0);
    assert_eq!(told.command, Line::from("scripts/check"));
    assert_eq!(told.file, None);
    assert_eq!(told.limit, Duration::from_secs(300));

    let leaves = json!({ "check": { "limit": "2m" } });
    let mut host = checking_over(&json!("check"), &leaves, &Sqlite::new()?)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let told = host.commands().remove(0);
    assert_eq!(told.command, Line::from("check"));
    assert_eq!(told.file.as_deref(), Some("leaves/check"));
    assert_eq!(told.limit, Duration::from_secs(120));

    let mut host = checking_over(&json!(["check", "a b"]), &json!({}), &Sqlite::new()?)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let told = host.commands().remove(0);
    let list = vec!["check".to_string(), "a b".to_string()];
    assert_eq!(told.command, Line::List(list));
    assert_eq!(told.file.as_deref(), Some("leaves/check"));
    let body: Value = serde_json::from_str(&told.body())?;
    assert_eq!(body["command"], json!(["check", "a b"]));
    assert_eq!(body["file"], "leaves/check");
    Ok(())
}

/// What a container object says at the results path of command `number`:
/// `ended`, as JSON.
fn ending(number: u64, ended: &Value) -> Vec<u8> {
    json!({ "number": number, "ended": ended })
        .to_string()
        .into_bytes()
}

/// A command that ran to its end with `status`, printing `stdout` and
/// `stderr`.
fn ran(status: i32, stdout: &str, stderr: &str) -> Value {
    json!({ "ran": { "status": status, "stdout": stdout, "stderr": stderr } })
}

/// A host for [`checks`] with `./check`, holding the change `c1` in
/// `checking`, and the number of its command.
fn one_checking() -> Result<(Host<Sqlite>, Sqlite, u64), Box<dyn Error>> {
    let sql = Sqlite::new()?;
    let mut host = checking_over(&json!("./check"), &json!({}), &sql)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let number = host.commands().remove(0).number;
    Ok((host, sql, number))
}

/// **`STOE-exit`** / **`STOE-host`.** How command N ended, said at the
/// results path with its number and no record (R10), moves the record by
/// its way out: status 0 by `completed`, any other status by `failed`, and a
/// limit that passed, a container that was lost, or one never started by
/// `failed` too. The reply is 204. The end of the command's standard
/// error is a line for the Worker's log with its number, and so is why a
/// command has no exit (R11); a command that wrote nothing there has none.
#[test]
fn stoe_exit_ending_said_at_the_path_moves_the_record_on_a_worker() -> TestResult {
    let (mut host, _, number) = one_checking()?;
    let (response, _) = host.finished(&ending(number, &ran(0, "", "")), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert_eq!(states(&mut host)?, ["landing"]);
    assert!(host.log().is_empty());

    let (mut host, _, number) = one_checking()?;
    let failed = ran(2, "ignored", "first\nlast words\n");
    let (response, _) = host.finished(&ending(number, &failed), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert_eq!(states(&mut host)?, ["queued"]);
    assert_eq!(
        host.log(),
        [format!("sto: command {number}: first\nlast words")]
    );

    let others = [
        (json!("limit"), "ran out of time"),
        (json!({ "lost": 137 }), "status 137"),
        (
            json!({ "not_started": "no image" }),
            "could not be started: no image",
        ),
    ];
    for (ended, says) in others {
        let (mut host, _, number) = one_checking()?;
        let (response, _) = host.finished(&ending(number, &ended), 3_000);
        assert_eq!(response.status, 204, "{}", response.body);
        assert_eq!(states(&mut host)?, ["queued"], "{ended}");
        let log = host.log();
        assert_eq!(log.len(), 1, "{ended}");
        assert!(log[0].starts_with(&format!("sto: command {number}: ")));
        assert!(log[0].contains(says), "{}", log[0]);
    }
    Ok(())
}

/// **`STOE-exit`** / **`STOE-host`.** The same ending said twice moves the
/// record once: the second finds the number no longer the record's, and is
/// shown to nothing. An ending for a number no record holds is shown to
/// nothing: the reply is 204, and no record moves.
#[test]
fn stoe_exit_ending_said_twice_or_for_no_record_moves_nothing_on_a_worker() -> TestResult {
    let (mut host, _, number) = one_checking()?;
    let passed = ending(number, &ran(0, "", ""));
    assert_eq!(host.finished(&passed, 3_000).0.status, 204);
    assert_eq!(states(&mut host)?, ["landing"]);
    let failed = ending(number, &ran(1, "", ""));
    assert_eq!(host.finished(&passed, 4_000).0.status, 204);
    assert_eq!(host.finished(&failed, 4_000).0.status, 204);
    assert_eq!(states(&mut host)?, ["landing"]);

    let (mut host, _, number) = one_checking()?;
    let stranger = ending(number + 1_000, &ran(1, "", ""));
    assert_eq!(host.finished(&stranger, 3_000).0.status, 204);
    assert_eq!(states(&mut host)?, ["checking"]);
    assert!(host.commands().is_empty());
    assert!(host.log().is_empty());
    Ok(())
}

/// **`STOE-host`.** An ending the store could not keep is 503, so the
/// container object says it again, and the record has not moved; said
/// again, it moves. A body that is not one is 422: an ending that carries
/// a record, and an effect envelope with its ending (R10).
#[test]
fn stoe_host_ending_the_store_could_not_keep_is_said_again_on_a_worker() -> TestResult {
    let (mut host, sql, number) = one_checking()?;
    let passed = ending(number, &ran(0, "", ""));
    sql.fail_after(0);
    let (response, _) = host.finished(&passed, 3_000);
    assert_eq!(response.status, 503, "{}", response.body);
    sql.mend();
    assert_eq!(states(&mut host)?, ["checking"]);
    assert_eq!(host.finished(&passed, 3_000).0.status, 204);
    assert_eq!(states(&mut host)?, ["landing"]);

    let effect = json!({ "id": "w1::work", "type": "work" });
    for neither in [
        json!({ "number": number, "ended": "limit", "record": {} }),
        json!({ "effect": effect, "ended": "limit" }),
    ] {
        let (response, _) = host.finished(neither.to_string().as_bytes(), 3_000);
        assert_eq!(response.status, 422);
        assert!(
            response.body.contains("not how a command ended"),
            "{}",
            response.body
        );
    }
    Ok(())
}

/// **`STOE-take`** / **`STOE-exit`.** What the command printed reaches
/// `step`: a `take` that passed replaces the record with it.
#[test]
fn stoe_take_what_the_container_printed_replaces_the_record_on_a_worker() -> TestResult {
    let weave = checks(&json!("./size")).replace("\"run\"", "\"take\"");
    let document = json!({});
    let config = Config::document(&document.to_string(), &weave, ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let number = host.commands().remove(0).number;

    let printed = json!({ "id": "c1", "size": 4 }).to_string();
    let (response, _) = host.finished(&ending(number, &ran(0, &printed, "")), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    let records = held(&mut host)?;
    assert_eq!(records[0]["state"], "landing");
    assert_eq!(records[0]["record"]["size"], 4);
    Ok(())
}

/// **`STOE-gone`** / **`STOE-host`.** A command that ended the way its
/// state writes no way out for leaves its record gone, and the Worker's
/// log has one line for it, with the state it left, as the native host
/// writes it. **`STOE-arrival`.** The host keeps the post's key all the
/// same: the same key sent again is replied to with the ID its record
/// was held under, and is not held again (R16); another key is
/// another record, under another ID.
#[test]
fn stoe_gone_record_is_a_line_in_the_workers_log() -> TestResult {
    let mut weave: Value = serde_json::from_str(&checks(&json!("./check")))?;
    weave["state"]["checking"]["move"] = json!([{ "completed": "landing" }]);
    let document = json!({});
    let config = Config::document(&document.to_string(), &weave.to_string(), ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let number = host.commands().remove(0).number;

    let (response, _) = host.finished(&ending(number, &ran(1, "", "")), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert!(held(&mut host)?.is_empty());
    assert_eq!(
        host.log(),
        ["sto: a record left \"checking\" for nowhere and is gone"]
    );

    let (again, alarm) = host.fetch(&post(&change("c1"))?, 4_000);
    assert_eq!((again.status, body(&again)?), (201, json!({ "id": "1" })));
    assert_eq!(alarm, None);
    assert!(held(&mut host)?.is_empty());
    assert!(host.commands().is_empty());
    let (other, _) = host.fetch(&post(&change("c2"))?, 4_000);
    assert_eq!(body(&other)?, json!({ "id": "2" }));
    assert_eq!(held(&mut host)?.len(), 1);
    Ok(())
}

/// **`STOE-host`** (item 23.23e). A Worker reads its weave from the
/// variable `WEAVE`. `DEFINITION`, its name before, set with no `WEAVE`,
/// is refused in words that say what to set; with neither, `WEAVE` is
/// said to be not set. Either way the Worker replies to nothing.
#[test]
fn stoe_host_worker_reads_its_weave_from_weave_not_definition() {
    let weave = || Some(dev());
    assert_eq!(Config::weave_of(weave(), None), Ok(dev()));
    assert_eq!(Config::weave_of(weave(), weave()), Ok(dev()));
    assert_eq!(
        Config::weave_of(None, weave()),
        Err("DEFINITION is not read: the weave is the variable WEAVE".to_string())
    );
    assert_eq!(
        Config::weave_of(None, None),
        Err("WEAVE: not set".to_string())
    );
}
