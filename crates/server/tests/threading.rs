//! The threading: what a host is told, as one JSON document.
//!
//! **`STOL-host`.** Which weave, the port, the address to listen on, the data file,
//! and the leaf for each name a state's command line may be are all said in one place, as data. The document is read,
//! laid over another, and settled; one test starts the binary, to see where
//! `--weave` is read from.

use std::error::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use stol_server::command::{DEFAULT_LIMIT, Leaf};
use stol_server::threading::{self, DEFAULT_LISTEN, DEFAULT_PORT, Host, Threading, WrittenLeaf};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A document that says everything a document can.
const WHOLE: &str = r#"{
  "weave": "../../examples/weaves/dev.stol.json",
  "port": 3002,
  "listen": "127.0.0.1",
  "data": "runner.journal",
  "image": "stol-dev:local",
  "leaves": {
    "work": { "command": "scripts/work", "limit": "10m" },
    "tell": { "command": "mail -s done" }
  }
}"#;

/// **`STOL-host`.** A document that says everything
/// settles into exactly that: the weave, the port, the data file,
/// the image its commands run in (decision 0029), and each leaf with its command and its limit. A leaf
/// that writes no limit has the default one, thirty minutes.
#[test]
fn stol_threading_says_everything_a_host_is_told() -> TestResult {
    let host = threading::settle(Threading::from_json(WHOLE)?)?;

    assert_eq!(host.weave, "../../examples/weaves/dev.stol.json");
    assert_eq!(host.port, 3002);
    assert_eq!(host.listen, "127.0.0.1");
    assert_eq!(host.data, Some(PathBuf::from("runner.journal")));
    assert_eq!(host.image.as_deref(), Some("stol-dev:local"));
    let work = Leaf::command("scripts/work").limited(Duration::from_secs(600));
    assert_eq!(host.leaves.of("work"), Some(&work));
    assert_eq!(host.leaves.of("tell"), Some(&Leaf::command("mail -s done")));
    assert_eq!(
        host.leaves.of("tell").map(|leaf| leaf.limit),
        Some(DEFAULT_LIMIT)
    );
    assert_eq!(DEFAULT_LIMIT, Duration::from_secs(30 * 60));
    assert_eq!(host.leaves.names().count(), 2);
    Ok(())
}

/// **`STOL-host`.** What a document leaves out is filled in when it is
/// settled: port 3000, records in memory, no leaf. A document that names
/// no weave is refused, and the error says how to name one.
#[test]
fn stol_threading_fills_in_what_is_left_out() -> TestResult {
    let host = threading::settle(Threading::from_json(
        r#"{ "weave": "../../examples/weaves/dev.stol.json" }"#,
    )?)?;

    assert_eq!(
        host,
        Host {
            weave: "../../examples/weaves/dev.stol.json".to_string(),
            name: None,
            port: DEFAULT_PORT,
            listen: DEFAULT_LISTEN.to_string(),
            data: None,
            leaves: std::iter::empty().collect(),
            folder: Some(PathBuf::new()),
            token: None,
            adapters: Vec::new(),
            log_keep: 8 * 1024,
            image: None,
            variables: Vec::new(),
        }
    );
    assert_eq!(DEFAULT_PORT, 3000);

    let error = threading::settle(Threading::from_json("{}")?)
        .err()
        .unwrap_or_default();
    assert!(error.contains("no weave selected"), "{error}");
    assert!(error.contains("--weave"), "{error}");
    Ok(())
}

/// **`STOL-host`.** One document laid over another stands where it says
/// something, and gives way where it does not. That is how a flag given
/// beside a threading overrides it. The leaves are said name by name, and a leaf
/// that names only a command keeps the limit that the document under it
/// gave that name.
#[test]
fn stol_threading_laid_over_another_stands_where_it_speaks() -> TestResult {
    let file = Threading::from_json(WHOLE)?;
    let said = |command: &str, limit: Option<Duration>| WrittenLeaf {
        command: Some(command.to_string()),
        limit,
    };

    assert_eq!(Threading::default().over(file.clone()), file);
    assert_eq!(file.clone().over(Threading::default()), file);

    let flags = Threading {
        weave: Some("../../examples/weaves/dev.stol.json".to_string()),
        port: Some(0),
        listen: Some("0.0.0.0".to_string()),
        data: Some(PathBuf::from("other.journal")),
        leaves: [
            ("work".to_string(), said("cat", None)),
            (
                "ask".to_string(),
                said("true", Some(Duration::from_secs(1))),
            ),
        ]
        .into(),
        token: None,
        adapters: Vec::new(),
        log_keep: None,
        image: Some("other:local".to_string()),
        variables: Vec::new(),
        old_loom: None,
        old_draft: None,
        schema: None,
        folder: None,
    };
    let both = flags.over(file.clone());

    assert_eq!(
        both.weave.as_deref(),
        Some("../../examples/weaves/dev.stol.json")
    );
    assert_eq!(both.port, Some(0));
    assert_eq!(both.listen.as_deref(), Some("0.0.0.0"));
    assert_eq!(both.data, Some(PathBuf::from("other.journal")));
    assert_eq!(both.image.as_deref(), Some("other:local"));
    assert_eq!(
        both.leaves,
        [
            (
                "work".to_string(),
                said("cat", Some(Duration::from_secs(600)))
            ),
            ("tell".to_string(), said("mail -s done", None)),
            (
                "ask".to_string(),
                said("true", Some(Duration::from_secs(1)))
            ),
        ]
        .into()
    );

    // One flag alone changes one thing.
    let port_only = Threading {
        port: Some(4002),
        ..Threading::default()
    };
    let host = threading::settle(port_only.over(file.clone()))?;
    assert_eq!(host.port, 4002);
    assert_eq!(host.image.as_deref(), Some("stol-dev:local"));
    assert_eq!(host.weave, "../../examples/weaves/dev.stol.json");
    Ok(())
}

/// **`STOL-host`.** A threading is read from a file, and what is wrong
/// with one names the file. A leaf that writes `results`, which are gone,
/// is a key it does not know, and the error lists the keys a leaf has.
#[test]
fn stol_threading_is_read_from_a_file() -> TestResult {
    let path =
        std::env::temp_dir().join(format!("stol-threading-file-{}.json", std::process::id()));
    std::fs::write(&path, WHOLE)?;
    let read = threading::read(&path);
    std::fs::write(&path, r#"{ "lom": "dev" }"#)?;
    let misspelt = threading::read(&path);
    let results =
        r#"{ "leaves": { "work": { "command": "w", "results": { "worked": "done" } } } }"#;
    std::fs::write(&path, results)?;
    let results = threading::read(&path);
    std::fs::remove_file(&path)?;
    let absent = threading::read(&path);

    let mut written = Threading::from_json(WHOLE)?;
    written.folder = Some(std::env::temp_dir());
    // The relative `weave` is found beside the file (`STOL-host`).
    written.weave = Some(
        std::env::temp_dir()
            .join("../../examples/weaves/dev.stol.json")
            .display()
            .to_string(),
    );
    assert_eq!(read?, written);
    for (error, says) in [
        (misspelt, "unknown field `lom`"),
        (
            results,
            "unknown field `results`, expected `command` or `limit`",
        ),
        (absent, "threading"),
    ] {
        let error = error
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{error}");
        assert!(error.contains("stol-threading-file-"), "{error}");
    }
    Ok(())
}

/// The checked-in threading for `name`.
fn example(name: &str) -> std::io::Result<Threading> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(format!("{name}.json"));
    threading::read(&path)
}

/// **`STOL-host`.** The threading checked in under `examples/` is the
/// one stol the README runs, `dev`, on port 3000, with its records kept in
/// `dev.journal`. It binds the two commands its weave names to the
/// scripts that do them, the work for ten minutes at most.
///
/// **`STOL-entry`.** A posted `work-item` is placed at the start. It names
/// its weave by the path of its file from its own folder, and the
/// weave is found there wherever the host starts. It starts its stol;
/// here from this crate's directory, on a port the system picks, with its
/// records kept in memory.
#[tokio::test]
async fn stol_host_checked_in_document_starts_the_dev_stol() -> TestResult {
    let ten_minutes = Duration::from_secs(600);
    let host = threading::settle(example("dev")?)?;
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    assert_eq!(
        host.weave,
        examples.join("weaves/dev.stol.json").display().to_string()
    );
    assert_eq!(host.port, 3000);
    assert_eq!(host.data, Some(PathBuf::from("dev.journal")));
    assert_eq!(
        host.leaves.of("work"),
        Some(&Leaf::command("scripts/work").limited(ten_minutes))
    );
    assert_eq!(
        host.leaves.of("check"),
        Some(&Leaf::command("scripts/check").limited(ten_minutes))
    );

    let here = Host {
        port: 0,
        data: None,
        ..host
    };
    let stol = here.start().await?;
    assert_eq!(stol.manifest().name, "dev");
    stol.shutdown().await;
    Ok(())
}

/// **`STOL-host`.** A running stol says the address its listener is bound
/// to: a host started on `127.0.0.1` is bound to loopback.
#[tokio::test]
async fn stol_host_started_on_loopback_is_bound_to_loopback() -> TestResult {
    let host = threading::settle(Threading::from_json(
        r#"{ "weave": "../../examples/weaves/dev.stol.json", "port": 0,
             "leaves": { "work": { "command": "cat" }, "check": { "command": "cat" } } }"#,
    )?)?;
    let stol = host.start().await?;
    assert!(stol.bound().ip().is_loopback(), "{}", stol.bound());
    assert_ne!(stol.bound().port(), 0);
    stol.shutdown().await;
    Ok(())
}

/// **`STOL-host`.** A host listens on loopback unless it is told: a
/// document with no `listen` settles to `127.0.0.1`, and one that says
/// `"listen": "0.0.0.0"` starts a stol bound to every interface.
#[tokio::test]
async fn stol_host_listens_on_loopback_unless_told() -> TestResult {
    let untold = threading::settle(Threading::from_json(
        r#"{ "weave": "../../examples/weaves/dev.stol.json" }"#,
    )?)?;
    assert_eq!(untold.listen, "127.0.0.1");
    assert_eq!(DEFAULT_LISTEN, "127.0.0.1");

    let told = threading::settle(Threading::from_json(
        r#"{ "weave": "../../examples/weaves/dev.stol.json", "port": 0, "listen": "0.0.0.0",
             "leaves": { "work": { "command": "cat" }, "check": { "command": "cat" } } }"#,
    )?)?;
    assert_eq!(told.listen, "0.0.0.0");
    let stol = told.start().await?;
    assert!(stol.bound().ip().is_unspecified(), "{}", stol.bound());
    stol.shutdown().await;
    Ok(())
}

/// **`STOL-host`.** No host knows a weave by name: `"weave": "dev"` is
/// the path of a file, and with no file there the host does not start. The
/// error names the file it could not read.
#[tokio::test]
async fn stol_host_weave_is_always_a_file() -> TestResult {
    let host = threading::settle(Threading::from_json(r#"{ "weave": "dev", "port": 0 }"#)?)?;
    let error = host
        .start()
        .await
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.starts_with("weave dev: "), "{error}");
    Ok(())
}

/// Every key a threading is read with, in the order the error lists them.
/// A key added to the threading is added here.
const KEYS: &str = "`weave`, `port`, `listen`, `data`, `leaves`, `token`, `adapters`, `log_keep`, `image`, `variables`, `loom`, `draft`, `$schema`";

/// **`STOL-host`** (decision 0025, item 23.9). The laptop host reads a
/// threading with a word it does not have as an error, and starts
/// nothing: the error names the file, the word, and every key that is
/// read.
#[test]
fn stol_host_threading_with_an_unknown_word_is_refused() -> TestResult {
    let path = std::env::temp_dir().join(format!("stol-threading-{}.json", std::process::id()));
    let threading = r#"{ "weave": "../../examples/weaves/dev.stol.json", "log_kept": "8kb" }"#;
    std::fs::write(&path, threading)?;
    let read = threading::read(&path);
    std::fs::remove_file(&path)?;

    let error = read
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    let named = format!("threading {}: ", path.display());
    let says = format!("unknown field `log_kept`, expected one of {KEYS} at line 1");
    assert!(error.starts_with(&named), "{error}");
    assert!(error.contains(&says), "{error}");
    Ok(())
}

/// **`STOL-host`** (decision 0025, point 13; item 23.16). A threading
/// names its weave with `weave`. The key `loom`, which named it before, is
/// a read error that says so, at its line and column, and the host starts
/// nothing; `weave` with the same path is read.
#[test]
fn stol_host_threading_that_says_loom_is_told_to_say_weave() -> TestResult {
    let path = std::env::temp_dir().join(format!("stol-old-key-{}.json", std::process::id()));
    std::fs::write(&path, "{\n  \"loom\": \"beside.json\",\n  \"port\": 0\n}\n")?;
    let read = threading::read(&path);
    std::fs::remove_file(&path)?;

    let error = read
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    let says = "`loom` is not read: a threading names its weave with `weave`, as in \"weave\": \"beside.json\" at line 2";
    assert!(error.contains(says), "{error}");

    let not_a_path = Threading::from_json(r#"{ "loom": 3 }"#)
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(
        not_a_path.contains("with `weave`, as in \"weave\": \"<weave>.json\""),
        "{not_a_path}"
    );

    let weave = Threading::from_json(r#"{ "weave": "beside.json" }"#)?;
    assert_eq!(weave.weave.as_deref(), Some("beside.json"));
    Ok(())
}

/// **`STOL-host`** (decision 0030; item 23.23a). The key `draft`, which
/// named the weave from item 23.16 to 23.23, is a read error that says to
/// write `weave`, at its line and column, and the host starts nothing.
#[test]
fn stol_host_threading_that_says_draft_is_told_to_say_weave() -> TestResult {
    let path = std::env::temp_dir().join(format!("stol-old-weave-{}.json", std::process::id()));
    std::fs::write(
        &path,
        "{\n  \"draft\": \"beside.json\",\n  \"port\": 0\n}\n",
    )?;
    let read = threading::read(&path);
    std::fs::remove_file(&path)?;

    let error = read
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    let says = "`draft` is not read: a threading names its weave with `weave`, as in \"weave\": \"beside.json\" at line 2";
    assert!(error.contains(says), "{error}");

    assert!(Threading::from_json(r#"{ "draft": "beside.json" }"#).is_err());
    Ok(())
}

/// A folder of its own in the temporary directory, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> std::io::Result<Self> {
        let path =
            std::env::temp_dir().join(format!("stol-threading-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    /// The file `name` in this folder, holding `text`.
    fn holding(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A weave that runs no command, so it starts with no leaf.
const WEAVE: &str = r#"{
  "weavecode": 0.1,
  "start": "new",
  "state": { "new": { "move": [{ "go": "seen" }] }, "seen": {} }
}"#;

/// **`STOL-host`** (item 25.5a). A relative `weave` in a threading's file
/// is read from the threading's folder: read and started from another
/// folder, here this crate's, a threading that names its weave beside it
/// starts that weave.
#[tokio::test]
async fn stol_host_threading_finds_its_weave_beside_it_from_another_folder() -> TestResult {
    let folder = Folder::new("beside")?;
    let weave = folder.holding("beside.json", WEAVE)?;
    let threading = folder.holding("threading.json", r#"{ "weave": "beside.json", "port": 0 }"#)?;
    assert_ne!(std::env::current_dir()?, folder.0);

    let host = threading::settle(threading::read(&threading)?)?;
    assert_eq!(host.weave, weave.display().to_string());
    let stol = host.start().await?;
    assert_eq!(stol.manifest().name, "beside");
    stol.shutdown().await;

    // A threading not read from a file keeps its `weave` as written.
    let written = Threading::from_json(r#"{ "weave": "beside.json" }"#)?;
    assert_eq!(written.weave.as_deref(), Some("beside.json"));
    Ok(())
}

/// **`STOL-host`** (item 25.5a). An absolute `weave` in a threading's file
/// is read as written, not from the threading's folder.
#[tokio::test]
async fn stol_host_threading_with_an_absolute_weave_reads_it_as_written() -> TestResult {
    let threadings = Folder::new("absolute-threading")?;
    let weaves = Folder::new("absolute-weave")?;
    let weave = weaves.holding("elsewhere.json", WEAVE)?;
    let threading = threadings.holding(
        "threading.json",
        &serde_json::json!({ "weave": weave, "port": 0 }).to_string(),
    )?;

    let host = threading::settle(threading::read(&threading)?)?;
    assert_eq!(host.weave, weave.display().to_string());
    let stol = host.start().await?;
    assert_eq!(stol.manifest().name, "elsewhere");
    stol.shutdown().await;
    Ok(())
}

/// What the binary run in `folder` with `args` says on stdout before it
/// listens; it is stopped then.
async fn said_before_listening(
    folder: &Path,
    args: &[&OsStr],
) -> Result<Vec<String>, Box<dyn Error + Send + Sync>> {
    let mut process = Command::new(env!("CARGO_BIN_EXE_stol"))
        .current_dir(folder)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = process.stdout.take().ok_or("the process has no stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    let mut said = Vec::new();
    let listening = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(line) = lines.next_line().await? {
            if line.contains(" listening on ") {
                return Ok::<bool, std::io::Error>(true);
            }
            said.push(line);
        }
        Ok(false)
    })
    .await??;
    process.kill().await?;
    if listening {
        Ok(said)
    } else {
        Err(format!("the stol never listened: {said:?}").into())
    }
}

/// **`STOL-host`** (item 25.5a). The binary started in another folder
/// finds the weave beside the threading `--host` names; and `--weave`
/// given beside `--host` is read from the folder the host is started in,
/// as any path typed on a command line is, and stands over the file's.
#[tokio::test]
async fn stol_host_weave_flag_is_read_from_where_the_host_starts() -> TestResult {
    let threadings = Folder::new("flag-threading")?;
    let here = Folder::new("flag-here")?;
    let beside = threadings.holding("beside.json", WEAVE)?;
    let threading =
        threadings.holding("threading.json", r#"{ "weave": "beside.json", "port": 0 }"#)?;
    here.holding("typed.json", WEAVE)?;

    let found = said_before_listening(&here.0, &["--host".as_ref(), threading.as_os_str()]).await?;
    assert!(
        found.contains(&format!("stol: {}", beside.display())),
        "{found:?}"
    );

    let typed = said_before_listening(
        &here.0,
        &[
            "--host".as_ref(),
            threading.as_os_str(),
            "--weave".as_ref(),
            "typed.json".as_ref(),
        ],
    )
    .await?;
    assert!(typed.contains(&"stol: typed.json".to_string()), "{typed:?}");
    Ok(())
}
