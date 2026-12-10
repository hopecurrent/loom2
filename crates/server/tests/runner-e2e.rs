//! The work is done: a dev loom, a ci loom and a runner loom, on one machine.
//!
//! **`LOOM-weave-cycle`** / **`LOOM-effects`.** The three example looms are
//! started from their files in `examples/definitions/` on random localhost
//! ports and told each other's address. The
//! runner's host is told one thing more: the command for its `work` effect
//! is `scripts/work`, with a stand-in agent that is one line of shell. The
//! repository the work is done in is a bare git repository in the temporary
//! directory, so nothing here leaves the machine.
//!
//! A test posts one work item to the dev loom and then only watches.

mod example;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use loom_core::Envelope;
use loom_engine::MemoryStore;
use loom_engine::construct::{Binding, LoomParts};
use loom_server::command::{Leaf, Leaves};
use loom_server::host;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::{self, HostConfig, Poll, RunningLoom};
use serde_json::{Value, json};
use tokio::net::TcpListener;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// How long a lease lasts in the dev example.
const LEASE: Duration = example::THIRTY_MINUTES;

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 3_000;
const PAUSE: Duration = Duration::from_millis(10);

/// How often the looms here poll each other.
const POLL: Duration = Duration::from_millis(10);

/// A directory in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, Failure> {
        let dir = format!("loom-runner-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(dir);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `git` with `args` in `dir`, reading no configuration but its own, and
/// reply with what it printed.
fn git(dir: &Path, args: &[&str]) -> Result<String, Failure> {
    let output = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=seed", "-c", "user.email=seed@localhost"])
        .args(args)
        .output()?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git {args:?}: {said}").into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// A bare repository in `scratch` holding one commit: a brief, and a check
/// that fails until `src/result.txt` says `fixed`. Replies with the
/// repository's path and the commit.
fn seeded_repository(scratch: &Path) -> Result<(PathBuf, String), Failure> {
    let remote = scratch.join("remote.git");
    let seed = scratch.join("seed");
    std::fs::create_dir_all(&remote)?;
    std::fs::create_dir_all(&seed)?;
    git(&remote, &["init", "--quiet", "--bare", "-b", "main"])?;
    git(&seed, &["init", "--quiet", "-b", "main"])?;
    std::fs::write(seed.join("check.sh"), "grep -q fixed src/result.txt\n")?;
    std::fs::write(seed.join("brief.md"), "src/result.txt must say: fixed\n")?;
    git(&seed, &["add", "--all"])?;
    git(&seed, &["commit", "--quiet", "-m", "a check that fails"])?;
    let remote_path = remote.to_string_lossy().to_string();
    git(&seed, &["push", "--quiet", &remote_path, "main"])?;
    let base = git(&seed, &["rev-parse", "HEAD"])?;
    Ok((remote, base))
}

/// The command for the runner's `work` effect: `scripts/work`, making its
/// checkouts in `scratch`, with `agent` as the command that does the work,
/// run where `work_in` says: `host` or `container`. git reads no
/// configuration but the checkout's own.
fn work_command_in(work_in: &str, scratch: &Path, agent: &str) -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/work");
    format!(
        "GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 LOOM_WORK_IN={work_in} LOOM_SCRATCH='{}' LOOM_AGENT='{agent}' '{}'",
        scratch.display(),
        script.display(),
    )
}

/// [`work_command_in`] on this machine, with no container: these tests need
/// no docker.
fn work_command(scratch: &Path, agent: &str) -> String {
    work_command_in("host", scratch, agent)
}

/// The three looms. They stop when dropped.
struct Weave {
    dev: RunningLoom,
    ci: RunningLoom,
    runner: RunningLoom,
}

/// Start a dev loom whose lease lasts `lease`, a ci loom, and a runner loom
/// whose host runs `work` for the `work` effect.
///
/// The dev loom polls the ci loom and the runner; each of those polls the
/// dev loom. Every address is bound before any loom starts, so each can be
/// told the others'.
async fn start(lease: Duration, work: String) -> Result<Weave, Failure> {
    start_with(lease, work, Poll::Every(POLL), false).await
}

/// As [`start`], with each loom polling as `poll` says and, when `notified`
/// is set, each notifying the looms that have it as an upstream: the dev
/// loom the other two, and each of those the dev loom.
async fn start_with(
    lease: Duration,
    work: String,
    poll: Poll,
    notified: bool,
) -> Result<Weave, Failure> {
    let dev_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let ci_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let runner_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let dev_url = format!("http://{}", dev_listener.local_addr()?);
    let ci_url = format!("http://{}", ci_listener.local_addr()?);
    let runner_url = format!("http://{}", runner_listener.local_addr()?);
    let downstream = |of: &[&String]| -> Vec<String> {
        let told = of.iter().map(|address| (*address).clone());
        told.filter(|_| notified).collect()
    };
    let polling = |notify: Vec<String>| HostConfig {
        poll,
        notify,
        leaves: Leaves::none(),
        folder: None,
        document: true,
    };

    // **`LOOM-entry`.** No definition names another: each host is told the
    // entry state of what is posted, of what each upstream hands over, and
    // of what its leaf gives as its result.
    let to_dev = [
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "returned"),
        Binding::upstream(&runner_url, "work-result", "returned"),
        Binding::upstream(&ci_url, "admission", "admitted"),
        Binding::upstream(&ci_url, "rejection", "rejected"),
    ];
    let dev_parts: LoomParts<Value> = example::definition_with("dev", lease)?
        .parts("dev")
        .map_err(|errors| weave::refused(&errors))?;
    let dev = weave::start(
        dev_listener,
        dev_parts,
        MemoryStore::new(),
        &to_dev,
        polling(downstream(&[&ci_url, &runner_url])),
    )?;
    let to_ci = [Binding::upstream(&dev_url, "candidate", "queued")];
    let ci = host::start_on(
        &example::path("ci"),
        ci_listener,
        None,
        &to_ci,
        polling(downstream(&[&dev_url])),
    )?;
    let leaf = Leaf::command(work)
        .result("worked", "reported")
        .result("work-failed", "failed");
    let with_work = HostConfig {
        poll,
        notify: downstream(&[&dev_url]),
        leaves: Leaves::none().bound("work", leaf),
        folder: None,
        document: true,
    };
    let to_runner = [Binding::upstream(&dev_url, "lease", "queued")];
    let runner = host::start_on(
        &example::path("runner"),
        runner_listener,
        None,
        &to_runner,
        with_work,
    )?;
    Ok(Weave { dev, ci, runner })
}

/// A work item as its author sends it: where the work is done and from
/// which commit, the brief, the check that must pass, and where the work
/// may change files.
fn work_item(id: &str, repository: &Path, base: &str) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: "work-item".to_string(),
        schema_version: 1,
        produced_by: "inbox".to_string(),
        produced_at: 1_000,
        depends_on: Vec::new(),
        record: json!({
            "id": id,
            "kind": "fix",
            "repository": repository,
            "base": base,
            "brief_path": "brief.md",
            "red_tests": ["sh check.sh"],
            "allowed_paths": ["src/"],
        }),
    }
}

async fn post(client: &reqwest::Client, base: &str, envelope: &Envelope) -> TestResult {
    let posted = client
        .post(format!("{base}{RECORDS_PATH}"))
        .json(envelope)
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 201);
    Ok(())
}

async fn poll(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!("{base}{RECORDS_PATH}/{record_type}?since=0"))
        .send()
        .await?
        .json()
        .await
}

/// The records of `record_type` the loom at the address holds, as they stand.
async fn holds(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
) -> Result<Vec<Envelope>, reqwest::Error> {
    client
        .get(format!("{base}{HELD_PATH}/{record_type}"))
        .send()
        .await?
        .json()
        .await
}

/// Poll the loom at `base` for records of `record_type` until `found`
/// returns something for what came back.
async fn wait_for<T>(
    client: &reqwest::Client,
    base: &str,
    path: &str,
    record_type: &str,
    found: impl Fn(&[Envelope]) -> Option<T>,
) -> Result<T, Failure> {
    for _ in 0..TRIES {
        let url = format!("{base}{path}/{record_type}");
        let envelopes: Vec<Envelope> = client.get(url).send().await?.json().await?;
        if let Some(value) = found(&envelopes) {
            return Ok(value);
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err(format!("no {record_type} at {base} was what the test waits for").into())
}

/// The first of `envelopes` whose record's `state` is `state`.
fn in_state(envelopes: &[Envelope], state: &str) -> Option<Envelope> {
    envelopes
        .iter()
        .find(|envelope| envelope.record["state"] == state)
        .cloned()
}

/// **`LOOM-weave-cycle`** / **`LOOM-effects`.** One work item is posted to
/// the dev loom, and nothing else is done by hand. The dev loom leases it;
/// the runner polls the lease and its host runs the work command, which
/// clones the repository, runs the agent, commits, runs the red test and
/// pushes; the runner holds the report as a record of its own, checks it and
/// produces a `work-result`; the dev loom polls it, holds it, and its gate
/// makes it the `candidate` naming the commit, while the work item it names
/// is replied to; the ci loom admits the candidate; the admission names the
/// work item, which ends at `done`. The commit the candidate names is on
/// the pushed branch, and holds the work.
///
/// **`LOOM-input`.** A second result for the same work, under a new ID,
/// arrives after that and leaves the work item `done`.
#[tokio::test]
async fn looms_weave_posted_work_item_comes_back_as_a_candidate_naming_a_pushed_commit()
-> TestResult {
    let scratch = Scratch::new("done")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    // The agent is handed the brief on stdin, and writes what it says.
    let agent = "mkdir -p src && cat >src/result.txt";
    let looms = start(LEASE, work_command(&scratch.0, agent)).await?;
    let client = reqwest::Client::new();

    post(
        &client,
        looms.dev.base_url(),
        &work_item("wi-local", &repository, &base),
    )
    .await?;
    let done = wait_for(
        &client,
        looms.dev.base_url(),
        HELD_PATH,
        "work-item",
        |items| in_state(items, "done"),
    )
    .await?;

    let candidates = poll(&client, looms.dev.base_url(), "candidate").await?;
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    let candidate = &candidates[0].record;
    assert_eq!(candidate["branch"], "work/wi-local");
    assert_eq!(candidate["repository"], json!(repository));
    let head = candidate["head"]
        .as_str()
        .ok_or("the candidate names no commit")?;
    assert_ne!(head, base);
    // The commit is the head of the pushed branch, and holds the work.
    assert_eq!(
        git(&repository, &["rev-parse", "refs/heads/work/wi-local"])?,
        head
    );
    let result = git(&repository, &["show", &format!("{head}:src/result.txt")])?;
    assert_eq!(result, "src/result.txt must say: fixed");

    // Nothing the runner reported was copied onto the work item.
    assert_eq!(done.record.get("head"), None);
    assert_eq!(done.record.get("green_tests"), None);

    // Each hop, by envelope ID. The runner's lease record produced the
    // `work` effect; the command's result names the effect, and so the
    // lease record. The result the result produced names the result and
    // the lease, and by the lease the dev loom finds its work item.
    let leases = holds(&client, looms.runner.base_url(), "lease").await?;
    assert_eq!(leases.len(), 1, "{leases:?}");
    let lease = leases[0].id.as_str();
    assert!(lease.starts_with("wi-local::lease::"), "{lease}");
    assert_eq!(leases[0].record["state"], "ended");
    assert_eq!(leases[0].record.get("head"), None);
    let results = holds(&client, looms.runner.base_url(), "worked").await?;
    assert_eq!(results.len(), 1, "{results:?}");
    let result = results[0].id.as_str();
    assert!(result.starts_with(&format!("{lease}::work::")), "{result}");
    assert_eq!(results[0].depends_on.len(), 1);
    assert_eq!(result, format!("{}::result", results[0].depends_on[0]));
    assert_eq!(results[0].record["state"], "finished");
    let results = poll(&client, looms.runner.base_url(), "work-result").await?;
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(
        results[0]
            .id
            .starts_with(&format!("{result}::work-result::")),
        "{}",
        results[0].id
    );
    assert_eq!(results[0].depends_on, [result, lease]);
    assert_eq!(results[0].produced_by, looms.runner.manifest().id);
    assert_eq!(looms.runner.manifest().name, "runner");

    // What the runner reported is what the dev loom holds as the result,
    // and what its gate read.
    let held = holds(&client, looms.dev.base_url(), "work-result").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].id, results[0].id);
    let result = &held[0].record;
    assert_eq!(result["state"], "candidate");
    assert_eq!(result["id"], "wi-local");
    assert_eq!(result["head"], head);
    assert_eq!(result["tested_on"], base.as_str());
    assert_eq!(result["red_tests"], json!(["sh check.sh"]));
    assert_eq!(result["allowed_paths"], json!(["src/"]));
    assert_eq!(result["green_tests"], json!(["sh check.sh"]));
    assert_eq!(result["changed_files"], json!(["src/result.txt"]));

    // The candidate names the result and the work item; the admission
    // names the candidate, and so the work item.
    assert_eq!(
        candidates[0].depends_on,
        [results[0].id.as_str(), "wi-local"]
    );
    let admissions = poll(&client, looms.ci.base_url(), "admission").await?;
    assert_eq!(admissions.len(), 1, "{admissions:?}");
    assert_eq!(admissions[0].depends_on, [candidates[0].id.as_str()]);
    let held = holds(&client, looms.dev.base_url(), "admission").await?;
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].record["state"], "admitted");

    // A reply that arrives late: the same result under a new ID. It is
    // held, and the work item it names stays `done`.
    let mut late = results[0].clone();
    late.id = "wi-local::late-result".to_string();
    post(&client, looms.dev.base_url(), &late).await?;
    wait_for(
        &client,
        looms.dev.base_url(),
        HELD_PATH,
        "work-result",
        |held| (held.len() == 2).then_some(()),
    )
    .await?;
    for _ in 0..10 {
        tokio::time::sleep(PAUSE).await;
        let items = holds(&client, looms.dev.base_url(), "work-item").await?;
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].record["state"], "done");
    }
    Ok(())
}

/// **`LOOM-weave-cycle`** / **`LOOM-host`.** With each loom notifying its
/// downstreams, the regular poll is not what moves the work: the looms here
/// poll once an hour, and one work item still goes from posted to `done`
/// across all three, the clone, the agent, the commit and the push
/// included, in about the time the work command takes. Each record crosses
/// when its upstream says it has something new. The bound is generous for
/// a slow machine and far below any poll.
#[tokio::test]
async fn looms_weave_notified_looms_finish_the_work_long_before_any_poll() -> TestResult {
    let scratch = Scratch::new("notified")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    let agent = "mkdir -p src && cat >src/result.txt";
    let hourly = Poll::Every(Duration::from_secs(3_600));
    let work = work_command(&scratch.0, agent);
    let looms = start_with(LEASE, work, hourly, true).await?;
    let client = reqwest::Client::new();
    let item = work_item("wi-notified", &repository, &base);

    let posted = Instant::now();
    post(&client, looms.dev.base_url(), &item).await?;
    let mut done = None;
    for _ in 0..12_000 {
        let items = holds(&client, looms.dev.base_url(), "work-item").await?;
        done = in_state(&items, "done");
        if done.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let took = posted.elapsed();

    assert!(done.is_some(), "the work item was not done in {took:?}");
    println!("posted to done, notified, polling hourly: {took:?}");
    assert!(took < Duration::from_secs(30), "{took:?}");
    // Each upstream was polled when it said so, and not on a timer: a
    // handful of polls in all, where the ten-millisecond poll makes
    // hundreds.
    let polls = looms.dev.polls() + looms.ci.polls() + looms.runner.polls();
    assert!((4..40).contains(&polls), "{polls} polls");
    let admissions = poll(&client, looms.ci.base_url(), "admission").await?;
    assert_eq!(admissions.len(), 1, "{admissions:?}");
    Ok(())
}

/// Whether the work can be done in a container here: docker replies, and
/// the agent image is built. Where it cannot, the test that needs it says so
/// and passes: no test here makes docker a requirement.
fn agent_image_is_built() -> bool {
    Command::new("docker")
        .args(["image", "inspect", "loom-agent:local"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// **`LOOM-effects`** / **`LOOM-host`.** The same work, done in a container.
/// The host and the looms are as they are for every other test here: the
/// leaf is still a command with a record on its stdin and one on its
/// stdout. `scripts/work` hands the agent a checkout inside a container and
/// pushes from outside it, and the work item ends at `done` on a commit
/// that is on the pushed branch. The agent could not see the repository
/// the checkout was cloned from, and no container is left behind.
///
/// Skipped where docker does not reply or `scripts/build-agent-image` has
/// not been run.
#[tokio::test]
async fn looms_effects_work_done_in_a_container_is_pushed_from_outside_it() -> TestResult {
    if !agent_image_is_built() {
        eprintln!("skipped: docker with the image loom-agent:local is not here");
        return Ok(());
    }
    // The bare repository is in the temporary directory, as ever. The
    // checkouts are made under the build directory, which docker can share.
    let scratch = Scratch::new("container")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    let shared = Path::new(env!("CARGO_TARGET_TMPDIR")).join("work-in-a-container");
    // The agent writes the brief where it is asked to, and says beside it
    // whether it can see the repository the work came from.
    let agent = format!(
        "mkdir -p src && cat >src/result.txt && if [ -e {} ]; then echo seen; else echo unseen; fi >src/origin.txt",
        repository.display()
    );
    let work = work_command_in("container", &shared, &agent);
    let looms = start(LEASE, work).await?;
    let client = reqwest::Client::new();

    post(
        &client,
        looms.dev.base_url(),
        &work_item("wi-boxed", &repository, &base),
    )
    .await?;
    wait_for(
        &client,
        looms.dev.base_url(),
        HELD_PATH,
        "work-item",
        |items| in_state(items, "done"),
    )
    .await?;

    let candidates = poll(&client, looms.dev.base_url(), "candidate").await?;
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    let head = candidates[0].record["head"].as_str().unwrap_or_default();
    assert_eq!(
        git(&repository, &["rev-parse", "refs/heads/work/wi-boxed"])?,
        head
    );
    let show = |path: &str| git(&repository, &["show", &format!("{head}:{path}")]);
    assert_eq!(show("src/result.txt")?, "src/result.txt must say: fixed");
    assert_eq!(show("src/origin.txt")?, "unseen");

    // The container is gone, and so is the checkout.
    let left = Command::new("docker")
        .args([
            "ps",
            "--all",
            "--quiet",
            "--filter",
            "name=loom-work-wi-boxed",
        ])
        .output()?;
    assert_eq!(String::from_utf8_lossy(&left.stdout).trim(), "");
    let checkouts = std::fs::read_dir(&shared)?.count();
    assert_eq!(checkouts, 0);
    Ok(())
}

/// When the latest lease on the work item ends, as the lease envelope says.
fn expiry(leases: &[Envelope]) -> Option<u64> {
    leases.last()?.record["lease_expiry"].as_u64()
}

/// **`LOOM-timeout`.** Work that is not done is claimed again. No agent is
/// configured, so the work command fails and says why; the runner holds
/// that result in `failed`, its lease is `ended`, and it produces
/// nothing; the dev loom hears nothing, its lease runs out, and it leases
/// the work item again. The second lease is a new record, so the runner
/// takes it and runs the command again. There is no `work-result` and no
/// `candidate`.
#[tokio::test]
async fn looms_timeout_unresolved_lease_runs_out_and_the_work_is_claimed_again() -> TestResult {
    let scratch = Scratch::new("again")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    let lease = Duration::from_millis(400);
    let looms = start(lease, work_command(&scratch.0, "")).await?;
    let client = reqwest::Client::new();

    post(
        &client,
        looms.dev.base_url(),
        &work_item("wi-again", &repository, &base),
    )
    .await?;
    let first = wait_for(&client, looms.dev.base_url(), RECORDS_PATH, "lease", expiry).await?;

    let failed = wait_for(
        &client,
        looms.runner.base_url(),
        HELD_PATH,
        "work-failed",
        |results| in_state(results, "failed"),
    )
    .await?;
    let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
    assert!(reason.contains("LOOM_AGENT is not set"), "{reason}");
    wait_for(
        &client,
        looms.runner.base_url(),
        HELD_PATH,
        "lease",
        |leases| in_state(leases, "ended"),
    )
    .await?;

    // The same work item, leased again: a second lease, that ends later.
    let second = wait_for(
        &client,
        looms.dev.base_url(),
        RECORDS_PATH,
        "lease",
        |leases| expiry(leases).filter(|expiry| *expiry > first),
    )
    .await?;
    assert!(second >= first + 400, "{first} then {second}");
    // The runner takes the second lease as a record of its own, and its
    // host runs the command for it: a second result.
    wait_for(
        &client,
        looms.runner.base_url(),
        HELD_PATH,
        "lease",
        |leases| (leases.len() >= 2).then_some(()),
    )
    .await?;
    wait_for(
        &client,
        looms.runner.base_url(),
        HELD_PATH,
        "work-failed",
        |results| (results.len() >= 2).then_some(()),
    )
    .await?;

    let results = poll(&client, looms.runner.base_url(), "work-result").await?;
    assert_eq!(results, []);
    assert_eq!(poll(&client, looms.dev.base_url(), "candidate").await?, []);
    assert_eq!(poll(&client, looms.ci.base_url(), "admission").await?, []);
    let branches = git(&repository, &["branch", "--list", "work/*"])?;
    assert_eq!(branches, "");
    Ok(())
}

/// **`LOOM-weave-cycle`** / **`LOOM-timeout`.** A second attempt does the
/// work. The agent here fails the first time it is run and does the work
/// the second time. The first lease is replied to with a failure and
/// produces nothing; it runs out, the dev loom leases the work item again,
/// the runner starts the second lease, and that attempt goes all the way:
/// the work item ends at `done`, on a candidate made from the second
/// lease's result.
#[tokio::test]
async fn looms_weave_second_lease_is_worked_on_and_brings_the_work_item_to_done() -> TestResult {
    let scratch = Scratch::new("second")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    let tried = scratch.0.join("tried");
    let agent = format!(
        "if [ -e {tried} ]; then mkdir -p src && cat >src/result.txt; else touch {tried}; exit 1; fi",
        tried = tried.display()
    );
    let lease = Duration::from_secs(2);
    let looms = start(lease, work_command(&scratch.0, &agent)).await?;
    let client = reqwest::Client::new();

    post(
        &client,
        looms.dev.base_url(),
        &work_item("wi-second", &repository, &base),
    )
    .await?;
    let failed = wait_for(
        &client,
        looms.runner.base_url(),
        HELD_PATH,
        "work-failed",
        |results| in_state(results, "failed"),
    )
    .await?;
    let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
    assert!(reason.contains("the agent command failed"), "{reason}");

    wait_for(
        &client,
        looms.dev.base_url(),
        HELD_PATH,
        "work-item",
        |items| in_state(items, "done"),
    )
    .await?;

    // Two leases at least: on a slow machine the second attempt may take
    // longer than the short lease here, and then there is a third.
    let leases = poll(&client, looms.dev.base_url(), "lease").await?;
    assert!(leases.len() >= 2, "{leases:?}");
    assert_ne!(leases[0].id, leases[1].id);
    // The runner took the second lease as a record of its own.
    let held = holds(&client, looms.runner.base_url(), "lease").await?;
    let held: Vec<&str> = held.iter().map(|lease| lease.id.as_str()).collect();
    assert_eq!(held[..2], [leases[0].id.as_str(), leases[1].id.as_str()]);
    // The first lease produced no result: the first result is a later
    // lease's.
    let results = poll(&client, looms.runner.base_url(), "work-result").await?;
    let first = results.first().ok_or("the runner produced no result")?;
    let replied = first.depends_on.last().map(String::as_str);
    assert_ne!(replied, Some(leases[0].id.as_str()));
    assert!(
        leases[1..].iter().any(|lease| replied == Some(&lease.id)),
        "{replied:?}"
    );
    // The candidate names a commit that was pushed.
    let candidates = poll(&client, looms.dev.base_url(), "candidate").await?;
    let head = candidates
        .first()
        .and_then(|candidate| candidate.record["head"].as_str())
        .ok_or("no candidate names a commit")?;
    assert_eq!(git(&repository, &["cat-file", "-t", head])?, "commit");
    let result = git(&repository, &["show", &format!("{head}:src/result.txt")])?;
    assert_eq!(result, "src/result.txt must say: fixed");
    Ok(())
}

/// **`LOOM-guard`.** A report is the runner's to check. The agent here
/// changes a file and the red test stays red: the work command reports
/// honestly, the runner's gate does not pass, and the report is
/// `unfinished` with no `work-result` sent.
#[tokio::test]
async fn looms_guard_runner_sends_no_result_while_a_red_test_is_red() -> TestResult {
    let scratch = Scratch::new("red")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    let agent = "mkdir -p src && echo wrong >src/result.txt";
    let looms = start(LEASE, work_command(&scratch.0, agent)).await?;
    let client = reqwest::Client::new();

    post(
        &client,
        looms.dev.base_url(),
        &work_item("wi-red", &repository, &base),
    )
    .await?;
    let unfinished = wait_for(
        &client,
        looms.runner.base_url(),
        HELD_PATH,
        "worked",
        |results| in_state(results, "unfinished"),
    )
    .await?;

    assert_eq!(unfinished.record["green_tests"], json!([]));
    assert_eq!(unfinished.record["red_tests"], json!(["sh check.sh"]));
    assert_eq!(
        unfinished.record["changed_files"],
        json!(["src/result.txt"])
    );
    assert_eq!(unfinished.record.get("failure_reason"), None);
    let results = poll(&client, looms.runner.base_url(), "work-result").await?;
    assert_eq!(results, []);
    Ok(())
}
