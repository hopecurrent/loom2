//! A threading that names an `image`: on the laptop host, every command of
//! the weave runs in a new container of it.
//!
//! **`LOOM-command`.** Decision 0029, points 1 and 2: a weave's tools live
//! in its image, and a laptop runs each command there, not with the
//! machine's tools. The binary is run as a process, talked to over HTTP,
//! with a fake `docker` first on its `PATH`: a small sh script that writes
//! its arguments to a file and runs what comes after the image, in the
//! weave's folder, as the image would in its working directory. So these
//! tests need no Docker.

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use stoe_engine::AsItStands;
use stoe_server::http::{HELD_PATH, RECORDS_PATH};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// The image the threadings here name.
const IMAGE: &str = "stoe-test:local";

/// A folder in the temporary directory, removed when dropped: the weave,
/// its `leaves/`, the threading, the fake `docker` in `bin/`, and the file
/// it writes its arguments to.
struct Weave(PathBuf);

impl Weave {
    /// A folder named for `test`, holding `written` as `weave.json` and `leaves/named`, a
    /// command that passes when its record says `"ok":true`.
    fn new(test: &str, written: &Value) -> Result<Self, Failure> {
        let folder = std::env::temp_dir().join(format!("loom-image-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("leaves"))?;
        std::fs::create_dir_all(folder.join("bin"))?;
        let weave = Self(folder);
        std::fs::write(weave.0.join("weave.json"), written.to_string())?;
        weave.script("leaves/named", "grep -q '\"ok\":true'")?;
        let docker = format!(
            "line=\n\
             for a in \"$@\"; do line=\"$line[$a]\"; done\n\
             printf '%s\\n' \"$line\" >>'{log}'\n\
             [ \"$1\" = run ] || exit 0\n\
             while [ \"$1\" != --entrypoint ]; do shift; done\n\
             shift 3\n\
             cd '{folder}' && exec \"$@\"",
            log = weave.log().display(),
            folder = weave.0.display(),
        );
        weave.script("bin/docker", &docker)?;
        Ok(weave)
    }

    /// Write `body` as the sh script `name` in the folder, executable.
    fn script(&self, name: &str, body: &str) -> Result<(), Failure> {
        let path = self.0.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(())
    }

    /// The file the fake `docker` writes its arguments to, one call a line.
    fn log(&self) -> PathBuf {
        self.0.join("docker.log")
    }

    /// Each call of the fake `docker`, its arguments each in brackets.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Start the binary on a threading of this weave with `more` keys, on
    /// a free port, with `path` as its `PATH`: the process, and the address
    /// it serves.
    async fn start(&self, more: &Value, path: &str) -> Result<(Child, String), Failure> {
        let mut threading = json!({ "weave": self.0.join("weave.json"), "port": 0 });
        if let (Some(threading), Some(more)) = (threading.as_object_mut(), more.as_object()) {
            threading.extend(more.clone());
        }
        let file = self.0.join("threading.json");
        std::fs::write(&file, threading.to_string())?;
        let mut process = Command::new(env!("CARGO_BIN_EXE_sto"))
            .arg("--host")
            .arg(&file)
            .env("PATH", path)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let stdout = process.stdout.take().ok_or("the process has no stdout")?;
        let mut lines = BufReader::new(stdout).lines();
        let base = loop {
            let line = lines.next_line().await?.ok_or("the loom never listened")?;
            if let Some((_, url)) = line.split_once(" listening on ") {
                break url.to_string();
            }
        };
        Ok((process, base))
    }

    /// The `PATH` with the fake `docker` first, the machine's after it.
    fn path(&self) -> String {
        let machine = std::env::var("PATH").unwrap_or_default();
        format!("{}:{machine}", self.0.join("bin").display())
    }
}

impl Drop for Weave {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Post `records` to the loom at `base`, and wait until it holds `count`
/// records and none is in a state that runs a command, `running`: the
/// states then, in the order the records were posted.
async fn settled(
    base: &str,
    records: &[Value],
    count: usize,
    running: &[&str],
) -> Result<Vec<String>, Failure> {
    let client = reqwest::Client::new();
    for record in records {
        let posted = client
            .post(format!("{base}{RECORDS_PATH}"))
            .json(record)
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201);
    }
    let mut states = Vec::new();
    for _ in 0..4_000 {
        let held: Vec<AsItStands> = client
            .get(format!("{base}{HELD_PATH}"))
            .send()
            .await?
            .json()
            .await?;
        states = held.iter().map(|one| one.state.clone()).collect();
        if states.len() == count && states.iter().all(|s| !running.contains(&s.as_str())) {
            return Ok(states);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Err(format!("the records never settled: {states:?}").into())
}

/// A weave that runs each kind of command in turn: a line, a name the
/// threading gives a leaf for, a name found in `leaves/`, and a list whose
/// program is that name. Each passes on a record that says `"ok":true`,
/// and a record that fails one is `no`.
fn each_kind() -> Value {
    let step = |run: Value, next: &str| json!({ "run": run, "move": [{ "completed": next }, { "failed": "no" }] });
    json!({
        "weavecode": 1,
        "start": "line",
        "state": {
            "line": step(json!("grep -q '\"ok\":true'"), "leaf"),
            "leaf": step(json!("check"), "named"),
            "named": step(json!("named"), "listed"),
            "listed": step(json!(["named", "an argument"]), "yes"),
            "yes": {}, "no": {}
        }
    })
}

/// The leaf the threadings here give for `check`.
fn check_leaf() -> Value {
    json!({ "check": { "command": "grep -q '\"ok\":true' && true" } })
}

/// The states [`each_kind`] runs a command in.
const RUNNING: [&str; 4] = ["line", "leaf", "named", "listed"];

/// What `docker run` is called with for a command, before what is run in
/// the container, with the container's name.
fn run_of(name: &str) -> String {
    format!("[run][--rm][-i][--name][{name}][--entrypoint][][{IMAGE}]")
}

/// The container's name in one call of `docker run`, when it is one.
fn name_in(call: &str) -> Option<&str> {
    call.strip_prefix("[run][--rm][-i][--name][")?
        .split(']')
        .next()
}

/// **`LOOM-command`.** Decision 0029, points 1 and 2. With `image`, a
/// line, a leaf's command, a name found in `leaves/` and a list are each
/// run as `docker run --rm -i --name stoe-<the host's pid>-<number>
/// --entrypoint "" <image>`, then `sh -c <line>` or the list. A name in
/// `leaves/` is handed as `leaves/<name>`, relative to the image's working
/// directory. The record is on the command's stdin, and moves by its exit
/// status: one that says `"ok":true` passes all four, one that does not
/// fails the first.
#[tokio::test]
async fn looms_command_with_an_image_runs_every_command_in_a_container() -> TestResult {
    let weave = Weave::new("each", &each_kind())?;
    let more = json!({ "image": IMAGE, "leaves": check_leaf() });
    let (process, base) = weave.start(&more, &weave.path()).await?;
    let pid = process.id().ok_or("the process has no ID")?;

    let states = settled(&base, &[json!({ "ok": true })], 1, &RUNNING).await?;
    assert_eq!(states, ["yes"]);
    let calls = weave.calls();
    let names: Vec<&str> = calls.iter().filter_map(|call| name_in(call)).collect();
    assert_eq!(names.len(), 4, "{calls:?}");
    for name in &names {
        let number = name
            .strip_prefix(&format!("stoe-{pid}-"))
            .unwrap_or_default();
        assert!(number.parse::<u64>().is_ok(), "{name}");
    }
    let ran: Vec<String> = calls
        .iter()
        .zip(&names)
        .map(|(call, name)| call.replacen(&run_of(name), "", 1))
        .collect();
    assert_eq!(
        ran,
        [
            "[sh][-c][grep -q '\"ok\":true']",
            "[sh][-c][grep -q '\"ok\":true' && true]",
            "[sh][-c]['leaves/named']",
            "[leaves/named][an argument]",
        ]
    );

    let states = settled(
        &base,
        &[json!({ "ok": true }), json!({ "ok": false })],
        3,
        &RUNNING,
    )
    .await?;
    assert_eq!(states, ["yes", "yes", "no"]);
    assert_eq!(weave.calls().len(), 4 + 4 + 1);
    drop(process);
    Ok(())
}

/// **`LOOM-command`.** Decision 0029. A command still running at its limit
/// has its container killed by its name, `docker kill <name>`, before its
/// `docker` client is: it has failed.
#[tokio::test]
async fn looms_command_in_an_image_past_its_limit_has_its_container_killed() -> TestResult {
    let written = json!({
        "weavecode": 1,
        "start": "slow",
        "state": {
            "slow": { "run": "slow", "move": [{ "completed": "yes" }, { "failed": "no" }] },
            "yes": {}, "no": {}
        }
    });
    let weave = Weave::new("limit", &written)?;
    let more = json!({
        "image": IMAGE,
        "leaves": { "slow": { "command": "sleep 30", "limit": "1s" } }
    });
    let (process, base) = weave.start(&more, &weave.path()).await?;

    let states = settled(&base, &[json!({})], 1, &["slow"]).await?;
    assert_eq!(states, ["no"]);
    // The fake writes its line when it starts, which on a busy machine may
    // be after the kill: the two calls are found by what they say.
    let calls = weave.calls();
    let name = calls
        .iter()
        .find_map(|call| name_in(call))
        .ok_or_else(|| format!("docker run was not called: {calls:?}"))?;
    assert!(calls.contains(&format!("[kill][{name}]")), "{calls:?}");
    assert_eq!(calls.len(), 2, "{calls:?}");
    drop(process);
    Ok(())
}

/// **`LOOM-command`.** Decision 0029. With `image`, a `docker` that cannot
/// be found is a command that failed: the record takes the failed way.
#[tokio::test]
async fn looms_command_in_an_image_with_no_docker_fails() -> TestResult {
    let weave = Weave::new("none", &each_kind())?;
    let more = json!({ "image": IMAGE, "leaves": check_leaf() });
    let empty = weave.0.join("leaves");
    let (process, base) = weave.start(&more, &path_of(&empty)).await?;

    let states = settled(&base, &[json!({ "ok": true })], 1, &RUNNING).await?;
    assert_eq!(states, ["no"]);
    drop(process);
    Ok(())
}

/// `folder` as a `PATH` of one folder.
fn path_of(folder: &Path) -> String {
    folder.display().to_string()
}

/// **`LOOM-command`.** Without `image`, `docker` is never called: each
/// command runs on the machine, as it did before decision 0029.
#[tokio::test]
async fn looms_command_without_an_image_never_calls_docker() -> TestResult {
    let weave = Weave::new("bare", &each_kind())?;
    let more = json!({ "leaves": check_leaf() });
    let (process, base) = weave.start(&more, &weave.path()).await?;

    let states = settled(
        &base,
        &[json!({ "ok": true }), json!({ "ok": false })],
        2,
        &RUNNING,
    )
    .await?;
    assert_eq!(states, ["yes", "no"]);
    assert_eq!(weave.calls(), Vec::<String>::new());
    drop(process);
    Ok(())
}
