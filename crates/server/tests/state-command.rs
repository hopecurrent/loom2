//! A state's command, as the native host runs it.
//!
//! **`STOE-verb`** / **`STOE-exit`** / **`STOE-command`** / **`STOE-host`.**
//! A line is run with `sh -c`, and a list as the program and each
//! argument, with no shell; either is handed what it is given on its standard
//! input, for no longer than its limit, and how it ended is read as a way
//! out reads it: status 0 passed, any other end failed. A sto whose start
//! has a command is served, and its host runs the command for each record
//! placed there and tells `step` how command N ended. The sto's parts are
//! built by hand, so that each test says only its command.

mod support;

use std::convert::Infallible;
use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use stoe_core::{Exited, Transition};
use stoe_engine::construct::StoParts;
use stoe_engine::define::Weave;
use stoe_engine::{Command, Engine, Held, Line, MemoryStore, Stepped, Store, Verb};
use stoe_host::AsItStands;
use stoe_host::Served;
use stoe_host::keep::{self, Keep, Work};
use stoe_host::threading::Adapter;
use stoe_server::command::{Leaf, Leaves, run_line, run_list};
use stoe_server::events;
use stoe_server::http::{HELD_PATH, RECORDS_PATH};
use stoe_server::sto::{self, HostConfig, RunningSto};
use support::Failing;

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// Long enough for any line here that is not meant to run out of time.
const AMPLE: Duration = Duration::from_secs(60);

/// How many times a wait asks before it gives up, [`PAUSE`] apart.
const TRIES: usize = 4_000;
const PAUSE: Duration = Duration::from_millis(5);

/// A change is placed in `checking`, the start, whose command is `line`
/// run with `run`: it goes to `landing` when the command passed and to
/// `queued` when it failed.
fn parts(line: Line) -> Result<StoParts<Value>, Failure> {
    let mut parts: StoParts<Value> = Weave::new()
        .start("checking")
        .state("checking")
        .state("landing")
        .state("queued")
        .parts("checks")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.commands.push(Command {
        state: "checking".to_string(),
        verb: Verb::Run,
        line,
    });
    parts.table.push(after(Exited::Completed, "landing"));
    parts.table.push(after(Exited::Failed, "queued"));
    Ok(parts)
}

/// A way out of `checking` to `to` after its command ended as `exited`.
fn after(exited: Exited, to: &str) -> Transition<Value> {
    Transition {
        from: "checking".to_string(),
        event: format!("checking->{to}"),
        guard: None,
        to: to.to_string(),
        exited: Some(exited),
        timeout: false,
    }
}

/// The sto [`parts`] makes for `line`, kept in `store`, on a random
/// localhost port, its host given `leaves` and `leaves/` looked for in
/// `folder`.
async fn serve<S>(
    line: impl Into<Line>,
    store: S,
    leaves: Leaves,
    folder: &Path,
) -> Result<RunningSto, Failure>
where
    S: Keep<Value> + Send + 'static,
{
    let config = HostConfig {
        leaves,
        folder: Some(folder.to_path_buf()),
        token: None,
        adapters: Vec::new(),
        log_keep: None,
        weave_sha256: None,
        image: None,
        variables: Vec::new(),
    };
    serve_as(line, store, config).await
}

/// The sto [`parts`] makes for `line`, kept in `store`, on a random
/// localhost port, its host told `config`.
async fn serve_as<S>(
    line: impl Into<Line>,
    store: S,
    config: HostConfig,
) -> Result<RunningSto, Failure>
where
    S: Keep<Value> + Send + 'static,
{
    Ok(sto::start_at(("127.0.0.1", 0), parts(line.into())?, store, config).await?)
}

/// A folder in the temporary directory, of its own in this process,
/// removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, Failure> {
        let folder = format!("stoe-state-command-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("leaves"))?;
        Ok(Self(path))
    }

    /// The path of `name` in the folder.
    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The file `name` in the folder as words, or none when there is none.
    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.at(name)).ok()
    }

    /// The file `leaves/<name>`, a script that runs `body`.
    fn leaf(&self, name: &str, body: &str) -> TestResult {
        let path = self.at("leaves").join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A change of ID `id`, posted.
fn change(id: &str) -> Value {
    json!({ "id": id, "size": 3 })
}

/// Post `change`, its `Idempotency-Key` its ID.
fn sent(client: &reqwest::Client, base: &str, change: &Value) -> reqwest::RequestBuilder {
    let id = change["id"].as_str().unwrap_or_default();
    client
        .post(format!("{base}{RECORDS_PATH}"))
        .header("Idempotency-Key", format!("\"{id}\""))
        .json(change)
}

async fn post(client: &reqwest::Client, base: &str, change: &Value) -> TestResult {
    let posted = sent(client, base, change).send().await?;
    assert_eq!(posted.status().as_u16(), 201);
    Ok(())
}

/// The state of each change the sto at `base` holds, by its ID.
async fn states(client: &reqwest::Client, base: &str) -> Result<Vec<(String, String)>, Failure> {
    let held: Vec<AsItStands> = client
        .get(format!("{base}{HELD_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    Ok(held.into_iter().map(|one| (one.id, one.state)).collect())
}

/// Ask until `done` holds of what `ask` gives.
async fn wait_until<T, F>(
    mut ask: impl FnMut() -> F,
    done: impl Fn(&T) -> bool,
) -> Result<T, Failure>
where
    F: Future<Output = Result<T, Failure>>,
{
    for _ in 0..TRIES {
        let asked = ask().await?;
        if done(&asked) {
            return Ok(asked);
        }
        tokio::time::sleep(PAUSE).await;
    }
    Err("it never came to pass".into())
}

/// Post one change to a sto whose start runs `line`, with `leaves` and
/// the leaves folder in `scratch`, and wait for it to leave `checking`:
/// the state it went to.
async fn moved(
    line: impl Into<Line>,
    leaves: Leaves,
    scratch: &Scratch,
) -> Result<String, Failure> {
    let sto = serve(line, MemoryStore::new(), leaves, &scratch.0).await?;
    let client = reqwest::Client::new();
    let base = sto.base_url().to_string();
    post(&client, &base, &change("c-1")).await?;
    let held = wait_until(
        || states(&client, &base),
        |held| held.len() == 1 && held[0].1 != "checking",
    )
    .await?;
    sto.shutdown().await;
    Ok(held[0].1.clone())
}

/// **`STOE-verb`** / **`STOE-exit`** / **`STOE-host`.** A record placed in
/// a start whose command is `run` moves by how the command ended: `exit 0`
/// takes its completed way out, `exit 3` its failed one, whatever it wrote to
/// its standard error.
#[tokio::test]
async fn stoe_exit_start_command_moves_the_record_by_how_it_ended() -> TestResult {
    let scratch = Scratch::new("exit")?;
    assert_eq!(moved("exit 0", Leaves::none(), &scratch).await?, "landing");
    let failed = "echo the change is red >&2; exit 3";
    assert_eq!(moved(failed, Leaves::none(), &scratch).await?, "queued");
    Ok(())
}

/// **`STOE-gone`** / **`STOE-host`.** A command that failed, in a start
/// with only a completed way out, leaves its record nowhere to go: the host
/// holds it no longer, and serves it no longer. **`STOE-arrival`.** The
/// host keeps the post's `Idempotency-Key` all the same: the same key sent
/// again is replied to with the ID its record was held under, and is not
/// held again (R16). Another key is another record, under another ID.
#[tokio::test]
async fn stoe_gone_start_command_with_nowhere_to_go_lets_the_record_go() -> TestResult {
    let scratch = Scratch::new("gone")?;
    let mut parts = parts("exit 3".into())?;
    parts
        .table
        .retain(|row| row.exited == Some(Exited::Completed));
    let config = HostConfig {
        folder: Some(scratch.0.clone()),
        ..HostConfig::default()
    };
    let sto = sto::start_at(("127.0.0.1", 0), parts, MemoryStore::new(), config).await?;
    let client = reqwest::Client::new();
    let base = sto.base_url().to_string();

    post(&client, &base, &change("c-1")).await?;
    wait_until(|| states(&client, &base), Vec::is_empty).await?;

    let again = sent(&client, &base, &change("c-1")).send().await?;
    assert_eq!(again.status().as_u16(), 201);
    assert_eq!(again.json::<Value>().await?, json!({ "id": "1" }));
    assert!(states(&client, &base).await?.is_empty());
    let other = sent(&client, &base, &change("c-2")).send().await?;
    assert_eq!(other.json::<Value>().await?, json!({ "id": "2" }));
    sto.shutdown().await;
    Ok(())
}

/// **`STOE-exit`** / **`STOE-command`.** A command still running when the
/// limit the host gives for its line passes is killed, and the record
/// takes its failed way out.
#[tokio::test]
async fn stoe_exit_start_command_past_its_limit_is_killed_and_failed() -> TestResult {
    let scratch = Scratch::new("limit")?;
    let slow = Leaf::command("sleep 600").limited(Duration::from_millis(50));
    let leaves = Leaves::none().bound("slow", slow);
    assert_eq!(moved("slow", leaves, &scratch).await?, "queued");
    Ok(())
}

/// **`STOE-host`** / **`STOE-verb`.** The command is handed the record on
/// its standard input, as JSON, as it stands in the state it entered, and
/// nothing else: not the state, which is kept beside the record (decision
/// 0025, point 8).
#[tokio::test]
async fn stoe_host_start_command_is_handed_the_record() -> TestResult {
    let scratch = Scratch::new("stdin")?;
    let handed = scratch.at("handed");
    let line = format!("cat > '{}'", handed.display());
    assert_eq!(moved(line, Leaves::none(), &scratch).await?, "landing");

    let written = scratch.read("handed").unwrap_or_default();
    let record: Value = serde_json::from_str(&written)?;
    assert_eq!(record, json!({ "id": "c-1", "size": 3 }));
    Ok(())
}

/// **`STOE-command`.** A state's command is the host's command for its
/// line, when the host names one; else the file `leaves/<line>`; else the
/// line itself.
#[tokio::test]
async fn stoe_command_start_command_is_the_hosts_then_the_file_then_the_line() -> TestResult {
    let scratch = Scratch::new("lookup")?;
    let mark = |by: &str| format!("echo {by} > '{}'", scratch.at("mark").display());
    scratch.leaf("check", &mark("file"))?;

    let hosts = Leaves::none().with("check", mark("host"));
    assert_eq!(moved("check", hosts, &scratch).await?, "landing");
    assert_eq!(scratch.read("mark").as_deref(), Some("host\n"));

    assert_eq!(moved("check", Leaves::none(), &scratch).await?, "landing");
    assert_eq!(scratch.read("mark").as_deref(), Some("file\n"));

    assert_eq!(
        moved(mark("line"), Leaves::none(), &scratch).await?,
        "landing"
    );
    assert_eq!(scratch.read("mark").as_deref(), Some("line\n"));

    // A name with no leaf and no file is run as a line: `sh` finds no
    // such command, and it failed.
    assert_eq!(moved("lint", Leaves::none(), &scratch).await?, "queued");
    Ok(())
}

/// The list `items`, a command written as the program and each argument.
fn list(items: &[&str]) -> Line {
    Line::List(items.iter().map(|item| (*item).to_string()).collect())
}

/// **`STOE-command`** / **`STOE-verb`.** A state's command written as a
/// list is the program and each argument, and no shell splits, quotes or
/// expands any of them. Its first item is looked up as a line is: the
/// host's command for it, run with the rest as its arguments; else the
/// file `leaves/<name>`; else the program itself. A list with no program
/// fails.
#[tokio::test]
async fn stoe_command_start_command_written_as_a_list_is_never_split() -> TestResult {
    let scratch = Scratch::new("list")?;
    let mark = |by: &str| {
        let to = scratch.at("mark");
        format!("printf '%s\\n' {by} \"$#\" \"$@\" > '{}'", to.display())
    };
    scratch.leaf("check", &mark("file"))?;
    scratch.leaf("hosted", &mark("host"))?;

    let items = ["check", "a b", "$HOME", "*"];
    assert_eq!(
        moved(list(&items), Leaves::none(), &scratch).await?,
        "landing"
    );
    let said = scratch.read("mark").unwrap_or_default();
    assert_eq!(said, "file\n3\na b\n$HOME\n*\n");

    let hosted = scratch.at("leaves").join("hosted");
    let hosts = Leaves::none().with("check", format!("'{}'", hosted.display()));
    assert_eq!(
        moved(list(&["check", "a b"]), hosts, &scratch).await?,
        "landing"
    );
    assert_eq!(scratch.read("mark").as_deref(), Some("host\n1\na b\n"));

    // No leaf and no file: the first item is the program itself.
    let exits = list(&["sh", "-c", "exit \"$1\"", "sh", "3"]);
    assert_eq!(moved(exits, Leaves::none(), &scratch).await?, "queued");
    assert_eq!(moved(list(&[]), Leaves::none(), &scratch).await?, "queued");
    Ok(())
}

/// A store that hands out the same number for every command: two records
/// placed in the start are each told they started command 7.
struct OneNumber(MemoryStore<Value>);

impl Store<Value> for OneNumber {
    type Error = Infallible;

    fn id(&mut self) -> Result<String, Infallible> {
        self.0.id()
    }

    fn number(&mut self) -> Result<u64, Infallible> {
        Ok(7)
    }

    fn commanded(&self, number: u64) -> Result<Option<Held<Value>>, Infallible> {
        self.0.commanded(number)
    }

    fn due(&self, now: u64) -> Result<Vec<Held<Value>>, Infallible> {
        self.0.due(now)
    }

    fn save(&mut self, held: Held<Value>, wake: Option<u64>) -> Result<(), Infallible> {
        self.0.save(held, wake)
    }

    fn forget(&mut self, id: &str) -> Result<(), Infallible> {
        self.0.forget(id)
    }

    fn next_wake(&self) -> Result<Option<u64>, Infallible> {
        self.0.next_wake()
    }
}

impl Keep<Value> for OneNumber {
    fn sent(&self, key: &str) -> Result<Option<String>, Infallible> {
        Ok(self.0.sent(key).map(str::to_string))
    }

    fn one_write<E>(
        engine: &mut Engine<Value, Self>,
        key: Option<&str>,
        work: impl Work<Value, Self, E>,
    ) -> Result<Result<Stepped, E>, Infallible> {
        let before = engine.store().0.clone();
        let stepped = work(engine);
        match &stepped {
            Ok(done) => {
                if let Some((key, held)) = keep::kept(key, done) {
                    engine.store_mut().0.keep_sent(key, held);
                }
            }
            Err(_) => engine.store_mut().0 = before,
        }
        Ok(stepped)
    }
}

impl Served<Value> for OneNumber {
    fn every_held(&self) -> Result<Vec<Held<Value>>, Infallible> {
        self.0.every_held()
    }
}

/// **`STOE-host`** / **`STOE-exit`.** The same command started twice, by
/// its number, while it runs, runs once: the second start runs nothing,
/// and one ending is handed back, which moves the record that holds the
/// number.
#[tokio::test]
async fn stoe_host_same_command_started_twice_runs_once() -> TestResult {
    let scratch = Scratch::new("twice")?;
    let gate = scratch.at("gate");
    let line = format!(
        "cat >> '{}'; echo >> '{}'; while [ ! -f '{}' ]; do sleep 0.01; done",
        scratch.at("ran").display(),
        scratch.at("ran").display(),
        gate.display()
    );
    let sto = serve(
        line,
        OneNumber(MemoryStore::new()),
        Leaves::none(),
        &scratch.0,
    )
    .await?;
    let client = reqwest::Client::new();
    let base = sto.base_url().to_string();

    // Both are placed while the first command waits at its gate.
    post(&client, &base, &change("c-1")).await?;
    post(&client, &base, &change("c-2")).await?;
    std::fs::write(&gate, "")?;

    let held = wait_until(
        || states(&client, &base),
        |held| held.iter().any(|(_, state)| state == "landing"),
    )
    .await?;
    let ran = scratch.read("ran").unwrap_or_default();
    assert_eq!(ran.lines().count(), 1, "{ran}");
    let checking = held.iter().filter(|(_, state)| state == "checking").count();
    assert_eq!(checking, 1, "{held:?}");
    sto.shutdown().await;
    Ok(())
}

/// **`STOE-exit`.** Decision 0035, "Where the two hosts differ": an
/// ending the store could not keep is not lost. The laptop says it again a
/// second later, until it is kept, and the record moves by it; the command
/// is not run again. Before, the ending was lost and the record stayed in
/// `checking`.
#[tokio::test]
async fn decision_0035_an_ending_the_store_could_not_keep_is_said_again() -> TestResult {
    let scratch = Scratch::new("again")?;
    let line = format!("echo >> '{}'", scratch.at("ran").display());
    // The post is the store's first write, and the command's ending its
    // second, which fails.
    let store = Failing::writes(&[2]);
    let sto = serve(line, store, Leaves::none(), &scratch.0).await?;
    let client = reqwest::Client::new();
    let base = sto.base_url().to_string();

    let began = Instant::now();
    post(&client, &base, &change("c-1")).await?;
    let held = wait_until(
        || states(&client, &base),
        |held| held.len() == 1 && held[0].1 != "checking",
    )
    .await?;

    assert_eq!(held[0].1, "landing");
    assert!(
        began.elapsed() >= Duration::from_millis(900),
        "said again at once"
    );
    let ran = scratch.read("ran").unwrap_or_default();
    assert_eq!(ran.lines().count(), 1, "{ran}");
    sto.shutdown().await;
    Ok(())
}

/// Decision 0035, "Where the two hosts differ": a post refused when the
/// store also fails to keep its step is said `refused` all the same, and is
/// replied with the store's error. Before, the laptop said nothing.
#[tokio::test]
async fn decision_0035_a_post_refused_when_its_write_fails_is_said_refused() -> TestResult {
    let scratch = Scratch::new("refused")?;
    let said = scratch.at("events");
    let written: Adapter = serde_json::from_value(json!({
        "command": format!("cat >> '{0}'; echo >> '{0}'", said.display()),
        "events": ["stoelzl.record.refused"]
    }))?;
    let config = HostConfig {
        adapters: vec![events::Adapter::settle(written, |_| None)?],
        ..HostConfig::default()
    };
    let sto = serve_as("true", Failing::writes(&[1]), config).await?;
    let client = reqwest::Client::new();
    let base = sto.base_url().to_string();

    let posted = client
        .post(format!("{base}{RECORDS_PATH}?state=nowhere"))
        .header("Idempotency-Key", "\"c-1\"")
        .json(&change("c-1"))
        .send()
        .await?;
    assert_eq!(posted.status().as_u16(), 500);
    let reply: Value = posted.json().await?;
    assert_eq!(reply["error"], "record store: the disk failed");

    let events = wait_until(
        || async { Ok(scratch.read("events").unwrap_or_default()) },
        |events| events.ends_with('\n'),
    )
    .await?;
    let event: Value = serde_json::from_str(events.trim())?;
    assert_eq!(event["type"], "stoelzl.record.refused");
    assert_eq!(event["subject"], "c-1");
    assert_eq!(
        event["data"]["message"],
        "\"nowhere\" is not a state the sto has"
    );
    assert!(states(&client, &base).await?.is_empty());
    sto.shutdown().await;
    Ok(())
}

/// **`STOE-host`.** A command still running when the sto stops is
/// killed: stopping waits for no command, and `step` is told nothing of
/// it, so the record stays where it was.
#[tokio::test]
async fn stoe_host_command_running_when_the_sto_stops_is_killed() -> TestResult {
    let scratch = Scratch::new("stop")?;
    let line = format!("echo > '{}'; sleep 600", scratch.at("began").display());
    let sto = serve(line, MemoryStore::new(), Leaves::none(), &scratch.0).await?;
    let client = reqwest::Client::new();
    let base = sto.base_url().to_string();

    post(&client, &base, &change("c-1")).await?;
    wait_until(|| async { Ok(scratch.read("began")) }, Option::is_some).await?;
    let held = states(&client, &base).await?;
    assert_eq!(held, [("1".to_string(), "checking".to_string())]);
    sto.shutdown().await;
    Ok(())
}

/// **`STOE-exit`.** A line's exit status is how it ended: `exit 0` passed,
/// `exit 3` failed with status 3, and what it printed on each stream is
/// kept apart.
#[tokio::test]
async fn stoe_exit_a_line_ends_with_its_status() {
    let passed = run_line("echo out; echo err >&2; exit 0", AMPLE, Vec::new()).await;
    assert_eq!(passed.exit.as_ref().ok().and_then(|s| s.code()), Some(0));
    assert_eq!(passed.stdout, b"out\n");
    assert_eq!(passed.stderr, b"err\n");
    assert_eq!(passed.exited(), Exited::Completed);

    let failed = run_line("exit 3", AMPLE, Vec::new()).await;
    assert_eq!(failed.exit.as_ref().ok().and_then(|s| s.code()), Some(3));
    assert_eq!(failed.exited(), Exited::Failed);
}

/// **`STOE-exit`** / **`STOE-verb`.** A list's program is run with each
/// item after it as one argument, and ends with its status; a list with no
/// program, or a program there is none of, could not be started and
/// failed.
#[tokio::test]
async fn stoe_exit_a_list_ends_with_its_status() {
    let words = ["printf", "%s|", "a b", "$HOME"].map(str::to_string);
    let passed = run_list(&words, AMPLE, Vec::new()).await;
    assert_eq!(passed.stdout, b"a b|$HOME|");
    assert_eq!(passed.exited(), Exited::Completed);

    let none = run_list(&[], AMPLE, Vec::new()).await;
    assert!(
        none.said().contains("the list names no program"),
        "{}",
        none.said()
    );
    assert_eq!(none.exited(), Exited::Failed);

    let missing = ["stoe-no-such-program".to_string()];
    assert_eq!(
        run_list(&missing, AMPLE, Vec::new()).await.exited(),
        Exited::Failed
    );
}

/// **`STOE-exit`.** A line killed by a signal has a status and no code: it
/// failed.
#[tokio::test]
async fn stoe_exit_a_line_killed_by_a_signal_failed() {
    let ran = run_line("kill -9 $$", AMPLE, Vec::new()).await;
    assert!(
        ran.exit
            .as_ref()
            .is_ok_and(|status| status.code().is_none())
    );
    assert_eq!(ran.exited(), Exited::Failed);
}

/// **`STOE-exit`** / **`STOE-host`.** A line still running when its limit
/// passes is killed, and has no exit: it failed, and why says it ran out of
/// time. It does not wait on its own sleep.
#[tokio::test]
async fn stoe_exit_a_line_past_its_limit_has_no_exit() {
    let ran = run_line("sleep 600", Duration::from_millis(50), Vec::new()).await;
    let why = ran.exit.as_ref().err().cloned().unwrap_or_default();
    assert!(why.contains("ran out of time"), "{why}");
    assert!(ran.stdout.is_empty());
    assert_eq!(ran.exited(), Exited::Failed);
}

/// **`STOE-host`.** A line is handed its standard input whole.
#[tokio::test]
async fn stoe_host_a_line_is_handed_its_standard_input() {
    let ran = run_line("cat", AMPLE, b"{\"size\": 3}".to_vec()).await;
    assert_eq!(ran.stdout, b"{\"size\": 3}");
    assert_eq!(ran.exited(), Exited::Completed);
}
