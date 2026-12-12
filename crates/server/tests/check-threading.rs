//! `stoe check --host <threading>`, run as a process (decision 0026, point
//! 2; plan item 24.3).
//!
//! Given a threading, `check` checks the weave the threading names, and
//! also each command the host's start would refuse it for (`STOE-command`,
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
            "stoe-check-threading-{}-{name}",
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

    /// `stoe <args>`, run in this folder.
    fn stoe(&self, args: &[&str]) -> std::io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_stoe"))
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

/// Decision 0026, point 2, item 24.3; `STOE-command`: each command the host
/// would not find is one line, at its state's command key, naming the
/// state, the command and the path looked at, and the status is 1. A name
/// is looked for in `leaves/` beside the weave; a list's first item that
/// is a path is that file.
#[test]
fn check_0026_says_each_command_it_cannot_find_at_its_key() -> TestResult {
    let folder = Folder::new("missing")?;
    folder.write("weaves/weave.json", WEAVE)?;
    folder.write("threading.json", r#"{ "weave": "weaves/weave.json" }"#)?;

    let output = folder.stoe(&["check", "--host", "threading.json"])?;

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

/// Decision 0026, point 2, item 25.5a; `STOE-host`: run from another
/// folder, `check --host` finds the weave beside the threading, as the
/// host does, and says its faults in the weave found there.
#[test]
fn check_0026_finds_the_weave_beside_the_threading_from_another_folder() -> TestResult {
    let folder = Folder::new("beside")?;
    folder.write("wdl/weave.json", WEAVE)?;
    folder.write("wdl/threading.json", r#"{ "weave": "weave.json" }"#)?;

    let output = folder.stoe(&["check", "--host", "wdl/threading.json"])?;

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

/// Decision 0026, point 2, item 24.3; `STOE-command`: a command found and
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

    let output = folder.stoe(&["check", "--host", "threading.json"])?;

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        "weaves/weave.json:6:7: state \"queued\": command \"work\": weaves/leaves/work: it cannot be run: it is not executable\n\
         weaves/weave.json:14:7: state \"asking\": command \"./bin/ask\": ./bin/ask: it is not a file\n"
    );

    folder.script("weaves/leaves/work")?;
    std::fs::remove_dir(folder.path().join("bin/ask"))?;
    folder.script("bin/ask")?;
    let output = folder.stoe(&["check", "--host", "threading.json"])?;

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

    let checked = folder.stoe(&["check", "--host", "threading.json"])?;
    let started = folder.stoe(&["--host", "threading.json"])?;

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

    let threaded = folder.stoe(&["check", "--host", "threading.json"])?;
    let alone = folder.stoe(&["check", "weave.json"])?;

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

    let unknown = folder.stoe(&["check", "--host", "unknown.json"])?;
    let broken = folder.stoe(&["check", "--host", "broken.json"])?;
    let none = folder.stoe(&["check", "--host", "none.json"])?;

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

    let no_threading = folder.stoe(&["check", "--host", "nothing.json"])?;
    let no_weave = folder.stoe(&["check", "--host", "threading.json"])?;

    assert_eq!(no_threading.status.code(), Some(2));
    assert_eq!(text(&no_threading.stdout), "");
    assert!(text(&no_threading.stderr).starts_with("stoe: nothing.json: "));
    assert_eq!(no_weave.status.code(), Some(2));
    assert_eq!(text(&no_weave.stdout), "");
    assert!(text(&no_weave.stderr).starts_with("stoe: no/such.json: "));
    Ok(())
}

/// Decision 0026, point 2, item 24.3: a weave and a threading together are
/// refused: the threading names the weave.
#[test]
fn check_0026_a_weave_and_a_threading_together_are_refused() -> TestResult {
    let folder = Folder::new("both")?;

    let output = folder.stoe(&["check", "weave.json", "--host", "threading.json"])?;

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

    let missing = folder.stoe(&["check", "--json", "--host", "threading.json"])?;
    let none = folder.stoe(&["check", "--json", "--host", "none.json"])?;
    let unread = folder.stoe(&["check", "--json", "--host", "nothing.json"])?;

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
