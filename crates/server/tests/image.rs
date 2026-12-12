//! A threading that names an `image`: on the laptop host, every command of
//! the weave runs in a new container of it.
//!
//! **`STOL-command`.** Decision 0029, points 1 and 2: a weave's tools live
//! in its image, and a laptop runs each command there, not with the
//! machine's tools. The binary is run as a process, talked to over HTTP,
//! with a fake `docker` first on its `PATH`: a small sh script that writes
//! its arguments to a file and runs what comes after the image, in the
//! weave's folder, as the image would in its working directory. So these
//! tests need no Docker.
//!
//! Decision 0031, point 4: the container is handed the variables the
//! threading names. The fake writes each `-e NAME` it is given, and the
//! value of `NAME` in its own environment, to a second file.

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use stol_host::AsItStands;
use stol_server::http::{HELD_PATH, RECORDS_PATH};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// The image the threadings here name.
const IMAGE: &str = "stol-test:local";

/// A folder in the temporary directory, removed when dropped: the weave,
/// its `leaves/`, the threading, the fake `docker` in `bin/`, and the file
/// it writes its arguments to.
struct Weave(PathBuf);

impl Weave {
    /// A folder named for `test`, holding `written` as `weave.json` and `leaves/named`, a
    /// command that passes when its record says `"ok":true`.
    fn new(test: &str, written: &Value) -> Result<Self, Failure> {
        let folder = std::env::temp_dir().join(format!("stol-image-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("leaves"))?;
        std::fs::create_dir_all(folder.join("bin"))?;
        let weave = Self(folder);
        std::fs::write(weave.0.join("weave.json"), written.to_string())?;
        weave.script("leaves/named", "grep -q '\"ok\":true'")?;
        // A `kill` waits until the `run` of the container it names has
        // written its line, or 30 seconds, so a host that kills a command
        // at its limit before the fake has written that line is still seen
        // to have run it (finding 118). The host waits for `docker kill`
        // before it kills the client's group.
        let docker = format!(
            "if [ \"$1\" = kill ]; then\n\
             n=0\n\
             until grep -qF \"[--name][$2]\" '{log}' 2>/dev/null || [ $n -ge 600 ]; do sleep 0.05; n=$((n+1)); done\n\
             fi\n\
             line=\n\
             e=\n\
             for a in \"$@\"; do\n\
             line=\"$line[$a]\"\n\
             [ -n \"$e\" ] && printf '%s=%s\\n' \"$a\" \"$(printenv \"$a\")\" >>'{seen}'\n\
             if [ \"$a\" = -e ]; then e=1; else e=; fi\n\
             done\n\
             printf '%s\\n' \"$line\" >>'{log}'\n\
             [ \"$1\" = run ] || exit 0\n\
             while [ \"$1\" != --entrypoint ]; do shift; done\n\
             shift 3\n\
             cd '{folder}' && exec \"$@\"",
            log = weave.log().display(),
            seen = weave.seen().display(),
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

    /// The file the fake `docker` writes each variable it is handed to,
    /// `NAME=value`, the value as its own environment holds it.
    fn seen(&self) -> PathBuf {
        self.0.join("seen.log")
    }

    /// Each variable the fake `docker` was handed, `NAME=value`.
    fn handed(&self) -> Vec<String> {
        std::fs::read_to_string(self.seen())
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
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
        self.start_with(more, path, &[]).await
    }

    /// [`Weave::start`], with `variables` set in the binary's environment
    /// and [`UNSET`] not set there.
    async fn start_with(
        &self,
        more: &Value,
        path: &str,
        variables: &[(&str, &str)],
    ) -> Result<(Child, String), Failure> {
        let mut process = self
            .command(more, path, variables)?
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let stdout = process.stdout.take().ok_or("the process has no stdout")?;
        let mut lines = BufReader::new(stdout).lines();
        let base = loop {
            let line = lines.next_line().await?.ok_or("the stol never listened")?;
            if let Some((_, url)) = line.split_once(" listening on ") {
                break url.to_string();
            }
        };
        Ok((process, base))
    }

    /// The binary, told to start on a threading of this weave with `more`
    /// keys, `path` as its `PATH`, `variables` set and [`UNSET`] not.
    fn command(
        &self,
        more: &Value,
        path: &str,
        variables: &[(&str, &str)],
    ) -> Result<Command, Failure> {
        let mut threading = json!({ "weave": self.0.join("weave.json"), "port": 0 });
        if let (Some(threading), Some(more)) = (threading.as_object_mut(), more.as_object()) {
            threading.extend(more.clone());
        }
        let file = self.0.join("threading.json");
        std::fs::write(&file, threading.to_string())?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_stol"));
        command
            .arg("--host")
            .arg(&file)
            .env("PATH", path)
            .env_remove(UNSET)
            .envs(variables.iter().copied());
        Ok(command)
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

/// Post `records` to the stol at `base`, and wait until it holds `count`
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
        "weavecode": 0.1,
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

/// **`STOL-command`.** Decision 0029, points 1 and 2. With `image`, a
/// line, a leaf's command, a name found in `leaves/` and a list are each
/// run as `docker run --rm -i --name stol-<the host's pid>-<number>
/// --entrypoint "" <image>`, then `sh -c <line>` or the list. A name in
/// `leaves/` is handed as `leaves/<name>`, relative to the image's working
/// directory. The record is on the command's stdin, and moves by its exit
/// status: one that says `"ok":true` passes all four, one that does not
/// fails the first.
#[tokio::test]
async fn stol_command_with_an_image_runs_every_command_in_a_container() -> TestResult {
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
            .strip_prefix(&format!("stol-{pid}-"))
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

/// **`STOL-command`.** Decision 0029. A command still running at its limit
/// has its container killed by its name, `docker kill <name>`, before its
/// `docker` client is: it has failed.
#[tokio::test]
async fn stol_command_in_an_image_past_its_limit_has_its_container_killed() -> TestResult {
    let written = json!({
        "weavecode": 0.1,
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
    // The fake's `kill` waits for the `run` it names to write its line, so
    // the two come in this order however busy the machine is.
    let calls = weave.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    let name = calls
        .first()
        .and_then(|call| name_in(call))
        .ok_or_else(|| format!("docker run was not called first: {calls:?}"))?;
    assert_eq!(calls.get(1), Some(&format!("[kill][{name}]")), "{calls:?}");
    drop(process);
    Ok(())
}

/// **`STOL-command`.** Decision 0029. With `image`, a `docker` that cannot
/// be found is a command that failed: the record takes the failed way.
#[tokio::test]
async fn stol_command_in_an_image_with_no_docker_fails() -> TestResult {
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

/// **`STOL-command`.** Without `image`, `docker` is never called: each
/// command runs on the machine, as it did before decision 0029.
#[tokio::test]
async fn stol_command_without_an_image_never_calls_docker() -> TestResult {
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

/// A variable no test sets: the binary is started without it.
const UNSET: &str = "STOL_IMAGE_TEST_UNSET";

/// A weave of one command, a line that passes, `exit 0`,, then `done`.
fn one_line() -> Value {
    json!({
        "weavecode": 0.1,
        "start": "line",
        "state": {
            "line": { "run": "exit 0", "move": [{ "completed": "done" }, { "failed": "no" }] },
            "done": {}, "no": {}
        }
    })
}

/// Run [`one_line`]'s record with `more` keys and `variables` set: the
/// one call of the fake `docker`, past the container's name.
async fn one_call(
    test: &str,
    more: &Value,
    variables: &[(&str, &str)],
) -> Result<(String, Weave), Failure> {
    let weave = Weave::new(test, &one_line())?;
    let (process, base) = weave.start_with(more, &weave.path(), variables).await?;
    let states = settled(&base, &[json!({})], 1, &["line"]).await?;
    assert_eq!(states, ["done"]);
    drop(process);
    let calls = weave.calls();
    let [call] = calls.as_slice() else {
        return Err(format!("not one call: {calls:?}").into());
    };
    let name = name_in(call).ok_or("not a docker run")?;
    let after = format!("[run][--rm][-i][--name][{name}]");
    let rest = call.strip_prefix(&after).ok_or("no name")?.to_string();
    Ok((rest, weave))
}

/// **`STOL-command`.** Decision 0031, point 4. With `image` and
/// `variables`, a name set in the host's environment is passed to
/// `docker run` as `-e NAME`, before the image: the fake `docker` finds
/// the value in its own environment, and no argument holds the value.
#[tokio::test]
async fn decision_0031_point_4_a_set_variable_is_handed_by_name_only() -> TestResult {
    let value = "a-value-that-is-never-an-argument";
    let more = json!({ "image": IMAGE, "variables": ["STOL_IMAGE_TEST_URL"] });
    let (rest, weave) = one_call("set", &more, &[("STOL_IMAGE_TEST_URL", value)]).await?;

    assert_eq!(
        rest,
        format!("[-e][STOL_IMAGE_TEST_URL][--entrypoint][][{IMAGE}][sh][-c][exit 0]")
    );
    assert!(!weave.calls().concat().contains(value));
    assert_eq!(weave.handed(), [format!("STOL_IMAGE_TEST_URL={value}")]);
    Ok(())
}

/// **`STOL-command`.** Decision 0031, point 4. A name the threading
/// names that is not set in the host's environment is not passed; one
/// that is set beside it still is.
#[tokio::test]
async fn decision_0031_point_4_a_variable_not_set_is_not_passed() -> TestResult {
    let more = json!({ "image": IMAGE, "variables": [UNSET, "STOL_IMAGE_TEST_KEY"] });
    let (rest, weave) = one_call("unset", &more, &[("STOL_IMAGE_TEST_KEY", "k")]).await?;

    assert_eq!(
        rest,
        format!("[-e][STOL_IMAGE_TEST_KEY][--entrypoint][][{IMAGE}][sh][-c][exit 0]")
    );
    assert_eq!(weave.handed(), ["STOL_IMAGE_TEST_KEY=k"]);
    Ok(())
}

/// **`STOL-command`.** Decision 0031, point 4. With no `variables`, the
/// arguments of `docker run` are what they were before it: no `-e`, even
/// with a variable set in the host's environment.
#[tokio::test]
async fn decision_0031_point_4_no_variables_passes_none() -> TestResult {
    let more = json!({ "image": IMAGE });
    let (rest, weave) = one_call("novars", &more, &[("STOL_IMAGE_TEST_URL", "u")]).await?;

    assert_eq!(rest, format!("[--entrypoint][][{IMAGE}][sh][-c][exit 0]"));
    assert_eq!(weave.handed(), Vec::<String>::new());
    Ok(())
}

/// **`STOL-command`.** Decision 0031, point 4. A name that is not a
/// variable's name, a letter or `_` and then letters, digits and `_`,
/// refuses the start, and the error says which.
#[tokio::test]
async fn decision_0031_point_4_a_name_that_is_not_a_variables_refuses_the_start() -> TestResult {
    let weave = Weave::new("badname", &one_line())?;
    for name in ["1URL", "CLICKHOUSE-URL", "A=b", ""] {
        let more = json!({ "image": IMAGE, "variables": ["GOOD", name] });
        let output = weave
            .command(&more, &weave.path(), &[])?
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output()
            .await?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name}: {stderr}");
        assert!(
            stderr.contains(&format!("{name:?} is not a variable's name")),
            "{name}: {stderr}"
        );
    }
    assert_eq!(weave.calls(), Vec::<String>::new());
    Ok(())
}
