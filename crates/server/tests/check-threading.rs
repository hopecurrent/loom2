//! `stol check --host <threading>`, run as a process (decision 0026, point
//! 2; plan item 24.3).
//!
//! Given a threading, `check` checks the weave the threading names, and
//! also each command the host's start would refuse it for (`STOL-command`,
//! item 23.8): the state, the command and the path looked at, each said at
//! that state's command key in the weave. A threading that does not parse,
//! has a key it does not know, or names no weave is a fault of the
//! threading, said in its own file.

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn Error>>;

/// A weave whose `queued` takes `work`, whose `checking` runs `check`, and
/// whose `asking` queries the list `["./bin/ask", "--now"]`.
const WEAVE: &str = r#"{
  "weavecode": 0.1,
  "start": "queued",
  "state": {
    "queued": {
      "take": "work",
      "move": [{ "completed": "checking" }, { "failed": "done" }]
    },
    "checking": {
      "run": "check",
      "move": [{ "completed": "asking" }, { "failed": "done" }]
    },
    "asking": {
      "query": ["./bin/ask", "--now"],
      "move": [{ "completed": "done" }, { "failed": "done" }]
    },
    "done": {}
  }
}
"#;

/// A folder in the temporary directory, removed when dropped. `check` is
/// run in it, so the paths it says are short.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "stol-check-threading-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    /// Write `text` at `file` in the folder, making the folders it is in.
    fn write(&self, file: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, text)?;
        Ok(path)
    }

    /// Write a script at `file` that can be run.
    fn script(&self, file: &str) -> std::io::Result<()> {
        let path = self.write(file, "#!/bin/sh\ncat\n")?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
    }

    /// `stol <args>`, run in this folder.
    fn stol(&self, args: &[&str]) -> std::io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_stol"))
            .args(args)
            .current_dir(&self.0)
            .output()
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Decision 0026, point 2, item 24.3; `STOL-command`: each command the host
/// would not find is one line, at its state's command key, naming the
/// state, the command and the path looked at, and the status is 1. A name
/// is looked for in `leaves/` beside the weave; a list's first item that
/// is a path is that file.
#[test]
fn check_0026_says_each_command_it_cannot_find_at_its_key() -> TestResult {
    let folder = Folder::new("missing")?;
    folder.write("weaves/weave.json", WEAVE)?;
    folder.write("threading.json", r#"{ "weave": "weaves/weave.json" }"#)?;

    let output = folder.stol(&["check", "--host", "threading.json"])?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        "weaves/weave.json:6:7: state \"queued\": command \"work\": weaves/leaves/work: there is no such file\n\
         weaves/weave.json:10:7: state \"checking\": command \"check\": weaves/leaves/check: there is no such file\n\
         weaves/weave.json:14:7: state \"asking\": command \"./bin/ask\": ./bin/ask: there is no such file\n"
    );
    assert_eq!(text(&output.stderr), "");
    Ok(())
}

/// Decision 0026, point 2, item 25.5a; `STOL-host`: run from another
/// folder, `check --host` finds the weave beside the threading, as the
/// host does, and says its faults in the weave found there.
#[test]
fn check_0026_finds_the_weave_beside_the_threading_from_another_folder() -> TestResult {
    let folder = Folder::new("beside")?;
    folder.write("wdl/weave.json", WEAVE)?;
    folder.write("wdl/threading.json", r#"{ "weave": "weave.json" }"#)?;

    let output = folder.stol(&["check", "--host", "wdl/threading.json"])?;

    assert_eq!(
        text(&output.stdout),
        "wdl/weave.json:6:7: state \"queued\": command \"work\": wdl/leaves/work: there is no such file\n\
         wdl/weave.json:10:7: state \"checking\": command \"check\": wdl/leaves/check: there is no such file\n\
         wdl/weave.json:14:7: state \"asking\": command \"./bin/ask\": ./bin/ask: there is no such file\n"
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stderr), "");
    Ok(())
}

/// Decision 0026, point 2, item 24.3; `STOL-command`: a command found and
/// able to run is not said, nor is a line the threading gives, which the
/// host runs with `sh -c`. A file that is not executable, or a folder
/// where a file is looked for, is said with why.
#[test]
fn check_0026_says_why_a_command_found_cannot_run() -> TestResult {
    let folder = Folder::new("found")?;
    folder.write("weaves/weave.json", WEAVE)?;
    folder.write("weaves/leaves/work", "#!/bin/sh\ncat\n")?;
    std::fs::create_dir_all(folder.path().join("bin/ask"))?;
    folder.write(
        "threading.json",
        r#"{ "weave": "weaves/weave.json", "leaves": { "check": { "command": "nowhere --at-all" } } }"#,
    )?;

    let output = folder.stol(&["check", "--host", "threading.json"])?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        "weaves/weave.json:6:7: state \"queued\": command \"work\": weaves/leaves/work: it cannot be run: it is not executable\n\
         weaves/weave.json:14:7: state \"asking\": command \"./bin/ask\": ./bin/ask: it is not a file\n"
    );

    folder.script("weaves/leaves/work")?;
    std::fs::remove_dir(folder.path().join("bin/ask"))?;
    folder.script("bin/ask")?;
    let output = folder.stol(&["check", "--host", "threading.json"])?;

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), "");
    Ok(())
}

/// Decision 0026, point 2: "one checker, not two". What `check` says of a
/// command is what the host's start refuses with, word for word.
#[test]
fn check_0026_says_what_the_host_refuses_to_start_with() -> TestResult {
    let folder = Folder::new("same")?;
    folder.write("weaves/weave.json", WEAVE)?;
    folder.script("weaves/leaves/work")?;
    folder.script("bin/ask")?;
    folder.write(
        "threading.json",
        r#"{ "weave": "weaves/weave.json", "port": 0 }"#,
    )?;

    let checked = folder.stol(&["check", "--host", "threading.json"])?;
    let started = folder.stol(&["--host", "threading.json"])?;

    let said = "state \"checking\": command \"check\": weaves/leaves/check: there is no such file";
    assert_eq!(
        text(&checked.stdout),
        format!("weaves/weave.json:10:7: {said}\n")
    );
    assert_ne!(started.status.code(), Some(0));
    let refused = text(&started.stderr);
    assert!(refused.contains(said), "{refused}");
    Ok(())
}

/// Decision 0026, point 2, item 24.3: the weave the threading names is
/// checked as `check <weave>` checks it, and its faults are said of it.
#[test]
fn check_0026_checks_the_weave_the_threading_names() -> TestResult {
    let folder = Folder::new("weave")?;
    folder.write(
        "weave.json",
        r#"{ "weavecode": 0.1, "start": "nowhere", "state": { "done": {} } }"#,
    )?;
    folder.write("threading.json", r#"{ "weave": "weave.json" }"#)?;

    let threaded = folder.stol(&["check", "--host", "threading.json"])?;
    let alone = folder.stol(&["check", "weave.json"])?;

    assert_eq!(threaded.status.code(), Some(1));
    assert!(text(&threaded.stdout).starts_with("weave.json:1:21: "));
    assert_eq!(text(&threaded.stdout), text(&alone.stdout));
    Ok(())
}

/// Decision 0026, point 2, item 24.3: a threading that does not parse, or
/// has a key it does not know, is a fault placed in the threading's own
/// file; so is one that names no weave. Each exits 1.
#[test]
fn check_0026_a_faulty_threading_is_said_in_its_own_file() -> TestResult {
    let folder = Folder::new("threading")?;
    folder.write(
        "unknown.json",
        "{\n  \"weave\": \"d.json\",\n  \"lom\": 1\n}\n",
    )?;
    folder.write("broken.json", "{\n  \"weave\": \"d.json\",\n}\n")?;
    folder.write("none.json", "{}\n")?;

    let unknown = folder.stol(&["check", "--host", "unknown.json"])?;
    let broken = folder.stol(&["check", "--host", "broken.json"])?;
    let none = folder.stol(&["check", "--host", "none.json"])?;

    assert_eq!(unknown.status.code(), Some(1));
    let said = text(&unknown.stdout);
    assert!(
        said.starts_with("unknown.json:3:7: unknown field `lom`"),
        "{said}"
    );
    assert_eq!(broken.status.code(), Some(1));
    assert_eq!(text(&broken.stdout), "broken.json:3:1: trailing comma\n");
    assert_eq!(none.status.code(), Some(1));
    assert_eq!(
        text(&none.stdout),
        "none.json:1:1: the threading names no weave: say which with \"weave\"\n"
    );
    Ok(())
}

/// Decision 0026, point 2, item 24.3: a threading, or the weave it names,
/// that cannot be read was not checked: exit 2, the reason on stderr, as
/// for a weave.
#[test]
fn check_0026_a_threading_or_weave_that_cannot_be_read_exits_2() -> TestResult {
    let folder = Folder::new("unread")?;
    folder.write("threading.json", r#"{ "weave": "no/such.json" }"#)?;

    let no_threading = folder.stol(&["check", "--host", "nothing.json"])?;
    let no_weave = folder.stol(&["check", "--host", "threading.json"])?;

    assert_eq!(no_threading.status.code(), Some(2));
    assert_eq!(text(&no_threading.stdout), "");
    assert!(text(&no_threading.stderr).starts_with("stol: nothing.json: "));
    assert_eq!(no_weave.status.code(), Some(2));
    assert_eq!(text(&no_weave.stdout), "");
    assert!(text(&no_weave.stderr).starts_with("stol: no/such.json: "));
    Ok(())
}

/// Decision 0026, point 2, item 24.3: a weave and a threading together are
/// refused: the threading names the weave.
#[test]
fn check_0026_a_weave_and_a_threading_together_are_refused() -> TestResult {
    let folder = Folder::new("both")?;

    let output = folder.stol(&["check", "weave.json", "--host", "threading.json"])?;

    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("cannot be used with"));
    Ok(())
}

/// Decision 0026, point 2, item 24.3: with `--json` a command it cannot
/// find is a fault like the others, code `missing-command`, in one object
/// that names the threading and the weave. A threading's own fault names
/// no weave; one that cannot be read is `error`.
#[test]
fn check_0026_json_says_a_missing_command_as_a_fault() -> TestResult {
    let folder = Folder::new("json")?;
    folder.write("weaves/weave.json", WEAVE)?;
    folder.script("weaves/leaves/work")?;
    folder.script("bin/ask")?;
    folder.write("threading.json", r#"{ "weave": "weaves/weave.json" }"#)?;
    folder.write("none.json", "{}")?;

    let missing = folder.stol(&["check", "--json", "--host", "threading.json"])?;
    let none = folder.stol(&["check", "--json", "--host", "none.json"])?;
    let unread = folder.stol(&["check", "--json", "--host", "nothing.json"])?;

    assert_eq!(missing.status.code(), Some(1));
    let said: serde_json::Value = serde_json::from_slice(&missing.stdout)?;
    assert_eq!(
        said,
        serde_json::json!({
            "threading": "threading.json",
            "weave": "weaves/weave.json",
            "faults": [{
                "line": 10,
                "column": 7,
                "path": "/state/checking/run",
                "code": "missing-command",
                "message": "state \"checking\": command \"check\": weaves/leaves/check: there is no such file"
            }],
            "warnings": []
        })
    );
    assert_eq!(none.status.code(), Some(1));
    let said: serde_json::Value = serde_json::from_slice(&none.stdout)?;
    assert_eq!(said["threading"], "none.json");
    assert!(said.get("weave").is_none(), "{said}");
    assert_eq!(said["faults"][0]["code"], "no-weave");
    assert_eq!(unread.status.code(), Some(2));
    let said: serde_json::Value = serde_json::from_slice(&unread.stdout)?;
    assert!(
        said["error"]
            .as_str()
            .is_some_and(|error| error.starts_with("nothing.json: ")),
        "{said}"
    );
    Ok(())
}

/// **`STOL-worker-requests`** (decision 0045). A threading with a
/// `wrangler.jsonc` beside it is a Worker's: a weave with a state that runs
/// a command is then a fault, code `worker-runs-no-command`, in the words
/// the Worker refuses it in, every such state named. A weave with no command
/// has none; nor has the same weave with no `wrangler.jsonc` beside its
/// threading.
#[test]
fn stol_worker_requests_check_says_a_workers_weave_has_commands() -> TestResult {
    let folder = Folder::new("worker")?;
    folder.write("weaves/weave.json", WEAVE)?;
    folder.script("weaves/leaves/work")?;
    folder.script("weaves/leaves/check")?;
    folder.script("bin/ask")?;
    folder.write("threading.json", r#"{ "weave": "weaves/weave.json" }"#)?;
    let laptop = folder.stol(&["check", "--json", "--host", "threading.json"])?;
    assert_eq!(laptop.status.code(), Some(0), "{}", text(&laptop.stdout));

    folder.write("wrangler.jsonc", "{}")?;
    let worker = folder.stol(&["check", "--json", "--host", "threading.json"])?;
    assert_eq!(worker.status.code(), Some(1));
    let said: serde_json::Value = serde_json::from_slice(&worker.stdout)?;
    assert_eq!(
        said["faults"],
        serde_json::json!([{
            "line": 1,
            "column": 1,
            "path": "",
            "code": "worker-runs-no-command",
            "message": "a Worker makes requests and runs no command, and these calls of the weave are \
                commands: asking: query \"./bin/ask\", checking: run \"check\", queued: take \"work\". \
                Deploy this weave to a place that runs commands: a container or a laptop"
        }])
    );

    folder.write(
        "weaves/weave.json",
        r#"{ "weavecode": 0.1, "start": "inbox", "state": { "inbox": { "move": [{ "after": "1s", "go": "done" }] }, "done": {} } }"#,
    )?;
    let requests = folder.stol(&["check", "--host", "threading.json"])?;
    assert_eq!(
        requests.status.code(),
        Some(0),
        "{}",
        text(&requests.stdout)
    );
    Ok(())
}

/// The weave decision 0046, point 5, writes, its command a script in
/// `leaves/`.
const ASKING: &str = r#"{
  "weavecode": 0.1,
  "says": { "answered": ["model"], "refused": ["reason"] },
  "start": "asking",
  "state": {
    "asking": {
      "take": "ask",
      "move": [
        { "completed": "done", "say": "answered" },
        { "failed": "broken", "say": "refused" }
      ]
    },
    "done": {}, "broken": {}
  }
}
"#;

/// **`STOL-hears`.** Decision 0046, point 12. A name an adapter hears that
/// no way out of the weave says is a fault of the threading, placed at the
/// name in its own file, and the status is 1; a name a way out says that no
/// adapter hears is a warning at that way out's `say`, and stops nothing.
/// With `--json`, the threading's faults are `threading_faults`.
#[test]
fn check_0046_says_what_is_heard_and_never_said_and_what_is_said_and_never_heard() -> TestResult {
    let folder = Folder::new("hears")?;
    folder.write("weave.json", ASKING)?;
    folder.script("leaves/ask")?;
    folder.write(
        "threading.json",
        r#"{ "weave": "weave.json",
  "adapters": [
    { "url": "https://a.test", "hears": ["trace", "answerd"] }
  ] }"#,
    )?;

    let output = folder.stol(&["check", "--host", "threading.json"])?;

    assert_eq!(
        text(&output.stdout),
        "threading.json:3:51: the adapter hears \"answerd\", which no way out of the weave says, so it would never be told it: hear \"trace\", one of the six types, or a name a way out says; the stol would not start\n\
         weave.json:9:32: warning: \"answered\" is said here and no adapter of the threading hears it: an adapter hears it with \"hears\": [\"answered\"]\n\
         weave.json:10:31: warning: \"refused\" is said here and no adapter of the threading hears it: an adapter hears it with \"hears\": [\"refused\"]\n"
    );
    assert_eq!(output.status.code(), Some(1));

    let output = folder.stol(&["check", "--json", "--host", "threading.json"])?;
    let said: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(said["faults"], serde_json::json!([]));
    assert_eq!(said["threading_faults"][0]["code"], "never-said");
    assert_eq!(said["threading_faults"][0]["path"], "/adapters/0/hears/1");
    assert_eq!(said["warnings"][0]["code"], "unheard-say");
    assert_eq!(said["warnings"][0]["path"], "/state/asking/move/0/say");
    assert_eq!(output.status.code(), Some(1));

    folder.write(
        "threading.json",
        r#"{ "weave": "weave.json",
  "adapters": [
    { "url": "https://a.test", "hears": ["answered", "refused", "stol.record.gone"] }
  ] }"#,
    )?;
    let output = folder.stol(&["check", "--host", "threading.json"])?;
    assert_eq!(text(&output.stdout), "");
    assert_eq!(output.status.code(), Some(0));
    Ok(())
}

/// **`STOL-hears`.** Decision 0046, point 6. An adapter that hears nothing,
/// or still writes `events`, is a fault of the threading, said in its own
/// file in the words the host would not start with.
#[test]
fn check_0046_an_adapter_that_hears_nothing_is_a_fault_of_the_threading() -> TestResult {
    let folder = Folder::new("hears-nothing")?;
    folder.write("weave.json", ASKING)?;
    for (adapter, words) in [
        (
            r#"{ "url": "https://a.test" }"#,
            "an adapter says what it hears, and is told only that",
        ),
        (
            r#"{ "url": "https://a.test", "events": ["stol.record.moved"] }"#,
            "\"events\" is not read: an adapter says what it hears",
        ),
    ] {
        folder.write(
            "threading.json",
            &format!(r#"{{ "weave": "weave.json", "adapters": [{adapter}] }}"#),
        )?;
        let output = folder.stol(&["check", "--host", "threading.json"])?;
        let printed = text(&output.stdout);
        assert!(printed.starts_with("threading.json:1:"), "{printed}");
        assert!(printed.contains(words), "{printed}");
        assert_eq!(output.status.code(), Some(1));
    }
    Ok(())
}
