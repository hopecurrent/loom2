//! The Worker's host, driven as a Durable Object drives it: a request, the
//! alarm, the time handed in, and SQLite under it.
//!
//! **`LOOM-host`.** The host is plain Rust over a database, so these tests
//! are the object without the Worker: `fetch` is a request arriving,
//! `alarm` is the alarm firing, and dropping the host and starting it again
//! over the same database is the object being dropped from memory.

mod support;

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::Line;
use loom_engine::construct::Binding;
use loom_engine::host::{DEFAULT_LIMIT, DEFAULT_POLL};
use loom_engine::serve::Poll;
use loom_engine::{Served, Store};
use loom_worker::host::{Alarm, Config, Host, name_of};
use loom_worker::http::{Request, Response};
use loom_worker::upstream::{self, Fetch};
use serde_json::{Value, json};

use support::{Sqlite, carrying, envelope, woven};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://loom.test";

/// **`LOOM-entry`.** What a Worker's `SOURCES` says for the woven
/// definition `loom` polling `upstreams`: each record type the loom takes
/// is bound to the entry state that is for it, posted and from each
/// upstream alike.
fn sources(loom: &str, upstreams: &[&str]) -> String {
    let bound = match loom {
        "dev" => json!({
            "work-item": "queued",
            "work-result": "returned",
            "admission": "admitted",
            "rejection": "rejected"
        }),
        "ci" => json!({ "candidate": "queued" }),
        _ => json!({ "lease": "queued" }),
    };
    let upstreams: serde_json::Map<String, Value> = upstreams
        .iter()
        .map(|address| ((*address).to_string(), bound.clone()))
        .collect();
    json!({ "posted": bound, "upstreams": upstreams }).to_string()
}

/// The host for the definition `loom` over `sql`, polling `upstreams`. The
/// Worker is told the loom's name: the definition's own.
fn host_over(loom: &str, upstreams: &[&str], sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let sources = sources(loom, upstreams);
    let mut config = Config::read(woven(loom), ENDPOINT, &sources, "5s", "")?;
    config.name = loom.to_string();
    Host::start(&config, sql.clone())
}

/// A host for `loom` over a database of its own.
fn host(loom: &str) -> Result<(Host<Sqlite>, Sqlite), Box<dyn Error>> {
    let sql = Sqlite::new()?;
    Ok((host_over(loom, &[], &sql)?, sql))
}

fn post(envelope: &Envelope) -> Result<Request, serde_json::Error> {
    Ok(Request::post("/records", serde_json::to_vec(envelope)?))
}

fn body(response: &Response) -> Result<Value, serde_json::Error> {
    serde_json::from_str(&response.body)
}

/// The records of `record_type` the host serves, as `GET` gives them.
fn served(host: &mut Host<Sqlite>, record_type: &str) -> Result<Vec<Value>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get(&format!("/records/{record_type}")), 0);
    assert_eq!(response.status, 200);
    Ok(serde_json::from_str(&response.body)?)
}

/// The records of `record_type` the host holds, as `GET /held/{type}` gives
/// them.
fn held(host: &mut Host<Sqlite>, record_type: &str) -> Result<Vec<Value>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get(&format!("/held/{record_type}")), 0);
    assert_eq!(response.status, 200);
    Ok(serde_json::from_str(&response.body)?)
}

/// The state of each record of `record_type` the host holds.
fn states(host: &mut Host<Sqlite>, record_type: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let records = held(host, record_type)?;
    Ok(records
        .iter()
        .filter_map(|envelope| envelope["record"]["state"].as_str())
        .map(str::to_string)
        .collect())
}

fn work_item(id: &str) -> Envelope {
    carrying(
        envelope(id, "work-item", 1_000, &[]),
        json!({ "id": id, "repository": "loom2", "red_tests": ["a"] }),
    )
}

fn candidate(id: &str) -> Envelope {
    carrying(
        envelope(id, "candidate", 1_000, &[]),
        json!({ "id": id, "merge_ok": true, "type_ok": true, "lint_ok": true }),
    )
}

// ---------------------------------------------------------------------------
// 13.5: the HTTP surface
// ---------------------------------------------------------------------------

/// **`LOOM-http-manifest`.** The manifest is the definition's, with where
/// the loom runs filled in as the native host fills it in.
#[test]
fn looms_http_manifest_names_the_loom_and_where_it_is() -> TestResult {
    let (mut host, _) = host("dev")?;

    let (response, _) = host.fetch(&Request::get("/.well-known/loom.json"), 0);

    assert_eq!(response.status, 200);
    assert_eq!(response.content_type, Some("application/json"));
    let manifest = body(&response)?;
    assert_eq!(manifest["name"], "dev");
    assert_eq!(manifest["id"], "dev::https://loom.test");
    assert_eq!(manifest["endpoint"], ENDPOINT);
    assert_eq!(
        manifest["consumes"],
        json!(["work-item", "work-result", "admission", "rejection"])
    );
    assert_eq!(manifest["produces"], json!(["lease", "candidate"]));
    Ok(())
}

/// **`LOOM-http-submit`.** A post is a call to `step`: the record is
/// placed and takes its first way out before the result is sent.
#[test]
fn looms_http_submit_posted_record_is_stepped_and_served() -> TestResult {
    let (mut host, _) = host("dev")?;

    let (response, _) = host.fetch(&post(&work_item("w1"))?, 2_000);

    assert_eq!(response.status, 201);
    assert_eq!(body(&response)?, json!({ "id": "w1" }));
    let held = held(&mut host, "work-item")?;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["record"]["state"], "leased");
    assert_eq!(held[0]["record"]["entered_at"], 2_000);
    assert_eq!(held[0]["producedAt"], 1_000);
    let leases = served(&mut host, "lease")?;
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0]["id"], "w1::lease::2000");
    assert_eq!(leases[0]["producedBy"], "dev::https://loom.test");
    assert_eq!(leases[0]["record"]["lease_expiry"], 1_802_000);
    Ok(())
}

/// **`LOOM-http-submit`.** What is wrong with a post is replied to as the
/// native host replies to it: 400 for a shape, 422 for the gate.
#[test]
fn looms_http_submit_shape_and_gate_errors() -> TestResult {
    let (mut host, _) = host("dev")?;
    let mut results = Vec::new();
    let mut unnamed = work_item("");
    let mut untyped = work_item("w");
    untyped.envelope_type = String::new();
    let mut undated = work_item("w");
    undated.produced_at = 0;
    let not_an_object = carrying(work_item("w"), json!(7));
    let not_consumed = envelope("x", "weather", 1_000, &[]);
    unnamed.produced_at = 0;

    for envelope in [unnamed, untyped, undated, not_an_object, not_consumed] {
        let (response, alarm) = host.fetch(&post(&envelope)?, 2_000);
        assert_eq!(alarm, None);
        results.push((response.status, body(&response)?["error"].clone()));
    }

    assert_eq!(results[0], (400, json!("invalid id")));
    assert_eq!(results[1], (400, json!("invalid type")));
    assert_eq!(results[2], (400, json!("invalid producedAt")));
    assert_eq!(results[3], (400, json!("invalid record")));
    assert_eq!(
        results[4],
        (
            422,
            json!(
                "this loom does not consume \"weather\" records: it consumes [\"work-item\", \"work-result\", \"admission\", \"rejection\"]"
            )
        )
    );
    assert!(held(&mut host, "work-item")?.is_empty());
    Ok(())
}

/// **`LOOM-http-poll`.** A poll is by type and strictly after `since`, and
/// replies with what the loom produced: what it holds is read at
/// `/held/{type}`, with no `since`.
#[test]
fn looms_http_poll_is_by_type_and_since() -> TestResult {
    let (mut host, _) = host("dev")?;
    host.fetch(&post(&work_item("w1"))?, 2_000);
    let mut later = work_item("w2");
    later.produced_at = 3_000;
    host.fetch(&post(&later)?, 4_000);

    let ids = |host: &mut Host<Sqlite>, target: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let (response, _) = host.fetch(&Request::get(target), 5_000);
        let envelopes: Vec<Envelope> = serde_json::from_str(&response.body)?;
        Ok(envelopes.into_iter().map(|envelope| envelope.id).collect())
    };

    assert_eq!(
        ids(&mut host, "/records/lease")?,
        ["w1::lease::2000", "w2::lease::4000"]
    );
    assert_eq!(
        ids(&mut host, "/records/lease?since=2000")?,
        ["w2::lease::4000"]
    );
    assert!(ids(&mut host, "/records/lease?since=4000")?.is_empty());
    assert!(ids(&mut host, "/records/work-item")?.is_empty());
    assert!(ids(&mut host, "/records/weather")?.is_empty());
    assert_eq!(ids(&mut host, "/held/work-item")?, ["w1", "w2"]);
    assert_eq!(ids(&mut host, "/held/work-item?since=3000")?, ["w1", "w2"]);
    assert!(ids(&mut host, "/held/lease")?.is_empty());
    Ok(())
}

// ---------------------------------------------------------------------------
// 13.6: the store survives the object
// ---------------------------------------------------------------------------

/// **`LOOM-host`.** Three records posted are polled back after everything
/// the host held in memory is gone, and the same record posted again is
/// the same record.
#[test]
fn looms_host_three_posted_are_polled_after_the_object_is_dropped() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = host_over("dev", &[], &sql)?;
    for id in ["w1", "w2", "w3"] {
        let (response, _) = before.fetch(&post(&work_item(id))?, 2_000);
        assert_eq!(response.status, 201);
    }
    // One more step moves nothing: all three wait out a lease.
    before.alarm(Vec::new(), 2_000);
    let held_before = held(&mut before, "work-item")?;
    let leases_before = served(&mut before, "lease")?;
    drop(before);

    let mut after = host_over("dev", &[], &sql)?;

    assert_eq!(held(&mut after, "work-item")?, held_before);
    assert_eq!(served(&mut after, "lease")?, leases_before);
    assert_eq!(held_before.len(), 3);
    assert_eq!(leases_before.len(), 3);

    let (again, _) = after.fetch(&post(&work_item("w2"))?, 2_500);

    assert_eq!(again.status, 201);
    assert_eq!(held(&mut after, "work-item")?, held_before);
    assert_eq!(served(&mut after, "lease")?, leases_before);
    Ok(())
}

/// **`LOOM-host`.** A host started again knows when it next needs its
/// alarm from the store alone.
#[test]
fn looms_host_started_again_asks_for_the_alarm_its_records_need() -> TestResult {
    let sql = Sqlite::new()?;
    let mut before = host_over("dev", &[], &sql)?;
    before.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(before.alarm(Vec::new(), 2_000), Alarm::At(1_802_000));
    drop(before);

    let mut after = host_over("dev", &[], &sql)?;
    let (_, alarm) = after.fetch(&Request::get("/.well-known/loom.json"), 3_000);

    assert_eq!(alarm, Some(1_802_000));
    Ok(())
}

// ---------------------------------------------------------------------------
// 13.7: `step` on the alarm
// ---------------------------------------------------------------------------

/// **`LOOM-step`.** A post that leaves a record with a wake time sets the
/// alarm to it; the alarm firing is a step, and moves the record on.
#[test]
fn looms_step_post_sets_the_alarm_and_the_alarm_moves_the_record() -> TestResult {
    let (mut host, _) = host("dev")?;

    let (_, alarm) = host.fetch(&post(&work_item("w1"))?, 2_000);

    // Leased: it times out a lease after it was entered.
    assert_eq!(alarm, Some(1_802_000));
    assert_eq!(states(&mut host, "work-item")?, ["leased"]);

    // An alarm that fires early moves nothing, and asks for the same time.
    let next = host.alarm(Vec::new(), 2_005);

    assert_eq!(states(&mut host, "work-item")?, ["leased"]);
    assert_eq!(next, Alarm::At(1_802_000));

    let last = host.alarm(Vec::new(), 1_802_000);

    // Queued again, with a way out that is open at once: the step returns
    // now.
    assert_eq!(states(&mut host, "work-item")?, ["queued"]);
    assert_eq!(last, Alarm::At(1_802_000));

    let claimed = host.alarm(Vec::new(), 1_802_001);

    assert_eq!(states(&mut host, "work-item")?, ["leased"]);
    assert_eq!(claimed, Alarm::At(3_602_001));
    Ok(())
}

/// **`LOOM-step`.** An idle loom has no alarm: none before anything
/// arrives, and none once nothing it holds can move.
#[test]
fn looms_step_idle_loom_leaves_no_alarm_set() -> TestResult {
    let (mut host, _) = host("ci")?;

    let (_, untouched) = host.fetch(&Request::get("/records/candidate"), 1_000);
    assert_eq!(untouched, None);
    assert_eq!(host.alarm(Vec::new(), 1_000), Alarm::None);

    let (_, alarm) = host.fetch(&post(&candidate("c1"))?, 2_000);
    assert_eq!(alarm, Some(2_000));
    assert_eq!(states(&mut host, "candidate")?, ["testing"]);

    let after = host.alarm(Vec::new(), 2_001);

    assert_eq!(states(&mut host, "candidate")?, ["admitted"]);
    assert_eq!(served(&mut host, "admission")?.len(), 1);
    assert_eq!(after, Alarm::None);
    let (_, later) = host.fetch(&Request::get("/records/candidate"), 9_000);
    assert_eq!(later, None);
    Ok(())
}

/// The alarm is set only when the host needs one sooner than the one it
/// last set: a request does not push a waiting alarm back.
#[test]
fn looms_step_request_does_not_move_an_alarm_that_is_soon_enough() -> TestResult {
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
// upstreams
// ---------------------------------------------------------------------------

/// An upstream that replies from what the test wrote, and says what it was
/// asked.
#[derive(Default)]
struct Canned {
    pages: RefCell<HashMap<String, String>>,
    asked: RefCell<Vec<String>>,
}

impl Canned {
    fn serve(&self, url: &str, page: &Value) {
        self.pages
            .borrow_mut()
            .insert(url.to_string(), page.to_string());
    }

    fn asked(&self) -> Vec<String> {
        self.asked.borrow_mut().drain(..).collect()
    }
}

impl Fetch for Canned {
    async fn get(&self, url: &str) -> Result<String, String> {
        self.asked.borrow_mut().push(url.to_string());
        let page = self.pages.borrow().get(url).cloned();
        page.ok_or_else(|| "status 404".to_string())
    }

    async fn post(&self, url: &str, body: String) -> Result<(), String> {
        self.asked.borrow_mut().push(format!("POST {url} {body}"));
        let taken = self.pages.borrow().contains_key(url);
        taken.then_some(()).ok_or_else(|| "status 404".to_string())
    }
}

const DEV: &str = "http://dev.test";

fn dev_manifest() -> Value {
    json!({
        "name": "dev",
        "id": "dev::http://dev.test",
        "consumes": ["work-item"],
        "produces": ["lease", "candidate"],
        "gate": "",
        "endpoint": DEV,
    })
}

fn lease(id: &str, produced_at: u64) -> Value {
    json!({
        "id": id,
        "type": "lease",
        "schemaVersion": 1,
        "producedBy": "dev::http://dev.test",
        "producedAt": produced_at,
        "dependsOn": [],
        "record": { "id": id, "red_tests": ["a"] },
    })
}

/// The alarm firing: poll, then hand the host what arrived.
async fn fire(host: &mut Host<Sqlite>, upstream: &Canned, now: u64) -> Alarm {
    let polled = upstream::poll(upstream, host.polls()).await;
    host.alarm(polled, now)
}

// ---------------------------------------------------------------------------
// 17.4: a notification
// ---------------------------------------------------------------------------

/// A `POST /notify` saying it is from `from`.
fn notify(from: &str) -> Request {
    Request::post("/notify", json!({ "from": from }).to_string())
}

/// A runner loom with the dev loom at [`DEV`] as its upstream and no
/// regular poll.
fn notified_runner(sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let sources = sources("runner", &[DEV]);
    let config = Config::read(woven("runner"), ENDPOINT, &sources, "off", "")?;
    assert_eq!(config.poll, Poll::Off);
    Host::start(&config, sql.clone())
}

/// **`LOOM-host`.** A loom whose poll is off sets no alarm to poll by: idle,
/// it has none, before a request and after an alarm. A notification from
/// its upstream sets the alarm to now, and that alarm polls the upstream
/// and steps with what arrived. Then nothing is left to poll.
#[tokio::test]
async fn looms_host_notification_sets_the_alarm_to_now_and_idle_has_none() -> TestResult {
    let mut host = notified_runner(&Sqlite::new()?)?;
    let dev = Canned::default();
    dev.serve("http://dev.test/.well-known/loom.json", &dev_manifest());
    dev.serve(
        "http://dev.test/records/lease?since=0",
        &json!([lease("w1::lease", 5_000)]),
    );

    // Idle: no alarm, and an alarm that fires anyway asks no upstream.
    let (_, idle) = host.fetch(&Request::get("/records/lease"), 1_000);
    assert_eq!(idle, None);
    assert!(host.polls().is_empty());
    assert_eq!(fire(&mut host, &dev, 1_500).await, Alarm::None);
    assert_eq!(dev.asked(), [""; 0]);

    // The address is the upstream's with or without its trailing slash.
    let (result, alarm) = host.fetch(&notify("http://dev.test/"), 2_000);
    assert_eq!(result.status, 204);
    assert_eq!(result.content_type, None);
    assert_eq!(result.body, "");
    assert_eq!(alarm, Some(2_000));

    let next = fire(&mut host, &dev, 2_001).await;
    assert_eq!(
        dev.asked(),
        [
            "http://dev.test/.well-known/loom.json",
            "http://dev.test/records/lease?since=0"
        ]
    );
    assert_eq!(states(&mut host, "lease")?, ["working"]);
    // The alarm is for the lease's own time limit, half an hour on, and
    // for no poll: nothing is left to ask.
    assert_eq!(next, Alarm::At(2_001 + 30 * 60 * 1_000));
    assert!(host.polls().is_empty());
    Ok(())
}

/// **`LOOM-host`.** A notification from an address that is not one of the
/// loom's upstreams does nothing: no alarm is asked for and no upstream is
/// polled. So does a body that is no notification. Each is replied to as one
/// from an upstream is. Any other method is refused as the path's.
#[test]
fn looms_host_notification_from_a_stranger_does_nothing() -> TestResult {
    let mut host = notified_runner(&Sqlite::new()?)?;
    let (from_upstream, _) = host.fetch(&notify(DEV), 1_000);
    assert_eq!(host.polls().len(), 1);

    let strangers = [
        notify("http://stranger.test"),
        notify(ENDPOINT),
        Request::post("/notify", "{"),
        Request::post("/notify", r#"{ "from": 7 }"#),
        Request::post("/notify", ""),
    ];
    for request in &strangers {
        let (result, alarm) = host.fetch(request, 2_000);
        assert_eq!(result, from_upstream);
        assert_eq!(alarm, None);
        assert!(host.polls().is_empty());
        assert_eq!(host.alarm(Vec::new(), 2_000), Alarm::None);
    }

    let (wrong, _) = host.fetch(&Request::get("/notify"), 3_000);
    assert_eq!(wrong.status, 405);
    assert_eq!(wrong.allow, Some("POST"));
    Ok(())
}

/// **`LOOM-host`.** A notification that arrives while the alarm is polling
/// is not lost with it: the alarm asks to fire again at once, and polls the
/// upstream then. An alarm whose step the store could not keep polls the
/// same upstreams again, though the poll is off.
#[tokio::test]
async fn looms_host_notification_during_an_alarm_is_for_the_next() -> TestResult {
    let sql = Sqlite::new()?;
    let mut host = notified_runner(&sql)?;
    let dev = Canned::default();
    host.fetch(&notify(DEV), 1_000);

    let polled = upstream::poll(&dev, host.polls()).await;
    let (_, during) = host.fetch(&notify(DEV), 1_001);
    assert_eq!(during, Some(1_001));
    assert_eq!(host.alarm(polled, 1_002), Alarm::At(1_002));

    let polled = upstream::poll(&dev, host.polls()).await;
    assert_eq!(polled.len(), 1);
    sql.fail_after(0);
    assert_eq!(host.alarm(polled, 1_003), Alarm::At(2_003));
    sql.mend();
    assert_eq!(host.polls().len(), 1);
    assert_eq!(host.alarm(Vec::new(), 2_003), Alarm::None);
    Ok(())
}

/// **`LOOM-host`.** A step that produced something a downstream could poll
/// is one notification to each downstream the host was told, however many
/// records it produced, saying where the loom is reached and carrying no
/// record. One that is not taken is a line for the log and is not sent
/// again. A step that produced nothing to poll notifies nobody.
#[tokio::test]
async fn looms_host_step_that_produced_notifies_each_downstream_once() -> TestResult {
    let bound = sources("dev", &[]);
    let downstreams = r#"["http://ci.test", "http://runner.test/"]"#;
    let config = Config::read(woven("dev"), ENDPOINT, &bound, "off", downstreams)?;
    let mut dev = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(dev.notifications(), None);

    // Two records leased, and so two leases produced, before anyone asks.
    dev.fetch(&post(&work_item("w1"))?, 2_000);
    dev.fetch(&post(&work_item("w2"))?, 2_000);
    let notifications = dev.notifications().ok_or("nothing to notify")?;
    assert_eq!(notifications.from, ENDPOINT);
    assert_eq!(notifications.to, ["http://ci.test", "http://runner.test"]);
    assert_eq!(dev.notifications(), None);

    let network = Canned::default();
    network.serve("http://ci.test/notify", &json!(null));
    let lost = upstream::notify(&network, &notifications).await;
    assert_eq!(
        network.asked(),
        [
            r#"POST http://ci.test/notify {"from":"https://loom.test"}"#,
            r#"POST http://runner.test/notify {"from":"https://loom.test"}"#,
        ]
    );
    assert_eq!(
        lost,
        ["a notification to http://runner.test was lost: status 404"]
    );

    // The same record again is no step, and a poll produces nothing.
    dev.fetch(&post(&work_item("w1"))?, 3_000);
    dev.fetch(&Request::get("/records/lease"), 3_000);
    assert_eq!(dev.notifications(), None);

    // A host told no downstream has nobody to notify.
    let (mut alone, _) = host("dev")?;
    alone.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(alone.notifications(), None);

    // An effect is the host's own business: the runner's `work` is no news.
    let mut runner = Host::start(
        &Config::read(
            woven("runner"),
            ENDPOINT,
            &sources("runner", &[]),
            "",
            downstreams,
        )?,
        Sqlite::new()?,
    )?;
    let (taken, _) = runner.fetch(
        &post(&carrying(
            envelope("w1::lease", "lease", 1_000, &[]),
            json!({ "id": "w1::lease", "red_tests": ["a"] }),
        ))?,
        2_000,
    );
    assert_eq!(taken.status, 201);
    assert_eq!(runner.store().produced_of("work", 0)?.len(), 1);
    assert_eq!(runner.notifications(), None);
    Ok(())
}

/// **`LOOM-envelope-poll`** / **`LOOM-effects`** / **`LOOM-entry`.** The
/// alarm polls each upstream for the types bound for it and steps with what
/// arrived, each placed in the entry state bound for that upstream. The
/// effect the step produced has no leaf here: it is kept, and not served.
#[tokio::test]
async fn looms_host_alarm_polls_upstreams_and_steps_with_what_arrived() -> TestResult {
    let sql = Sqlite::new()?;
    let mut host = host_over("runner", &["http://dev.test/"], &sql)?;
    let dev = Canned::default();
    dev.serve("http://dev.test/.well-known/loom.json", &dev_manifest());
    dev.serve(
        "http://dev.test/records/lease?since=0",
        &json!([lease("w1::lease", 5_000), lease("w2::lease", 4_000)]),
    );
    dev.serve("http://dev.test/records/lease?since=5000", &json!([]));

    // A loom with an upstream needs its alarm from the first request on.
    let (_, first) = host.fetch(&Request::get("/.well-known/loom.json"), 1_000);
    assert_eq!(first, Some(6_000));

    let next = fire(&mut host, &dev, 6_000).await;

    // The runner consumes more than leases; only a lease is bound for dev.
    assert_eq!(
        dev.asked(),
        [
            "http://dev.test/.well-known/loom.json",
            "http://dev.test/records/lease?since=0"
        ]
    );
    assert_eq!(states(&mut host, "lease")?, ["working", "working"]);
    assert_eq!(next, Alarm::At(11_000));
    // The effect is kept where a result to it finds its record: an
    // result names the effect envelope, and so the lease that produced it.
    let work = host.store().produced_of("work", 0)?;
    assert_eq!(work.len(), 2);
    let result = envelope("an-result", "worked", 7_000, &[&work[0].id]);
    assert_eq!(
        host.store()
            .named(&result)?
            .map(|held| held.id().to_string()),
        Some("w1::lease".to_string())
    );
    assert!(served(&mut host, "work")?.is_empty());

    // The manifest is not asked for twice, and the poll carries on from
    // the highest `producedAt` handed over.
    fire(&mut host, &dev, 11_000).await;
    assert_eq!(dev.asked(), ["http://dev.test/records/lease?since=5000"]);

    // The cursor is the store's: a host started again carries on from it.
    drop(host);
    let mut again = host_over("runner", &["http://dev.test/"], &sql)?;
    fire(&mut again, &dev, 16_000).await;
    assert_eq!(
        dev.asked(),
        [
            "http://dev.test/.well-known/loom.json",
            "http://dev.test/records/lease?since=5000"
        ]
    );
    Ok(())
}

/// **`LOOM-weave-cycle`.** An upstream that cannot be asked costs nothing
/// but that poll: nothing arrives, its cursor stays, and it is asked again
/// one poll interval on.
#[tokio::test]
async fn looms_host_upstream_that_cannot_be_asked_is_asked_again() -> TestResult {
    let sql = Sqlite::new()?;
    let mut host = host_over("runner", &["http://dev.test", "http://other.test"], &sql)?;
    let dev = Canned::default();

    // Nothing replies at all.
    assert_eq!(fire(&mut host, &dev, 1_000).await, Alarm::At(6_000));
    assert_eq!(
        dev.asked(),
        [
            "http://dev.test/.well-known/loom.json",
            "http://other.test/.well-known/loom.json"
        ]
    );

    // The manifest replies; the records do not.
    dev.serve("http://dev.test/.well-known/loom.json", &dev_manifest());
    assert_eq!(fire(&mut host, &dev, 6_000).await, Alarm::At(11_000));
    assert!(held(&mut host, "lease")?.is_empty());
    assert_eq!(host.store().cursor(DEV)?, 0);

    // A body that is not envelopes is no reply either.
    dev.serve("http://dev.test/records/lease?since=0", &json!({ "no": 1 }));
    fire(&mut host, &dev, 11_000).await;
    assert_eq!(host.store().cursor(DEV)?, 0);

    dev.serve(
        "http://dev.test/records/lease?since=0",
        &json!([lease("w1::lease", 5_000)]),
    );
    fire(&mut host, &dev, 16_000).await;
    assert_eq!(states(&mut host, "lease")?, ["working"]);
    assert_eq!(host.store().cursor(DEV)?, 5_000);
    assert_eq!(host.store().cursor("http://other.test")?, 0);
    Ok(())
}

// ---------------------------------------------------------------------------
// a store that fails
// ---------------------------------------------------------------------------

/// **`LOOM-http-submit`** / **`LOOM-http-poll`.** A post the store could
/// not keep is a 500, as a poll it could not read is;
/// both carry the store's own words, and the alarm is asked for a second
/// on.
#[test]
fn looms_host_store_that_fails_is_said_and_tried_again() -> TestResult {
    let (mut host, sql) = host("dev")?;
    sql.fail_after(0);

    let (posted, alarm) = host.fetch(&post(&work_item("w1"))?, 2_000);
    let (polled, _) = host.fetch(&Request::get("/records/lease"), 2_000);
    let (read, _) = host.fetch(&Request::get("/held/work-item"), 2_000);

    assert_eq!(posted.status, 500);
    assert_eq!(
        body(&posted)?,
        json!({ "error": "record store: sql: the disk is gone" })
    );
    assert_eq!(alarm, Some(3_000));
    assert_eq!(polled.status, 500);
    assert_eq!(body(&polled)?, json!({ "error": "sql: the disk is gone" }));
    assert_eq!(read.status, 500);
    assert_eq!(body(&read)?, json!({ "error": "sql: the disk is gone" }));
    assert_eq!(host.alarm(Vec::new(), 2_500), Alarm::At(3_500));

    sql.mend();
    assert!(held(&mut host, "work-item")?.is_empty());
    assert_eq!(host.alarm(Vec::new(), 3_500), Alarm::None);
    Ok(())
}

/// A step the store kept whose cursor it could not keep is tried again:
/// the upstream is polled from where it was, and what arrives a second
/// time changes nothing.
#[tokio::test]
async fn looms_host_cursor_that_cannot_be_kept_is_polled_again() -> TestResult {
    let sql = Sqlite::new()?;
    let mut host = host_over("ci", &[DEV], &sql)?;
    let dev = Canned::default();
    dev.serve("http://dev.test/.well-known/loom.json", &dev_manifest());
    dev.serve("http://dev.test/records/candidate?since=0", &json!([]));
    let polled = upstream::poll(&dev, host.polls()).await;
    let mut moved = polled.clone();
    moved[0].cursor = 7_000;

    // The step reads what is due and when to wake; the cursor is next.
    sql.fail_after(2);
    assert_eq!(host.alarm(moved.clone(), 1_000), Alarm::At(2_000));
    sql.mend();
    assert_eq!(host.store().cursor(DEV)?, 0);

    sql.fail_after(3);
    assert_eq!(host.alarm(moved.clone(), 2_000), Alarm::At(3_000));
    sql.mend();
    assert_eq!(host.store().cursor(DEV)?, 0);

    assert_eq!(host.alarm(moved, 3_000), Alarm::At(8_000));
    assert_eq!(host.store().cursor(DEV)?, 7_000);
    // A cursor that has not moved is not written again.
    sql.fail_after(3);
    assert_eq!(host.alarm(polled, 8_000), Alarm::At(9_000));
    Ok(())
}

/// **`LOOM-envelope-poll`.** An upstream whose cursor cannot be read is
/// not polled this time, rather than polled from the epoch, which would
/// fetch everything it ever produced. Once the store reads again, it is
/// polled from where it was.
#[test]
fn looms_envelope_poll_cursor_that_cannot_be_read_leaves_the_upstream_out() -> TestResult {
    let sql = Sqlite::new()?;
    let mut host = host_over("ci", &[DEV], &sql)?;
    host.store().set_cursor(DEV, 7_000)?;
    assert_eq!(host.polls()[0].cursor, 7_000);

    sql.fail_after(0);
    assert!(host.polls().is_empty());

    sql.mend();
    assert_eq!(host.polls()[0].cursor, 7_000);
    Ok(())
}

// ---------------------------------------------------------------------------
// what a host is told
// ---------------------------------------------------------------------------

/// **`LOOM-host`** / **`LOOM-entry`.** What a host is told is data: a
/// definition, as its document, an address, the state each record type
/// from each source is placed in, and how often to poll. An upstream's
/// address is kept without its trailing slash. **`LOOM-start`.** With
/// nothing bound there is no upstream, and a posted record is placed at the
/// start.
#[test]
fn looms_host_config_reads_the_workers_variables() -> TestResult {
    let config = Config::read(
        woven("ci"),
        " https://ci.test/ ",
        r#"{
            "posted": { "candidate": "queued" },
            "upstreams": {
                "http://b.test/": { "candidate": "queued" },
                "http://a.test": { "candidate": "queued", "note": "queued" }
            }
        }"#,
        " 2m ",
        r#"["https://dev.test/", " https://runner.test "]"#,
    )?;

    assert!(config.definition.contains("\"admitted\""));
    assert_eq!(config.name, "ci");
    assert_eq!(config.endpoint, "https://ci.test");
    assert_eq!(
        config.bindings,
        [
            Binding::posted("candidate", "queued"),
            Binding::upstream("http://a.test", "candidate", "queued"),
            Binding::upstream("http://a.test", "note", "queued"),
            Binding::upstream("http://b.test", "candidate", "queued"),
        ]
    );
    assert_eq!(config.poll, Poll::Every(Duration::from_secs(120)));
    assert_eq!(config.notify, ["https://dev.test", "https://runner.test"]);
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let asked: Vec<(String, Vec<String>)> = host
        .polls()
        .into_iter()
        .map(|polling| (polling.endpoint, polling.types))
        .collect();
    assert_eq!(
        asked,
        [
            (
                "http://a.test".to_string(),
                vec!["candidate".to_string(), "note".to_string()]
            ),
            ("http://b.test".to_string(), vec!["candidate".to_string()]),
        ]
    );

    let bare = Config::read(woven("runner"), "https://r.test", "", "", "")?;
    assert!(bare.bindings.is_empty());
    assert_eq!(bare.poll, Poll::Every(DEFAULT_POLL));
    assert!(bare.notify.is_empty());
    let mut unbound = Host::start(
        &Config::read(woven("dev"), ENDPOINT, " ", "", "")?,
        Sqlite::new()?,
    )?;
    assert!(unbound.polls().is_empty());
    let (placed, alarm) = unbound.fetch(&post(&work_item("w1"))?, 2_000);
    assert_eq!(placed.status, 201, "{:?}", body(&placed));
    // Placed at the start, `queued`, and leased at once: the lease's
    // timeout sets the alarm.
    assert!(alarm.is_some());

    let misspelt = Config::read(woven("dev"), ENDPOINT, r#"{ "post": {} }"#, "", "");
    assert!(misspelt.is_err_and(|error| error.starts_with("SOURCES: unknown field `post`")),);

    // A Worker knows no definition by name: a name is no definition, and
    // the host does not start.
    let named = Config::read("dev", ENDPOINT, "", "", "")?;
    let refused = Host::start(&named, Sqlite::new()?)
        .err()
        .unwrap_or_default();
    assert!(refused.starts_with("definition: "), "{refused}");
    let unreadable =
        Config::read(woven("dev"), ENDPOINT, "", "soon", "").map_err(|error| error.len() > 6);
    assert_eq!(unreadable, Err(true));
    assert!(
        Config::read(woven("dev"), ENDPOINT, "", "soon", "")
            .is_err_and(|error| error.starts_with("POLL: "))
    );
    Ok(())
}

/// **`LOOM-construct`.** A host that cannot start says every reason.
#[test]
fn looms_host_that_cannot_start_says_why() -> TestResult {
    let sql = Sqlite::new()?;
    let reason = |config: &Config| Host::start(config, sql.clone()).err().unwrap_or_default();
    let config = Config::read(woven("dev"), ENDPOINT, "", "", "")?;

    let not_json = Config {
        definition: "{".to_string(),
        ..config.clone()
    };
    let nowhere = Config {
        endpoint: String::new(),
        bindings: vec![Binding::upstream("ftp://dev.test", "admission", "admitted")],
        ..config.clone()
    };
    // **`LOOM-entry`.** A source bound to a state the loom does not have
    // stops the host starting.
    let no_state = Config {
        bindings: vec![Binding::upstream("http://ci.test", "admission", "nowhere")],
        ..config.clone()
    };
    assert_eq!(
        reason(&no_state),
        "upstream \"http://ci.test\": \"admission\" records are bound to \"nowhere\", which is not a state the loom has"
    );

    assert!(reason(&not_json).starts_with("definition: "));
    let reasons = reason(&nowhere);
    assert!(reasons.contains("; "), "{reasons}");
    assert!(reasons.contains("ftp://dev.test"), "{reasons}");

    sql.fail_after(0);
    assert_eq!(reason(&config), "record store: sql: the disk is gone");
    Ok(())
}

/// Every effect a definition names is declared by this host, so a
/// definition with effects starts; none is carried out.
#[test]
fn looms_effects_definition_with_effects_starts_with_no_leaf() -> TestResult {
    let (host, _) = host("runner")?;

    assert_eq!(host.manifest().name, "runner");
    Ok(())
}

/// **`LOOM-http-manifest`** / **`LOOM-host`.** A definition has no name
/// (decision 0020). A Worker names the loom it serves after the endpoint
/// its configuration gives: the first label of its host, which on
/// workers.dev is the Worker's name. The manifest carries it, and a name
/// set on the configuration stands over it.
#[test]
fn looms_host_worker_names_its_loom_after_its_endpoint() -> TestResult {
    assert_eq!(name_of("https://loom-dev.example.workers.dev"), "loom-dev");
    assert_eq!(name_of(" https://ci.test/ "), "ci");
    assert_eq!(name_of("http://runner:8787/"), "runner");
    assert_eq!(name_of("desk.test"), "desk");

    let config = Config::read(
        woven("dev"),
        "https://loom-dev.example.workers.dev",
        "",
        "",
        "",
    )?;
    assert_eq!(config.name, "loom-dev");
    let host = Host::start(&config, Sqlite::new()?)?;
    assert_eq!(host.manifest().name, "loom-dev");
    assert_eq!(
        host.manifest().id,
        "loom-dev::https://loom-dev.example.workers.dev"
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
        "start": "checking",
        "state": {
            "checking": {
                "run": command,
                "move": [{ "passed": "landing" }, { "failed": "queued" }]
            },
            "landing": {},
            "queued": {}
        },
        "consumes": ["change"],
        "produces": []
    })
    .to_string()
}

/// The host for [`checks`] with `command`, given `leaves` in its host
/// document, over `sql`.
fn checking_over(command: &Value, leaves: &Value, sql: &Sqlite) -> Result<Host<Sqlite>, String> {
    let document = json!({ "posted": { "change": "checking" }, "poll": "off", "leaves": leaves });
    let config = Config::document(&document.to_string(), &checks(command), ENDPOINT)?;
    Host::start(&config, sql.clone())
}

/// A change of ID `id`.
fn change(id: &str) -> Envelope {
    carrying(
        envelope(id, "change", 1_000, &[]),
        json!({ "id": id, "size": 3 }),
    )
}

/// **`LOOM-verb`** / **`LOOM-host`.** A definition whose start has a
/// command gives one container start for each record placed there: named
/// by the command's number, with the line as written, the record as it
/// stands in the state, and the default limit, the host document giving no
/// leaf for the line. It is said once: asked again, there is nothing to
/// start. The record waits in its state.
#[test]
fn looms_verb_start_with_a_command_is_a_container_start_on_a_worker() -> TestResult {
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
    assert_eq!(states(&mut host, "change")?, ["checking", "checking"]);
    Ok(())
}

/// **`LOOM-command`** / **`LOOM-host`.** The line is looked up as a name in
/// the host document's leaves (R8): the leaf's command and its limit are
/// what the container is told. A leaf that writes only a limit keeps the
/// line, its limit, and the file `leaves/<line>` for the container to look
/// for. A list is told as a list.
#[test]
fn looms_command_host_documents_leaf_is_the_containers_command_on_a_worker() -> TestResult {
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

/// **`LOOM-exit`** / **`LOOM-host`.** How command N ended, said at the
/// results path with its number and no record (R10), moves the record by
/// its way out: status 0 by `passed`, any other status by `failed`, and a
/// limit that passed, a container that was lost, or one never started by
/// `failed` too. The reply is 204. The end of the command's standard
/// error is a line for the Worker's log with its number, and so is why a
/// command has no exit (R11); a command that wrote nothing there has none.
#[test]
fn looms_exit_ending_said_at_the_path_moves_the_record_on_a_worker() -> TestResult {
    let (mut host, _, number) = one_checking()?;
    let (response, _) = host.finished(&ending(number, &ran(0, "", "")), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert_eq!(states(&mut host, "change")?, ["landing"]);
    assert!(host.log().is_empty());

    let (mut host, _, number) = one_checking()?;
    let failed = ran(2, "ignored", "first\nlast words\n");
    let (response, _) = host.finished(&ending(number, &failed), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert_eq!(states(&mut host, "change")?, ["queued"]);
    assert_eq!(
        host.log(),
        [format!("loom: command {number}: first\nlast words")]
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
        assert_eq!(states(&mut host, "change")?, ["queued"], "{ended}");
        let log = host.log();
        assert_eq!(log.len(), 1, "{ended}");
        assert!(log[0].starts_with(&format!("loom: command {number}: ")));
        assert!(log[0].contains(says), "{}", log[0]);
    }
    Ok(())
}

/// **`LOOM-exit`** / **`LOOM-host`.** The same ending said twice moves the
/// record once: the second finds the number no longer the record's, and is
/// shown to nothing. An ending for a number no record holds is shown to
/// nothing: the reply is 204, and no record moves.
#[test]
fn looms_exit_ending_said_twice_or_for_no_record_moves_nothing_on_a_worker() -> TestResult {
    let (mut host, _, number) = one_checking()?;
    let passed = ending(number, &ran(0, "", ""));
    assert_eq!(host.finished(&passed, 3_000).0.status, 204);
    assert_eq!(states(&mut host, "change")?, ["landing"]);
    let failed = ending(number, &ran(1, "", ""));
    assert_eq!(host.finished(&passed, 4_000).0.status, 204);
    assert_eq!(host.finished(&failed, 4_000).0.status, 204);
    assert_eq!(states(&mut host, "change")?, ["landing"]);

    let (mut host, _, number) = one_checking()?;
    let stranger = ending(number + 1_000, &ran(1, "", ""));
    assert_eq!(host.finished(&stranger, 3_000).0.status, 204);
    assert_eq!(states(&mut host, "change")?, ["checking"]);
    assert!(host.commands().is_empty());
    assert!(host.log().is_empty());
    Ok(())
}

/// **`LOOM-host`.** An ending the store could not keep is 503, so the
/// container object says it again, and the record has not moved; said
/// again, it moves. A body that is not one is 422: an ending that carries
/// a record, and an effect envelope with its ending (R10).
#[test]
fn looms_host_ending_the_store_could_not_keep_is_said_again_on_a_worker() -> TestResult {
    let (mut host, sql, number) = one_checking()?;
    let passed = ending(number, &ran(0, "", ""));
    sql.fail_after(0);
    let (response, _) = host.finished(&passed, 3_000);
    assert_eq!(response.status, 503, "{}", response.body);
    sql.mend();
    assert_eq!(states(&mut host, "change")?, ["checking"]);
    assert_eq!(host.finished(&passed, 3_000).0.status, 204);
    assert_eq!(states(&mut host, "change")?, ["landing"]);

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

/// **`LOOM-take`** / **`LOOM-exit`.** What the command printed reaches
/// `step`: a `take` that passed replaces the record with it.
#[test]
fn looms_take_what_the_container_printed_replaces_the_record_on_a_worker() -> TestResult {
    let definition = checks(&json!("./size")).replace("\"run\"", "\"take\"");
    let document = json!({ "posted": { "change": "checking" }, "poll": "off" });
    let config = Config::document(&document.to_string(), &definition, ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let number = host.commands().remove(0).number;

    let printed = json!({ "id": "c1", "size": 4 }).to_string();
    let (response, _) = host.finished(&ending(number, &ran(0, &printed, "")), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    let records = held(&mut host, "change")?;
    assert_eq!(records[0]["record"]["state"], "landing");
    assert_eq!(records[0]["record"]["size"], 4);
    Ok(())
}

/// **`LOOM-gone`** / **`LOOM-host`.** A command that ended the way its
/// state writes no way out for leaves its record gone, and the Worker's
/// log has one line for it, with the state it left, as the native host
/// writes it.
#[test]
fn looms_gone_record_is_a_line_in_the_workers_log() -> TestResult {
    let mut definition: Value = serde_json::from_str(&checks(&json!("./check")))?;
    definition["state"]["checking"]["move"] = json!([{ "passed": "landing" }]);
    let document = json!({ "posted": { "change": "checking" }, "poll": "off" });
    let config = Config::document(&document.to_string(), &definition.to_string(), ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    host.fetch(&post(&change("c1"))?, 2_000);
    let number = host.commands().remove(0).number;

    let (response, _) = host.finished(&ending(number, &ran(1, "", "")), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert!(held(&mut host, "change")?.is_empty());
    assert_eq!(
        host.log(),
        ["loom: a record left \"checking\" for nowhere and is gone"]
    );
    Ok(())
}
