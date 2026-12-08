//! The work is done: a dev loom, a ci loom and a runner loom, on one machine.
//!
//! **`LOOM-weave-cycle`** / **`LOOM-effects`.** The three built-in looms are
//! started on random localhost ports and told each other's address. The
//! runner's host is told one thing more: the command for its `work` effect
//! is `scripts/work`, with a stand-in agent that is one line of shell. The
//! repository the work is done in is a bare git repository in the temporary
//! directory, so nothing here leaves the machine.
//!
//! A test posts one work item to the dev loom and then only watches.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use loom_core::Envelope;
use loom_engine::MemoryStore;
use loom_server::command::Commands;
use loom_server::domains::{self, dev};
use loom_server::http::RECORDS_PATH;
use loom_server::weave::{self, HostConfig, RunningLoom};
use serde_json::{Value, json};
use tokio::net::TcpListener;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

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
/// answer with what it printed.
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
/// that fails until `src/answer.txt` says `fixed`. Answers with the
/// repository's path and the commit.
fn seeded_repository(scratch: &Path) -> Result<(PathBuf, String), Failure> {
    let remote = scratch.join("remote.git");
    let seed = scratch.join("seed");
    std::fs::create_dir_all(&remote)?;
    std::fs::create_dir_all(&seed)?;
    git(&remote, &["init", "--quiet", "--bare", "-b", "main"])?;
    git(&seed, &["init", "--quiet", "-b", "main"])?;
    std::fs::write(seed.join("check.sh"), "grep -q fixed src/answer.txt\n")?;
    std::fs::write(seed.join("brief.md"), "src/answer.txt must say: fixed\n")?;
    git(&seed, &["add", "--all"])?;
    git(&seed, &["commit", "--quiet", "-m", "a check that fails"])?;
    let remote_path = remote.to_string_lossy().to_string();
    git(&seed, &["push", "--quiet", &remote_path, "main"])?;
    let base = git(&seed, &["rev-parse", "HEAD"])?;
    Ok((remote, base))
}

/// The command for the runner's `work` effect: `scripts/work`, making its
/// checkouts in `scratch`, with `agent` as the command that does the work.
/// git reads no configuration but the checkout's own.
fn work_command(scratch: &Path, agent: &str) -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/work");
    format!(
        "GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 LOOM_SCRATCH='{}' LOOM_AGENT='{agent}' '{}'",
        scratch.display(),
        script.display(),
    )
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
    let dev_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let ci_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let runner_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let dev_url = format!("http://{}", dev_listener.local_addr()?);
    let ci_url = format!("http://{}", ci_listener.local_addr()?);
    let runner_url = format!("http://{}", runner_listener.local_addr()?);
    let polling = || HostConfig {
        poll: POLL,
        commands: Commands::none(),
    };

    let dev = weave::start(
        dev_listener,
        domains::dev_parts_with(lease)?,
        MemoryStore::new(),
        &[ci_url, runner_url],
        polling(),
    )?;
    let to_dev = [dev_url];
    let ci = domains::start_on("ci", ci_listener, None, &to_dev, polling())?;
    let with_work = HostConfig {
        poll: POLL,
        commands: Commands::none().with("work", work),
    };
    let runner = domains::start_on("runner", runner_listener, None, &to_dev, with_work)?;
    Ok(Weave { dev, ci, runner })
}

/// A work item as its author sends it: where the work is done and from
/// which commit, the brief, the check that must pass, and where the work
/// may change files.
fn work_item(id: &str, repository: &Path, base: &str) -> Envelope {
    Envelope {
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

/// Poll the loom at `base` for records of `record_type` until `found`
/// answers for what came back.
async fn wait_for<T>(
    client: &reqwest::Client,
    base: &str,
    record_type: &str,
    found: impl Fn(&[Envelope]) -> Option<T>,
) -> Result<T, Failure> {
    for _ in 0..TRIES {
        if let Some(value) = found(&poll(client, base, record_type).await?) {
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
/// pushes; the runner checks the report and produces a `work-result`; the
/// dev loom polls it and its gate makes the work item a `candidate` naming
/// the commit; the ci loom admits it; the dev loom ends at `done`. The
/// commit the candidate names is on the pushed branch, and holds the work.
#[tokio::test]
async fn looms_weave_posted_work_item_comes_back_as_a_candidate_naming_a_pushed_commit()
-> TestResult {
    let scratch = Scratch::new("done")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    // The agent is handed the brief on stdin, and writes what it says.
    let agent = "mkdir -p src && cat >src/answer.txt";
    let looms = start(dev::LEASE, work_command(&scratch.0, agent)).await?;
    let client = reqwest::Client::new();

    post(
        &client,
        looms.dev.base_url(),
        &work_item("wi-local", &repository, &base),
    )
    .await?;
    let done = wait_for(&client, looms.dev.base_url(), "work-item", |items| {
        in_state(items, "done")
    })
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
    let answer = git(&repository, &["show", &format!("{head}:src/answer.txt")])?;
    assert_eq!(answer, "src/answer.txt must say: fixed");

    // What the runner reported is what the dev loom's gate read.
    assert_eq!(done.record["head"], head);
    assert_eq!(done.record["tested_on"], base.as_str());
    assert_eq!(done.record["green_tests"], json!(["sh check.sh"]));
    assert_eq!(done.record["changed_files"], json!(["src/answer.txt"]));

    // The runner's result is about the lease, and so about the work item;
    // it was placed by the dev loom because the runner is called `runner`.
    let results = poll(&client, looms.runner.base_url(), "work-result").await?;
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].depends_on, ["wi-local::lease"]);
    assert_eq!(results[0].produced_by, looms.runner.manifest().id);
    assert_eq!(looms.runner.manifest().name, "runner");
    assert_eq!(results[0].record.get("red_tests"), None);
    assert_eq!(results[0].record.get("allowed_paths"), None);

    let admissions = poll(&client, looms.ci.base_url(), "admission").await?;
    assert_eq!(admissions.len(), 1, "{admissions:?}");
    Ok(())
}

/// When the lease on the work item ends, as the lease envelope says.
fn expiry(leases: &[Envelope]) -> Option<u64> {
    leases.first()?.record["lease_expiry"].as_u64()
}

/// **`LOOM-timeout`.** Work that is not done is claimed again. No agent is
/// configured, so the work command fails and says why; the runner places
/// the lease in `failed` and produces nothing; the dev loom hears nothing,
/// its lease runs out, and it leases the work item again. There is no
/// `work-result` and no `candidate`.
#[tokio::test]
async fn looms_timeout_unanswered_lease_runs_out_and_the_work_is_claimed_again() -> TestResult {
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
    let first = wait_for(&client, looms.dev.base_url(), "lease", expiry).await?;

    let failed = wait_for(&client, looms.runner.base_url(), "lease", |leases| {
        in_state(leases, "failed")
    })
    .await?;
    let reason = failed.record["failure_reason"].as_str().unwrap_or_default();
    assert!(reason.contains("LOOM_AGENT is not set"), "{reason}");

    // The same work item, leased again: a lease that ends later.
    let second = wait_for(&client, looms.dev.base_url(), "lease", |leases| {
        expiry(leases).filter(|expiry| *expiry > first)
    })
    .await?;
    assert!(second >= first + 400, "{first} then {second}");

    let results = poll(&client, looms.runner.base_url(), "work-result").await?;
    assert_eq!(results, []);
    assert_eq!(poll(&client, looms.dev.base_url(), "candidate").await?, []);
    assert_eq!(poll(&client, looms.ci.base_url(), "admission").await?, []);
    let branches = git(&repository, &["branch", "--list", "work/*"])?;
    assert_eq!(branches, "");
    Ok(())
}

/// **`LOOM-guard`.** A report is the runner's to check. The agent here
/// changes a file and the red test stays red: the work command reports
/// honestly, the runner's gate does not pass, and the lease is `failed`
/// with no `work-result` sent.
#[tokio::test]
async fn looms_guard_runner_sends_no_result_while_a_red_test_is_red() -> TestResult {
    let scratch = Scratch::new("red")?;
    let (repository, base) = seeded_repository(&scratch.0)?;
    let agent = "mkdir -p src && echo wrong >src/answer.txt";
    let looms = start(dev::LEASE, work_command(&scratch.0, agent)).await?;
    let client = reqwest::Client::new();

    post(
        &client,
        looms.dev.base_url(),
        &work_item("wi-red", &repository, &base),
    )
    .await?;
    let failed = wait_for(&client, looms.runner.base_url(), "lease", |leases| {
        in_state(leases, "failed")
    })
    .await?;

    assert_eq!(failed.record["green_tests"], json!([]));
    assert_eq!(failed.record["changed_files"], json!(["src/answer.txt"]));
    assert_eq!(failed.record["failure_reason"], Value::Null);
    let results = poll(&client, looms.runner.base_url(), "work-result").await?;
    assert_eq!(results, []);
    Ok(())
}
