//! The Worker's host, driven as a Durable Object drives it: a request, the
//! alarm, the time handed in, and SQLite under it.
//!
//! **`STOL-host`.** The host is plain Rust over a database, so these tests
//! are the object without the Worker: `fetch` is a request arriving,
//! `alarm` is the alarm firing, and dropping the host and starting it again
//! over the same database is the object being dropped from memory. What
//! the host does whatever its store is, is tested once, over the store in
//! memory, in `crates/host/tests/host.rs`; here is what is the Worker's: its
//! variables, its containers and its store in SQLite.

mod support;

use std::error::Error;

use serde_json::{Value, json};
use stol_worker::host::{Alarm, Config, Host, name_of};
use stol_worker::http::{Request, Response};
use stol_worker::sql::Sql;

use support::{Post, Sqlite, carrying, ci, dev};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://stol.test";

/// The host for the stol `stol`, `dev` or `ci`, over `sql`. The Worker is
/// told the stol's name.
fn host_over(stol: &str, sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let weave = if stol == "ci" { ci() } else { dev() };
    let mut config = Config::read(&weave, ENDPOINT);
    config.name = stol.to_string();
    Host::start(&config, sql.clone())
}

/// A host for `stol` over a database of its own.
fn host(stol: &str) -> Result<(Host<Sqlite>, Sqlite), Box<dyn Error>> {
    let sql = Sqlite::new()?;
    Ok((host_over(stol, &sql)?, sql))
}

/// `POST /records` of `post`'s record, with its key.
fn post(post: &Post) -> Result<Request, serde_json::Error> {
    Ok(post.request())
}

fn body(response: &Response) -> Result<Value, serde_json::Error> {
    serde_json::from_str(&response.body)
}

/// The records the host holds: what `GET /records` serves.
fn held(host: &mut Host<Sqlite>) -> Result<Vec<Value>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get("/records"), 0);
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
        json!({ "id": id, "repository": "stol", "red_tests": ["a"] }),
    )
}

// ---------------------------------------------------------------------------
// 13.6: the store survives the object
// ---------------------------------------------------------------------------

/// **`STOL-host`.** Three records posted are read back after everything
/// the host held in memory is gone. **`STOL-arrival`.** The same key
/// posted again then is replied to with the ID its record was held under,
/// and is not held again: the store kept its ID (R16).
#[test]
fn stol_host_three_posted_are_held_after_the_object_is_dropped() -> TestResult {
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

/// **`STOL-host`.** A host started again knows when it next needs its
/// alarm from the store alone.
#[test]
fn stol_host_started_again_asks_for_the_alarm_its_records_need() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = host_over("dev", &sql)?;
    before.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(before.alarm(2_000), Alarm::At(1_802_000));
    drop(before);

    let mut after = host_over("dev", &sql)?;
    let (_, alarm) = after.fetch(&Request::get("/.well-known/stol.json"), 3_000);

    assert_eq!(alarm, Some(1_802_000));
    Ok(())
}

// ---------------------------------------------------------------------------
// a store that fails
// ---------------------------------------------------------------------------

/// **`STOL-http-submit`** / **`STOL-http-held`.** A post the store could
/// not keep is a 500, as a read of `/records` it could not make is; both
/// carry the store's own words, and the alarm is asked for a second
/// on.
#[test]
fn stol_host_store_that_fails_is_said_and_tried_again() -> TestResult {
    let (mut host, sql) = host("dev")?;
    sql.fail_after(0);

    let (posted, alarm) = host.fetch(&post(&work_item("w1"))?, 2_000);
    let (read, _) = host.fetch(&Request::get("/records"), 2_000);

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

/// **`STOL-arrival`** (R16; finding 72). A post whose `sent` row cannot be
/// written keeps nothing of its step: no record, no ID handed out, no
/// `sent` row. The reply is a 500, and the same post sent again is held
/// once, under the ID the first would have had.
#[test]
fn stol_host_post_whose_sent_row_fails_keeps_nothing_of_its_step() -> TestResult {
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

/// **`STOL-host`** / **`STOL-entry`.** What a host is told is data: a
/// weave, as its document, and an address. **`STOL-start`.** A
/// posted record is placed at the start.
#[test]
fn stol_host_config_reads_the_workers_variables() -> TestResult {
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

/// **`STOL-construct`.** A host that cannot start says every reason.
#[test]
fn stol_host_that_cannot_start_says_why() -> TestResult {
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
        endpoint: "ftp://stol.test".to_string(),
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
            "weave: a weave says the weavecode version it is written in, at the top: write \"weavecode\": 0.1"
        ),
        "{}",
        reason(&unversioned)
    );

    sql.fail_after(0);
    assert_eq!(reason(&config), "record store: sql: the disk is gone");
    Ok(())
}

/// **`STOL-http-manifest`** / **`STOL-host`.** A weave has no name
/// (decision 0020). A Worker names the stol it serves after the endpoint
/// its configuration gives: the first label of its host, which on
/// workers.dev is the Worker's name. The manifest carries it, and a name
/// set on the configuration stands over it.
#[test]
fn stol_host_worker_names_its_stol_after_its_endpoint() -> TestResult {
    assert_eq!(name_of("https://stol-dev.example.workers.dev"), "stol-dev");
    assert_eq!(name_of(" https://ci.test/ "), "ci");
    assert_eq!(name_of("http://runner:8787/"), "runner");
    assert_eq!(name_of("desk.test"), "desk");

    let config = Config::read(&dev(), "https://stol-dev.example.workers.dev");
    assert_eq!(config.name, "stol-dev");
    let host = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(host.manifest().name, "stol-dev");
    assert_eq!(
        host.manifest().id,
        "stol-dev::https://stol-dev.example.workers.dev"
    );

    let mut told = config;
    told.name = "dev".to_string();
    assert_eq!(Host::start(&told, Sqlite::new()?)?.manifest().name, "dev");
    Ok(())
}

// ---------------------------------------------------------------------------
// Decision 0045: a Worker runs no command
// ---------------------------------------------------------------------------

/// A weave of three states, each with a command: `checking` runs `check`,
/// `fetching` takes a list whose program is `./fetch`, and `asking`
/// queries `ask`.
fn three_commands() -> String {
    json!({
        "weavecode": 0.1,
        "start": "checking",
        "state": {
            "checking": { "run": "check", "move": [{ "completed": "fetching" }, { "failed": "done" }] },
            "fetching": { "take": ["./fetch", "--all"], "move": [{ "completed": "asking" }, { "failed": "done" }] },
            "asking": { "query": "ask", "move": [{ "completed": "done" }, { "failed": "done" }] },
            "done": {}
        }
    })
    .to_string()
}

/// **`STOL-worker-requests`** / **`STOL-construct`** (decision 0045). A
/// weave with a state that runs a command does not start on a Worker,
/// whatever its threading's leaves say: the reason is one message that
/// lists every such state by its state, its verb and its name, and says
/// where to deploy it instead. Nothing is kept.
#[test]
fn stol_worker_requests_a_weave_with_commands_is_refused_with_every_one() -> TestResult {
    let sql = Sqlite::new()?;
    let leaves = json!({ "leaves": { "check": { "command": "scripts/check" } } });
    let config = Config::document(&leaves.to_string(), &three_commands(), ENDPOINT)?;
    let refused = Host::start(&config, sql.clone()).err().unwrap_or_default();
    assert_eq!(
        refused,
        "a Worker makes requests and runs no command, and these states of the weave run a \
         command: asking: query \"ask\", checking: run \"check\", fetching: take \"./fetch\". \
         Deploy this weave to a place that runs commands: a container or a laptop"
    );
    assert!(
        sql.exec("SELECT name FROM sqlite_master", Vec::new())?
            .is_empty()
    );
    Ok(())
}

/// **`STOL-worker-requests`** (decision 0045). A weave with no command that
/// is a command runs on a Worker as before: a post is placed, moves by
/// its timers, and is served.
#[test]
fn stol_worker_requests_a_weave_with_no_command_runs() -> TestResult {
    let (mut host, _) = host("dev")?;
    let (placed, alarm) = host.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(placed.status, 201, "{:?}", body(&placed));
    assert_eq!(states(&mut host)?, ["leased"]);
    let after = alarm.ok_or("the lease asks for the alarm")?;
    // The lease runs out and the record is queued again, the alarm asked
    // for again to lease it.
    assert!(matches!(host.alarm(after), Alarm::At(_)));
    assert_eq!(states(&mut host)?, ["queued"]);
    Ok(())
}

/// **`STOL-host`** (item 23.23e). A Worker reads its weave from the
/// variable `WEAVE`. `DEFINITION`, its name before, set with no `WEAVE`,
/// is refused in words that say what to set; with neither, `WEAVE` is
/// said to be not set. Either way the Worker replies to nothing.
#[test]
fn stol_host_worker_reads_its_weave_from_weave_not_definition() {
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
