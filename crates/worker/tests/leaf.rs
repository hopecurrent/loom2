//! The Worker host's leaf, with a stand-in for the container.
//!
//! **`LOOM-effects`** / **`LOOM-host`.** A leaf is a command, written as
//! the native host writes one. The host says which commands to start,
//! something that has containers is told, and how each command ended comes
//! back as an arrival. Here the thing that has containers is a test: it
//! keeps what it was told, and says how the command ended as a container
//! object would, in the same JSON.

mod support;

use std::cell::RefCell;
use std::error::Error;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::construct::Binding;
use loom_engine::serve::Poll;
use loom_engine::{Line, Started, Verb};
use loom_server::host::{self, HostDocument};
use loom_worker::host::{Config, Host};
use loom_worker::http::{Request, Response};
use loom_worker::leaf::{
    self, CONTAINERS, CommandStart, Containers, DEFAULT_LIMIT, Ended, Finished, Leaf, RESULTS_PATH,
    Start,
};
use serde_json::{Value, json};

use support::{Sqlite, carrying, envelope, woven};

type TestResult = Result<(), Box<dyn Error>>;

const ENDPOINT: &str = "https://runner.test";

/// The host document the dev example is started with, as it is checked
/// in, and its definition.
const DEV: &str = include_str!("../../../examples/dev.json");
const DEV_DEFINITION: &str = include_str!("../../../examples/definitions/dev.json");

/// A host document for a runner that takes a posted lease, with `leaves`.
fn document(leaves: &Value) -> String {
    json!({
        "posted": { "lease": "queued" },
        "poll": "off",
        "leaves": leaves,
    })
    .to_string()
}

/// The runner's leaf, as a host document writes it.
fn work() -> Value {
    json!({
        "work": {
            "command": "scripts/work",
            "limit": "10m",
            "results": { "worked": "reported", "work-failed": "failed" }
        }
    })
}

/// A runner host over `sql` with `leaves`.
fn runner_over(sql: &Sqlite, leaves: &Value) -> Result<Host<Sqlite>, String> {
    Host::start(
        &Config::document(&document(leaves), woven("runner"), ENDPOINT)?,
        sql.clone(),
    )
}

/// A runner host with the leaf [`work`] writes.
fn runner() -> Result<(Host<Sqlite>, Sqlite), Box<dyn Error>> {
    let sql = Sqlite::new()?;
    Ok((runner_over(&sql, &work())?, sql))
}

/// A lease for the work item `id`.
fn lease(id: &str) -> Envelope {
    carrying(
        envelope(&format!("{id}::lease"), "lease", 1_000, &[id]),
        json!({
            "id": id,
            "repository": "https://git.test/toy.git",
            "red_tests": ["a"],
            "allowed_paths": ["src/"],
        }),
    )
}

/// What a container reports when the work was done and `green` pass.
fn report(id: &str, green: &[&str]) -> Value {
    json!({
        "id": id,
        "repository": "https://git.test/toy.git",
        "red_tests": ["a"],
        "allowed_paths": ["src/"],
        "branch": format!("work/{id}"),
        "head": "abc",
        "tested_on": "def",
        "changed_files": ["src/a.rs"],
        "green_tests": green,
    })
}

/// Post `lease` to `host` at `now`, and return the one container it says to
/// start.
fn leased(host: &mut Host<Sqlite>, lease: &Envelope, now: u64) -> Result<Start, Box<dyn Error>> {
    let request = Request::post("/records", serde_json::to_vec(lease)?);
    let (response, _) = host.fetch(&request, now);
    assert_eq!(response.status, 201, "{}", response.body);
    let mut starts = host.starts();
    assert_eq!(starts.len(), 1);
    Ok(starts.remove(0))
}

/// A command that ended with status 0 having printed `record`.
fn printed(record: &Value) -> Value {
    json!({ "ran": { "status": 0, "stdout": record.to_string(), "stderr": "" } })
}

/// What a container object says of `start`'s command, as it sends it.
fn says(start: &Start, ended: &Value) -> Vec<u8> {
    json!({ "effect": start.effect, "ended": ended })
        .to_string()
        .into_bytes()
}

/// The records of `record_type` the host serves.
fn served(host: &mut Host<Sqlite>, record_type: &str) -> Result<Vec<Value>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get(&format!("/records/{record_type}")), 0);
    assert_eq!(response.status, 200);
    Ok(serde_json::from_str(&response.body)?)
}

/// The records of `record_type` the host holds.
fn held(host: &mut Host<Sqlite>, record_type: &str) -> Result<Vec<Value>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get(&format!("/held/{record_type}")), 0);
    assert_eq!(response.status, 200);
    Ok(serde_json::from_str(&response.body)?)
}

/// The state of each record of `record_type` the host holds.
fn states(host: &mut Host<Sqlite>, record_type: &str) -> Result<Vec<String>, Box<dyn Error>> {
    Ok(held(host, record_type)?
        .iter()
        .filter_map(|envelope| envelope["record"]["state"].as_str())
        .map(str::to_string)
        .collect())
}

/// A stand-in for what has containers: it keeps what it was told to start,
/// or refuses every start with the reason it was given.
#[derive(Default)]
struct StandIn {
    told: RefCell<Vec<(String, Value)>>,
    refuses: Option<&'static str>,
}

impl Containers for StandIn {
    async fn start(&self, name: &str, body: &str) -> Result<(), String> {
        if let Some(reason) = self.refuses {
            return Err(reason.to_string());
        }
        let body = serde_json::from_str(body).map_err(|error| error.to_string())?;
        self.told.borrow_mut().push((name.to_string(), body));
        Ok(())
    }
}

/// **`LOOM-effects`.** A step that produced an effect a leaf carries out is
/// one command to start: the leaf's command line, the effect envelope it is
/// to be handed, whose record is the lease, and the leaf's limit, for the
/// container object named by the effect envelope's ID. It is said once:
/// asked again, there is nothing to start.
#[tokio::test]
async fn looms_effects_effect_with_a_leaf_is_a_command_to_start() -> TestResult {
    let (mut host, _) = runner()?;

    let start = leased(&mut host, &lease("w1"), 2_000)?;

    assert_eq!(start.command, "scripts/work");
    assert_eq!(start.limit, Duration::from_secs(600));
    assert_eq!(start.effect.envelope_type, "work");
    assert_eq!(start.name(), start.effect.id);
    assert!(host.starts().is_empty());
    assert_eq!(states(&mut host, "lease")?, ["working"]);

    let containers = StandIn::default();
    let lost = leaf::start(&containers, vec![start.clone()]).await;

    assert!(lost.is_empty());
    let told = containers.told.borrow();
    assert_eq!(told.len(), 1);
    let (name, body) = &told[0];
    assert_eq!(name, &start.effect.id);
    assert_eq!(body["command"], "scripts/work");
    assert_eq!(body["limit_ms"], 600_000);
    assert_eq!(body["effect"]["type"], "work");
    assert_eq!(body["effect"]["record"]["id"], "w1");
    assert_eq!(
        body["effect"]["record"]["repository"],
        "https://git.test/toy.git"
    );
    assert_eq!(CONTAINERS, "COMMAND_OBJECT");
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-entry`.** What a command that ended with
/// status 0 printed is the `worked` arrival, built as the native leaf
/// builds its own: held under `<effect envelope id>::result`, from the
/// host, about the effect envelope, carrying the record printed. The
/// leaf's `results` place it in `reported`, where it passes the runner's gate
/// and the `work-result` is produced; the lease it names is `ended`.
/// The host has news for its downstream.
#[test]
fn looms_effects_what_the_command_printed_arrives_as_the_leafs_done_result() -> TestResult {
    let document = json!({
        "posted": { "lease": "queued" },
        "notify": ["https://dev.test/"],
        "poll": "off",
        "leaves": work(),
    });
    let config = Config::document(&document.to_string(), woven("runner"), ENDPOINT)?;
    assert_eq!(config.notify, ["https://dev.test"]);
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let start = leased(&mut host, &lease("w1"), 2_000)?;
    assert_eq!(host.notifications(), None);

    let body = says(&start, &printed(&report("w1", &["a"])));
    let (response, _) = host.finished(&body, 3_000);

    assert_eq!(response.status, 204, "{}", response.body);
    assert_eq!(states(&mut host, "lease")?, ["ended"]);
    let done = held(&mut host, "worked")?;
    assert_eq!(done.len(), 1);
    assert_eq!(done[0]["id"], format!("{}::result", start.effect.id));
    assert_eq!(done[0]["producedBy"], "host");
    assert_eq!(done[0]["producedAt"], start.effect.produced_at);
    assert_eq!(done[0]["dependsOn"], json!([start.effect.id]));
    assert_eq!(done[0]["record"]["state"], "finished");
    assert_eq!(done[0]["record"]["head"], "abc");
    let results = served(&mut host, "work-result")?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["record"]["branch"], "work/w1");
    assert_eq!(results[0]["record"]["green_tests"], json!(["a"]));
    assert!(host.notifications().is_some());
    // The work is done: nothing more is started.
    assert!(host.starts().is_empty());
    Ok(())
}

/// **`LOOM-effects`.** A command is read as the native host reads one. One
/// that ended with a status other than 0 has failed, and the end of its
/// stderr is the reason: that is the `work-failed` arrival, placed where
/// the leaf's `results` say. So has one that printed something other than
/// one JSON object. One that printed a record whose red tests are not all
/// green is still `worked`: the runner's own gate, not the host, says it
/// is `unfinished`. None produces a `work-result`.
#[test]
fn looms_effects_command_that_fails_arrives_as_the_leafs_failed_result() -> TestResult {
    let (mut host, _) = runner()?;
    let failed = leased(&mut host, &lease("w1"), 2_000)?;
    let red = leased(&mut host, &lease("w2"), 2_000)?;

    let ended = json!({ "ran": {
        "status": 1,
        "stdout": "{\"failure_reason\":\"the agent changed nothing\"}",
        "stderr": "cloning\nthe agent changed nothing\n",
    } });
    assert_eq!(host.finished(&says(&failed, &ended), 3_000).0.status, 204);
    let body = says(&red, &printed(&report("w2", &[])));
    assert_eq!(host.finished(&body, 3_000).0.status, 204);

    let arrived = held(&mut host, "work-failed")?;
    assert_eq!(arrived.len(), 1);
    assert_eq!(arrived[0]["id"], format!("{}::result", failed.effect.id));
    assert_eq!(arrived[0]["record"]["state"], "failed");
    let reason = arrived[0]["record"]["failure_reason"]
        .as_str()
        .unwrap_or_default();
    assert!(
        reason.starts_with("the command ended with exit status: 1"),
        "{reason}"
    );
    assert!(reason.ends_with("the agent changed nothing"), "{reason}");
    assert_eq!(states(&mut host, "worked")?, ["unfinished"]);
    assert_eq!(states(&mut host, "lease")?, ["ended", "ended"]);
    assert!(served(&mut host, "work-result")?.is_empty());

    for (number, (stdout, says_this)) in [("done", "no JSON record"), ("[1, 2]", "not an object")]
        .iter()
        .enumerate()
    {
        let start = leased(&mut host, &lease(&format!("p{number}")), 2_000)?;
        let ended = json!({ "ran": { "status": 0, "stdout": stdout, "stderr": "" } });
        assert_eq!(host.finished(&says(&start, &ended), 3_000).0.status, 204);
        let arrived = held(&mut host, "work-failed")?;
        let id = format!("{}::result", start.effect.id);
        let mine = arrived
            .iter()
            .find(|envelope| envelope["id"] == id.as_str());
        let reason = mine
            .and_then(|envelope| envelope["record"]["failure_reason"].as_str())
            .unwrap_or_default();
        assert!(reason.contains(says_this), "{stdout:?}: {reason}");
    }
    Ok(())
}

/// **`LOOM-effects`.** A command still running when its limit passed has
/// failed, in the native host's words: it ran out of time, and what the
/// limit was. So has one whose container ended with nothing heard of the
/// command, with the container's status when that is known.
#[test]
fn looms_effects_command_past_its_limit_has_failed() -> TestResult {
    let (mut host, _) = runner()?;
    let endings = [
        (
            json!("limit"),
            "ran out of time",
            "limit of 10m, and was killed",
        ),
        (
            json!({ "lost": 137 }),
            "could not be waited for",
            "status 137",
        ),
        (
            json!({ "lost": null }),
            "could not be waited for",
            "container ended",
        ),
    ];

    for (number, (ended, says_this, and_this)) in endings.iter().enumerate() {
        let start = leased(&mut host, &lease(&format!("w{number}")), 2_000)?;
        let (response, _) = host.finished(&says(&start, ended), 3_000);
        assert_eq!(response.status, 204, "{ended}: {}", response.body);

        let failed = held(&mut host, "work-failed")?;
        let id = format!("{}::result", start.effect.id);
        let mine = failed.iter().find(|envelope| envelope["id"] == id.as_str());
        let reason = mine
            .and_then(|envelope| envelope["record"]["failure_reason"].as_str())
            .unwrap_or_default();
        assert!(reason.contains(says_this), "{ended}: {reason}");
        assert!(reason.contains(and_this), "{ended}: {reason}");
    }
    assert_eq!(states(&mut host, "lease")?, ["ended"; 3]);
    assert!(served(&mut host, "work-result")?.is_empty());
    Ok(())
}

/// **`LOOM-arrival`.** How a command ended is taken once. The identity of
/// the result is the effect envelope's, so a second result for the same
/// effect envelope, the same or another, is replied to as held and changes
/// nothing: a command heard of after its limit does not undo the failure,
/// and a second ending does not replace the first. That holds over a host
/// dropped in between.
#[test]
fn looms_arrival_how_the_command_ended_is_taken_once() -> TestResult {
    let (mut host, sql) = runner()?;
    let late = leased(&mut host, &lease("w1"), 2_000)?;
    let twice = leased(&mut host, &lease("w2"), 2_000)?;

    let limit = says(&late, &json!("limit"));
    assert_eq!(host.finished(&limit, 3_000).0.status, 204);
    let first = says(&twice, &printed(&report("w2", &["a"])));
    assert_eq!(host.finished(&first, 3_000).0.status, 204);
    let before = (
        held(&mut host, "work-failed")?,
        held(&mut host, "worked")?,
        served(&mut host, "work-result")?,
    );
    assert_eq!(before.2.len(), 1);
    drop(host);
    let mut host = runner_over(&sql, &work())?;

    let heard_after_limit = says(&late, &printed(&report("w1", &["a"])));
    assert_eq!(host.finished(&heard_after_limit, 4_000).0.status, 204);
    let another = says(&twice, &json!({ "lost": 1 }));
    assert_eq!(host.finished(&another, 4_000).0.status, 204);
    assert_eq!(host.finished(&first, 5_000).0.status, 204);

    let after = (
        held(&mut host, "work-failed")?,
        held(&mut host, "worked")?,
        served(&mut host, "work-result")?,
    );
    assert_eq!(after, before);
    assert!(host.starts().is_empty());
    assert_eq!(host.notifications(), None);
    Ok(())
}

/// **`LOOM-effects`.** A command that could not be started is a result
/// too, in the native host's words: the host hears why, as the
/// `work-failed` arrival.
#[tokio::test]
async fn looms_effects_command_that_cannot_be_started_has_failed() -> TestResult {
    let (mut host, _) = runner()?;
    let start = leased(&mut host, &lease("w1"), 2_000)?;
    let containers = StandIn {
        refuses: Some("status 500"),
        ..StandIn::default()
    };

    let mut lost = leaf::start(&containers, vec![start.clone()]).await;

    assert_eq!(lost.len(), 1);
    assert_eq!(
        lost[0],
        Finished::Effect {
            effect: start.effect,
            ended: Ended::NotStarted("status 500".to_string()),
        }
    );
    let (response, _) = host.ended(lost.remove(0), 3_000);
    assert_eq!(response.status, 204);
    let failed = held(&mut host, "work-failed")?;
    let reason = failed[0]["record"]["failure_reason"]
        .as_str()
        .unwrap_or_default();
    assert!(reason.contains("could not be started"), "{reason}");
    assert!(reason.contains("status 500"), "{reason}");
    assert_eq!(states(&mut host, "lease")?, ["ended"]);
    Ok(())
}

/// **`LOOM-host`.** What is not a leaf's result is refused with the reason
/// and holds nothing: a body that is not one, a key it does not know, an
/// effect the host has no leaf for. A store that cannot keep the result is
/// the one failure worth saying again: 503.
#[test]
fn looms_host_result_that_cannot_be_taken_says_why() -> TestResult {
    let (mut host, sql) = runner()?;
    let start = leased(&mut host, &lease("w1"), 2_000)?;
    let refused = |response: &Response, status: u16, says_this: &str| {
        assert_eq!(response.status, status, "{}", response.body);
        assert!(response.body.contains(says_this), "{}", response.body);
    };

    let (response, _) = host.finished(b"{ not json", 3_000);
    refused(&response, 422, "not a leaf's result");
    let extra = json!({ "effect": start.effect, "ended": "limit", "more": 1 }).to_string();
    let (response, _) = host.finished(extra.as_bytes(), 3_000);
    refused(&response, 422, "not a leaf's result");
    let (response, _) = host.finished(&says(&start, &json!("vanished")), 3_000);
    refused(&response, 422, "not a leaf's result");
    let mut stranger = start.clone();
    stranger.effect.envelope_type = "shout".to_string();
    let (response, _) = host.finished(&says(&stranger, &json!("limit")), 3_000);
    refused(&response, 422, "no leaf carries out the effect \"shout\"");
    assert!(held(&mut host, "work-failed")?.is_empty());

    sql.fail_after(0);
    let (response, _) = host.finished(&says(&start, &json!("limit")), 3_000);
    refused(&response, 503, "record store");
    sql.mend();
    assert!(held(&mut host, "work-failed")?.is_empty());
    assert_eq!(
        host.finished(&says(&start, &json!("limit")), 3_000)
            .0
            .status,
        204
    );
    assert_eq!(held(&mut host, "work-failed")?.len(), 1);
    Ok(())
}

/// **`LOOM-entry`** / **`LOOM-input`.** On a Worker as on the native host,
/// a result the leaf binds to no entry state is accepted and is not held:
/// it is the input to the lease that ran the effect, which is `ended`,
/// and nothing serves it. So is the failure with no binding. The same
/// result said again is accepted, and changes nothing. A leaf that writes
/// no limit has the default one.
#[test]
fn looms_entry_unbound_result_is_the_input_on_a_worker_and_is_not_held() -> TestResult {
    let unbound = json!({ "work": { "command": "scripts/work" } });
    let mut host = runner_over(&Sqlite::new()?, &unbound)?;
    let done = leased(&mut host, &lease("w1"), 2_000)?;
    let failed = leased(&mut host, &lease("w2"), 2_000)?;
    assert_eq!(done.limit, DEFAULT_LIMIT);

    let body = says(&done, &printed(&report("w1", &["a"])));
    assert_eq!(host.finished(&body, 3_000).0.status, 204);
    assert_eq!(
        host.finished(&says(&failed, &json!("limit")), 3_000)
            .0
            .status,
        204
    );
    assert_eq!(host.finished(&body, 4_000).0.status, 204);

    assert!(held(&mut host, "worked")?.is_empty());
    assert!(held(&mut host, "work-failed")?.is_empty());
    assert_eq!(states(&mut host, "lease")?, ["ended", "ended"]);
    assert!(served(&mut host, "work-result")?.is_empty());
    Ok(())
}

/// **`LOOM-effects`.** On a Worker, a command that names its result gives
/// that result, and one that names the failure has failed by the host's
/// word: the runner's `worked`, named, is `reported` and finishes; a
/// forged `work-failed` is the host's, with the reason, and the record the
/// command printed is not kept.
#[test]
fn looms_effects_named_result_arrives_on_a_worker() -> TestResult {
    let (mut host, _) = runner()?;
    let named = leased(&mut host, &lease("w1"), 2_000)?;
    let forged = leased(&mut host, &lease("w2"), 2_000)?;

    let mut naming = report("w1", &["a"]);
    naming["result"] = json!("worked");
    assert_eq!(
        host.finished(&says(&named, &printed(&naming)), 3_000)
            .0
            .status,
        204
    );
    let mut forging = report("w2", &["a"]);
    forging["result"] = json!("work-failed");
    assert_eq!(
        host.finished(&says(&forged, &printed(&forging)), 3_000)
            .0
            .status,
        204
    );

    let done = held(&mut host, "worked")?;
    assert_eq!(done.len(), 1);
    assert_eq!(done[0]["record"]["state"], "finished");
    assert_eq!(done[0]["record"].get("result"), None);
    let failed = held(&mut host, "work-failed")?;
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["id"], format!("{}::result", forged.effect.id));
    assert_eq!(failed[0]["record"]["state"], "failed");
    assert_eq!(failed[0]["record"].get("head"), None);
    let reason = failed[0]["record"]["failure_reason"]
        .as_str()
        .unwrap_or_default();
    assert!(reason.contains("is the host's"), "{reason}");
    assert_eq!(served(&mut host, "work-result")?.len(), 1);

    // A result the run of `work` does not declare is the host's failure,
    // and its reason names the result and the results declared. Nothing of
    // the name the command gave is held.
    let stranger = leased(&mut host, &lease("w3"), 2_000)?;
    let mut declining = report("w3", &[]);
    declining["result"] = json!("work-declined");
    let (response, _) = host.finished(&says(&stranger, &printed(&declining)), 3_000);
    assert_eq!(response.status, 204, "{}", response.body);
    assert!(held(&mut host, "work-declined")?.is_empty());
    let failed = held(&mut host, "work-failed")?;
    let reason = failed
        .iter()
        .find(|envelope| envelope["id"] == format!("{}::result", stranger.effect.id))
        .and_then(|envelope| envelope["record"]["failure_reason"].as_str())
        .unwrap_or_default();
    assert!(reason.contains("\"work-declined\""), "{reason}");
    assert!(reason.contains(r#"["worked"]"#), "{reason}");
    assert_eq!(states(&mut host, "lease")?, ["ended", "ended", "ended"]);
    Ok(())
}

/// **`LOOM-step`.** A result is a step like any other, so the host says
/// when it needs its alarm afterwards: sooner than the one it had, or not
/// at all. A lease that is working wakes when its patience ends; once it
/// has its result nothing is due, and the alarm that is set is left to find
/// that out.
#[test]
fn looms_step_outcome_asks_for_no_alarm_it_does_not_need() -> TestResult {
    let (mut host, _) = runner()?;
    let request = Request::post("/records", serde_json::to_vec(&lease("w1"))?);
    let (_, alarm) = host.fetch(&request, 2_000);
    assert_eq!(alarm, Some(2_000 + 30 * 60 * 1_000));
    let start = host.starts().remove(0);

    let (response, alarm) = host.finished(&says(&start, &json!("limit")), 3_000);

    assert_eq!(response.status, 204);
    assert_eq!(alarm, None);
    Ok(())
}

/// **`LOOM-effects`.** On a Worker, an effect the host document gives no
/// command for, and whose run carries none, is carried out by
/// `leaves/<effect>`, run in the working directory of the container's
/// image, with the default limit. A leaf that names no command keeps its
/// own limit, and the command is found the same way.
#[test]
fn looms_effects_with_no_command_named_run_the_leaves_folder_on_a_worker() -> TestResult {
    let mut host = runner_over(&Sqlite::new()?, &json!({}))?;
    let request = Request::post("/records", serde_json::to_vec(&lease("w1"))?);
    let (response, _) = host.fetch(&request, 2_000);
    assert_eq!(response.status, 201);
    let start = host.starts().remove(0);
    assert_eq!(start.command, "leaves/work");
    assert_eq!(start.limit, DEFAULT_LIMIT);
    assert_eq!(states(&mut host, "lease")?, ["working"]);

    let limited = json!({ "work": { "limit": "10m" } });
    let mut host = runner_over(&Sqlite::new()?, &limited)?;
    host.fetch(&request, 2_000);
    let start = host.starts().remove(0);
    assert_eq!(start.command, "leaves/work");
    assert_eq!(start.limit, Duration::from_secs(600));
    Ok(())
}

/// A host document with every key a host document has, and a leaf with
/// every key a leaf has.
const EVERY_KEY: &str = r#"{
    "loom": "../server/tests/woven/runner.json",
    "port": 3002,
    "listen": "0.0.0.0",
    "posted": { "lease": "queued" },
    "upstreams": { "http://127.0.0.1:3000": { "lease": "queued" } },
    "notify": ["http://127.0.0.1:3000", "http://127.0.0.1:3001"],
    "data": "runner.journal",
    "poll": "1h",
    "leaves": {
        "work": {
            "command": "scripts/work",
            "limit": "10m",
            "results": { "worked": "reported", "work-failed": "failed" }
        }
    }
}"#;

/// **`LOOM-host`.** One host document is read by both hosts. A document
/// with every key starts a Worker host unchanged: the same loom, the same
/// sources bound to the same entry states, the same downstreams notified,
/// the same poll, and the same leaf, a command with its limit and where
/// its results are placed. `port`, `listen` and `data` are read and say
/// nothing to a Worker. So does the dev example's, as it is checked in for
/// the native host: the same sources, and the same command for each of
/// `work` and `check`, with its limit.
#[test]
fn looms_host_one_host_document_is_read_by_both_hosts() -> TestResult {
    let dev = host::settle(HostDocument::from_json(DEV)?)?;
    let config = Config::document(DEV, DEV_DEFINITION, ENDPOINT)?;
    assert_eq!(config.bindings, dev.bindings);
    assert_eq!(config.notify, dev.notify);
    for name in ["work", "check"] {
        let (theirs, ours) = (dev.leaves.of(name), config.leaves.of(name));
        let (theirs, ours) = (theirs.ok_or("no leaf")?, ours.ok_or("no leaf")?);
        assert_eq!(ours.command, theirs.command, "{name}");
        assert_eq!(ours.limit, theirs.limit, "{name}");
    }
    assert!(Host::start(&config, Sqlite::new()?).is_ok());

    for document in [EVERY_KEY] {
        let native = host::settle(HostDocument::from_json(document)?)?;
        let config = Config::document(document, woven("runner"), ENDPOINT)?;

        assert!(native.loom.ends_with("runner.json"), "{document}");
        assert_eq!(config.bindings, native.bindings, "{document}");
        assert_eq!(config.notify, native.notify, "{document}");
        assert_eq!(config.poll, native.poll, "{document}");
        assert_eq!(config.poll, Poll::Every(Duration::from_secs(3_600)));
        assert_eq!(
            config.leaves.effects().collect::<Vec<_>>(),
            native.leaves.effects().collect::<Vec<_>>()
        );
        for effect in native.leaves.effects() {
            let (theirs, ours) = (native.leaves.of(effect), config.leaves.of(effect));
            let (theirs, ours) = (theirs.ok_or("no leaf")?, ours.ok_or("no leaf")?);
            assert_eq!(ours.command, theirs.command, "{effect}");
            assert_eq!(ours.limit, theirs.limit, "{effect}");
            assert_eq!(ours.results, theirs.results, "{effect}");
        }
        assert_eq!(config.leaves.bindings(), native.leaves.bindings());
        assert_eq!(
            config.leaves.bindings(),
            [
                Binding::leaf("work", "work-failed", "failed"),
                Binding::leaf("work", "worked", "reported"),
            ]
        );
        let work = config.leaves.of("work").ok_or("no leaf")?;
        assert_eq!(work.command.as_deref(), Some("scripts/work"));
        assert_eq!(work.limit, Duration::from_secs(600));

        let host = Host::start(&config, Sqlite::new()?)?;
        assert_eq!(host.manifest().name, "runner");
        assert_eq!(host.manifest().endpoint, ENDPOINT);
    }

    let native = host::settle(HostDocument::from_json(EVERY_KEY)?)?;
    assert_eq!(native.port, 3002);
    assert_eq!(native.listen, "0.0.0.0");
    assert_eq!(
        native.data.as_deref(),
        Some(std::path::Path::new("runner.journal"))
    );
    assert_eq!(
        native.bindings,
        [
            Binding::posted("lease", "queued"),
            Binding::upstream("http://127.0.0.1:3000", "lease", "queued"),
        ]
    );
    Ok(())
}

/// **`LOOM-host`** / **`LOOM-entry`.** What is wrong with a host document
/// is wrong on both hosts: a key the document or a leaf does not know, a
/// leaf's `done` or `failed`, which are gone, a leaf with no command, a
/// length of time that is not one. A Worker's
/// error names its `HOST` variable. A Worker does not read the document's
/// `loom`: a definition handed to it that is not one has nothing to serve,
/// and a leaf's result bound to a state the loom does not have stops the
/// host starting.
#[test]
fn looms_host_document_that_is_wrong_says_why() -> TestResult {
    for (wrong, says_this) in [
        (
            json!({ "loom": "runner", "image": "agent" }),
            "unknown field",
        ),
        (
            json!({ "loom": "runner", "leaves": { "work": { "container": "C" } } }),
            "unknown field",
        ),
        (
            json!({ "loom": "runner", "leaves": { "work": { "command": "c", "limit": "soon" } } }),
            "soon",
        ),
    ] {
        let wrong = wrong.to_string();
        assert!(HostDocument::from_json(&wrong).is_err(), "{wrong}");
        let error = Config::document(&wrong, woven("runner"), ENDPOINT)
            .err()
            .unwrap_or_default();
        assert!(error.starts_with("HOST: "), "{wrong}: {error}");
        assert!(error.contains(says_this), "{wrong}: {error}");
    }
    // The document's `loom` is not read on a Worker: it is handed its
    // definition as data, and one that is not a definition has nothing to
    // serve.
    let config = Config::document("{}", "weaver", ENDPOINT)?;
    let error = Host::start(&config, Sqlite::new()?)
        .err()
        .unwrap_or_default();
    assert!(error.starts_with("definition: "), "{error}");
    let error = Config::document(
        r#"{ "loom": "runner", "poll": "soon" }"#,
        woven("runner"),
        ENDPOINT,
    );
    assert!(error.err().unwrap_or_default().starts_with("HOST: "));

    for retired in ["done", "failed"] {
        let wrong = json!({ "loom": "runner", "leaves": { "work": { "command": "c", retired: "reported" } } })
            .to_string();
        let error = Config::document(&wrong, woven("runner"), ENDPOINT)
            .err()
            .unwrap_or_default();
        let native = HostDocument::from_json(&wrong)
            .err()
            .map(|error| error.to_string());
        let says_this =
            format!("unknown field `{retired}`, expected one of `command`, `limit`, `results`");
        assert!(error.contains(&says_this), "{error}");
        assert!(native.unwrap_or_default().contains(&says_this));
    }

    let nowhere = json!({ "work": { "command": "c", "results": { "worked": "nowhere" } } });
    let error = runner_over(&Sqlite::new()?, &nowhere)
        .err()
        .unwrap_or_default();
    assert!(
        error.contains("\"nowhere\", which is not a state the loom has"),
        "{error}"
    );
    Ok(())
}

/// One ending of a command and what it is read as: what it printed on
/// stdout and stderr, its status, the results its run declares, and the
/// type of what arrives, when anything does.
type Ending<'a> = (&'a str, &'a str, i32, &'a [String], Option<&'a str>);

/// **`LOOM-host`** / **`LOOM-effects`.** One reading of a command's ending,
/// on both hosts: the same command, run by the native host in its shell
/// and said by a container object to the Worker's host, is the same
/// arrival, read against the results its run declares. A command that
/// names a declared result arrives with that type; one that prints an
/// object naming none gives the one result its run declares, the object
/// its record, and has failed when its run declares more than one
/// (`LOOM-result`); one that prints nothing names its result by its status, 0 the
/// first and 1 the second. One that names a result its run does not
/// declare, tries to give the failure, breaks, or exits with a status that
/// picks no result arrives as the host's `<effect>-failed`, with the same
/// reason. With no result declared, a command that ends well gives
/// nothing on either host (decision 0017).
#[tokio::test]
async fn looms_host_both_hosts_read_a_command_alike() -> TestResult {
    let effect = carrying(
        envelope("w1::lease::work::5", "work", 1_000, &["w1::lease"]),
        json!({ "id": "w1" }),
    );
    let ours = Leaf::command("unused");
    let declared = ["worked".to_string(), "work-declined".to_string()];
    let one = ["worked".to_string()];
    let none: [String; 0] = [];
    let endings: [Ending<'_>; 21] = [
        (
            r#"{"result": "work-declined", "why": "busy"}"#,
            "",
            0,
            &declared,
            Some("work-declined"),
        ),
        (r#"{"why": "done"}"#, "", 0, &declared, Some("work-failed")),
        (r#"{"why": "done"}"#, "", 0, &one, Some("worked")),
        (r#"{"result": "worked"}"#, "", 0, &one, Some("worked")),
        (r#"{"result": "worked"}"#, "", 0, &declared, Some("worked")),
        (
            r#"{"result": "work-shrugged"}"#,
            "",
            0,
            &declared,
            Some("work-failed"),
        ),
        (
            r#"{"result": "work-failed", "why": "forged"}"#,
            "",
            0,
            &declared,
            Some("work-failed"),
        ),
        (
            r#"{"result": "dev-failed"}"#,
            "",
            0,
            &declared,
            Some("work-failed"),
        ),
        (
            r#"{"result": ["worked"]}"#,
            "",
            0,
            &declared,
            Some("work-failed"),
        ),
        (r#"{"result": ""}"#, "", 0, &declared, Some("work-failed")),
        ("[1]", "", 0, &declared, Some("work-failed")),
        (
            r#"{"result": "work-declined"}"#,
            "it broke",
            3,
            &declared,
            Some("work-failed"),
        ),
        (r#"{"why": "late"}"#, "", 1, &declared, Some("work-failed")),
        ("", "", 0, &declared, Some("worked")),
        ("", "red", 1, &declared, Some("work-declined")),
        ("  ", "", 1, &declared, Some("work-declined")),
        ("", "", 2, &declared, Some("work-failed")),
        ("", "", 0, &none, None),
        (r#"{"why": "told"}"#, "", 0, &none, None),
        ("", "", 1, &none, Some("work-failed")),
        (r#"{"result": "worked"}"#, "", 0, &none, Some("work-failed")),
    ];

    for (stdout, stderr, status, results, expected) in endings {
        let command = format!("printf '%s' '{stdout}'; printf '%s' '{stderr}' >&2; exit {status}");
        let leaf = loom_server::command::Leaf::command(command);
        let native = loom_server::command::carry_out(&leaf, results, &effect).await;
        let ended = Ended::Ran {
            status,
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
        };
        let worker = loom_engine::serve::leaf_result(&effect, results, leaf::outcome(&ours, ended));

        assert_eq!(worker, native, "{stdout} {status} {results:?}");
        let typed = worker.as_ref().map(|result| result.envelope_type.as_str());
        assert_eq!(typed, expected, "{stdout} {status} {results:?}");
        if let Some(worker) = &worker {
            assert_eq!(worker.id, "w1::lease::work::5::result");
        }
    }
    Ok(())
}

/// **`LOOM-effects`** / **`LOOM-result`.** The reasons a command's result
/// is the host's failure say what was wrong: a result not declared names
/// itself and the declared list; a record that names no result, when more
/// than one is declared, lists the results declared; a status that picks none says the status and how many
/// results are declared.
#[test]
fn looms_effects_result_that_is_not_one_says_why() -> TestResult {
    let effect = envelope("w1::work", "work", 1_000, &["w1"]);
    let ours = Leaf::command("unused");
    let declared = ["worked".to_string(), "work-declined".to_string()];
    let reason = |stdout: &str, status: i32| {
        let ended = Ended::Ran {
            status,
            stdout: stdout.to_string(),
            stderr: String::new(),
        };
        let failed =
            loom_engine::serve::leaf_result(&effect, &declared, leaf::outcome(&ours, ended));
        failed
            .and_then(|failed| failed.record["failure_reason"].as_str().map(str::to_string))
            .unwrap_or_default()
    };

    let named = reason(r#"{"result": "work-shrugged"}"#, 0);
    assert!(named.contains("\"work-shrugged\""), "{named}");
    assert!(named.contains(r#"["worked", "work-declined"]"#), "{named}");
    let unnamed = reason(r#"{"why": "done"}"#, 0);
    assert!(unnamed.contains("does not name its result"), "{unnamed}");
    assert!(
        unnamed.contains(r#"["worked", "work-declined"]"#),
        "{unnamed}"
    );
    let status = reason("", 7);
    assert!(status.contains("status 7"), "{status}");
    assert!(status.contains("2 of them"), "{status}");
    Ok(())
}

/// How a command ended, as its container's object writes it and as the
/// host reads it: one JSON form for each ending, and the same result read
/// back.
#[test]
fn ending_is_written_one_way() -> TestResult {
    let ran = Ended::Ran {
        status: 2,
        stdout: "{}".to_string(),
        stderr: "why".to_string(),
    };
    let written = [
        (
            ran,
            json!({ "ran": { "status": 2, "stdout": "{}", "stderr": "why" } }),
        ),
        (Ended::Limit, json!("limit")),
        (Ended::Lost(Some(3)), json!({ "lost": 3 })),
        (Ended::Lost(None), json!({ "lost": null })),
        (
            Ended::NotStarted("no".to_string()),
            json!({ "not_started": "no" }),
        ),
    ];
    for (ended, json) in written {
        assert_eq!(serde_json::to_value(&ended)?, json);
        assert_eq!(serde_json::from_value::<Ended>(json)?, ended);
    }

    let replied = Finished::Effect {
        effect: envelope("w1::work", "work", 1_000, &["w1"]),
        ended: Ended::Limit,
    };
    let read: Finished = serde_json::from_str(&serde_json::to_string(&replied)?)?;
    assert_eq!(read, replied);
    let replied = Finished::Command {
        number: 7,
        ended: Ended::Limit,
    };
    let written = serde_json::to_value(&replied)?;
    assert_eq!(written, json!({ "number": 7, "ended": "limit" }));
    assert_eq!(serde_json::from_value::<Finished>(written)?, replied);
    assert_eq!(RESULTS_PATH, "/results");
    Ok(())
}

/// A question is revised at once. What the revision gives as its result is a question
/// of its own, placed in `fresh`: it is checked, and is `checked` when the
/// check results.
const REVISION: &str = r#"{
    "start": "new",
    "state": {
        "new": { "move": [{ "go": "revising", "run": [{ "effect": "revise", "results": ["revised"] }] }] },
        "revising": { "move": [
            { "when": { "arrived": "revised" }, "go": "superseded" },
            { "when": { "failed": "revise" }, "go": "broken" }
        ] },
        "fresh": { "move": [{ "go": "checking", "run": [{ "effect": "check", "results": ["ok"] }] }] },
        "checking": { "move": [
            { "when": { "arrived": "ok" }, "go": "checked" },
            { "when": { "failed": "check" }, "go": "broken" }
        ] },
        "superseded": {}, "checked": {}, "broken": {}
    },
    "consumes": ["question"],
    "produces": []
}"#;

/// **`LOOM-effects`** / **`LOOM-input`.** On a Worker too, a result bound
/// to an entry state is a record of its own, and an effect it runs is its
/// own: the result to that effect is the input to it, and not to the record
/// it names. The revised question is checked; the question it revised is
/// superseded.
#[test]
fn looms_input_result_held_in_an_entry_state_hears_the_result_to_its_own_effect_on_a_worker()
-> TestResult {
    let document = json!({
        "posted": { "question": "new" },
        "poll": "off",
        "leaves": {
            "revise": { "command": "revise", "results": { "revised": "fresh" } },
            "check": { "command": "check" },
        },
    });
    let config = Config::document(&document.to_string(), REVISION, ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let question = carrying(
        envelope("q-1", "question", 1_000, &[]),
        json!({ "text": "is it open?" }),
    );
    let (response, _) = host.fetch(
        &Request::post("/records", serde_json::to_vec(&question)?),
        2_000,
    );
    assert_eq!(response.status, 201, "{}", response.body);

    let revise = host.starts().remove(0);
    assert_eq!(revise.effect.envelope_type, "revise");
    let body = says(&revise, &printed(&json!({ "text": "is it open now?" })));
    assert_eq!(host.finished(&body, 3_000).0.status, 204);
    assert_eq!(states(&mut host, "question")?, ["superseded"]);
    assert_eq!(states(&mut host, "revised")?, ["checking"]);

    let check = host.starts().remove(0);
    assert_eq!(check.effect.envelope_type, "check");
    assert_eq!(
        check.effect.depends_on,
        [format!("{}::result", revise.effect.id)]
    );
    let ended = json!({ "ran": { "status": 0, "stdout": "", "stderr": "" } });
    assert_eq!(host.finished(&says(&check, &ended), 4_000).0.status, 204);
    assert_eq!(states(&mut host, "revised")?, ["checked"]);
    assert_eq!(states(&mut host, "question")?, ["superseded"]);
    Ok(())
}

/// Command 7, for the record `{"id": "c1"}`, written as `line`.
fn started(line: Line) -> Started {
    Started {
        number: 7,
        verb: Verb::Run,
        line,
        record: json!({ "id": "c1" }),
    }
}

/// A list of words, as a command's list.
fn list(words: &[&str]) -> Line {
    Line::List(words.iter().map(|word| (*word).to_string()).collect())
}

/// **`LOOM-command`** / **`LOOM-verb`.** A state's command is found as the
/// native host finds it (R8), all but the file, which the container looks
/// for: the host document's leaf for the line, or for a list's first item,
/// with its limit; else the file `leaves/<name>` when the line or the item
/// is a name; else the line or the list as written. A list whose first
/// item the host document names is run by `sh -c` with that command and
/// `"$@"`, the rest its arguments, as the native host runs it. The record
/// and the number are passed on as they are.
#[test]
fn looms_command_is_found_on_a_worker_as_on_the_native_host() {
    let leaves: leaf::Leaves = [(
        "check".to_string(),
        Leaf::command("scripts/check --all").limited(Duration::from_secs(60)),
    )]
    .into_iter()
    .collect();
    let of = |line: Line| CommandStart::of(started(line), &leaves);

    let named = of(Line::from("check"));
    assert_eq!(named.command, Line::from("scripts/check --all"));
    assert_eq!(named.file, None);
    assert_eq!(named.limit, Duration::from_secs(60));
    assert_eq!(named.number, 7);
    assert_eq!(named.name(), "7");
    assert_eq!(named.record, json!({ "id": "c1" }));

    let filed = of(Line::from("lint"));
    assert_eq!(filed.command, Line::from("lint"));
    assert_eq!(filed.file.as_deref(), Some("leaves/lint"));
    assert_eq!(filed.limit, DEFAULT_LIMIT);

    for line in ["./lint", "lint --all", ""] {
        let as_is = of(Line::from(line));
        assert_eq!(as_is.command, Line::from(line));
        assert_eq!(as_is.file, None, "{line:?}");
    }

    let hosted = of(list(&["check", "a b", "$c"]));
    assert_eq!(
        hosted.command,
        list(&[
            "sh",
            "-c",
            "scripts/check --all \"$@\"",
            "check",
            "a b",
            "$c"
        ])
    );
    assert_eq!(hosted.file, None);
    assert_eq!(hosted.limit, Duration::from_secs(60));

    let filed = of(list(&["lint", "a b"]));
    assert_eq!(filed.command, list(&["lint", "a b"]));
    assert_eq!(filed.file.as_deref(), Some("leaves/lint"));

    let as_is = of(list(&["./lint", "a b"]));
    assert_eq!(as_is.command, list(&["./lint", "a b"]));
    assert_eq!(as_is.file, None);
}

/// A loom whose start, `checking`, runs `./check`: `landing` when it
/// passed, `queued` when it failed.
const CHECKS: &str = r#"{
    "start": "checking",
    "state": {
        "checking": { "run": "./check", "move": [{ "passed": "landing" }, { "failed": "queued" }] },
        "landing": {}, "queued": {}
    },
    "consumes": ["change"],
    "produces": []
}"#;

/// **`LOOM-verb`** / **`LOOM-exit`.** A state's command is told to the
/// container object named by its number, with what [`CommandStart::body`]
/// says. One that could not be told was never started: the host takes
/// that as how command N ended, and the record goes by `failed`.
#[tokio::test]
async fn looms_verb_command_that_cannot_be_started_has_failed_on_a_worker() -> TestResult {
    let document = json!({ "posted": { "change": "checking" }, "poll": "off" });
    let config = Config::document(&document.to_string(), CHECKS, ENDPOINT)?;
    let mut host = Host::start(&config, Sqlite::new()?)?;
    let change = carrying(envelope("c1", "change", 1_000, &[]), json!({ "id": "c1" }));
    let request = Request::post("/records", serde_json::to_vec(&change)?);
    assert_eq!(host.fetch(&request, 2_000).0.status, 201);
    let commands = host.commands();
    let number = commands[0].number;

    let containers = StandIn::default();
    assert!(leaf::start(&containers, commands.clone()).await.is_empty());
    let told = containers.told.take();
    assert_eq!(told[0].0, number.to_string());
    assert_eq!(told[0].1["command"], "./check");
    assert_eq!(told[0].1["record"]["id"], "c1");

    let refusing = StandIn {
        refuses: Some("status 500"),
        ..StandIn::default()
    };
    let mut lost = leaf::start(&refusing, commands).await;
    assert_eq!(
        lost,
        [Finished::Command {
            number,
            ended: Ended::NotStarted("status 500".to_string()),
        }]
    );
    assert_eq!(host.ended(lost.remove(0), 3_000).0.status, 204);
    assert_eq!(states(&mut host, "change")?, ["queued"]);
    assert_eq!(
        host.log(),
        [format!(
            "loom: command {number}: the command could not be started: status 500"
        )]
    );
    Ok(())
}
