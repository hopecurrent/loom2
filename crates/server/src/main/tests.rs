//! The binary's own tests: they reach its private `Cli` and `run`.

use std::path::Path;

use stoe_host::AsItStands;
use stoe_server::http::{HELD_PATH, RECORDS_PATH};

use super::*;

type Failure = Box<dyn Error + Send + Sync>;

/// The example weaves, by the paths of their files from this crate's
/// directory, where a test runs. No host knows them by name.
const DEV: &str = "../../examples/weaves/dev.sto.json";
const INTAKE: &str = "../../examples/intake/intake.sto.json";
/// The dev weave by an absolute path, for a document written elsewhere.
const DEV_ABSOLUTE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/weaves/dev.sto.json"
);

/// A queued work item, as a sender hands one to the dev example.
fn work_item(id: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "state": "queued",
        "kind": "fix",
        "red_tests": [],
        "allowed_paths": [],
    })
}

/// `cat` for each command the dev example names, `work` and `check`, as
/// `--run` gives them: the dev weave has no leaves folder, and a
/// command that is in none is refused at start.
fn leaves() -> Vec<(String, String)> {
    ["work", "check"]
        .map(|name| (name.to_string(), "cat".to_string()))
        .to_vec()
}

fn cli(weave: Option<&str>) -> Cli {
    Cli {
        tool: None,
        host: None,
        port: Some(0),
        listen: None,
        name: None,
        weave: weave.map(str::to_string),
        data: None,
        run: leaves(),
        weave_alone: None,
        _old_draft: None,
    }
}

/// **`STOE-construct`.** A sto is not built without a weave: with
/// no `--weave` the binary refuses before it starts a sto. The ready
/// shutdown future means a run that did proceed would return here, so
/// `Err` is the flag being absent, not the server failing.
#[test]
fn run_refuses_without_a_sto() {
    assert!(run(cli(None), |_| async {}).is_err());
}

/// **`STOE-construct`.** `run` starts and serves the dev example without a
/// process, given the path of its file. A ready shutdown future lets it return
/// instead of serving forever, so the binary's whole body is reachable
/// from a test.
#[test]
fn run_accepts_the_dev_sto() {
    assert!(run(cli(Some(DEV)), |_| async {}).is_ok());
}

/// **`STOE-construct`.** `--weave` takes the path of a weave's file,
/// so any word parses. A weave given alone is `--weave` too, and
/// the two are not given together; `--loom`, its name before 23.16, is not
/// a flag, and `--draft`, its name before 23.23, is a read error that
/// says to write `--weave` (decision 0030). The flags of the fixed tick are gone: `--table` and
/// `--tick-ms` are not flags, and nothing is polled, so `--poll-ms` is not
/// one either.
#[test]
fn cli_reads_its_flags() {
    assert!(Cli::try_parse_from(["sto", "--weave", "dev"]).is_ok());
    assert!(Cli::try_parse_from(["sto", "--weave", "weaves/club.json"]).is_ok());
    let alone = Cli::try_parse_from(["sto", "weaves/club.json"]).map(|cli| cli.document());
    assert_eq!(
        alone.ok().and_then(|document| document.weave).as_deref(),
        Some("weaves/club.json")
    );
    assert!(Cli::try_parse_from(["sto", "--weave", "dev", "weaves/club.json"]).is_err());
    assert!(Cli::try_parse_from(["sto", "--table", "dev"]).is_err());
    assert!(Cli::try_parse_from(["sto", "--weave", "dev", "--tick-ms", "5"]).is_err());
    assert!(Cli::try_parse_from(["sto", "--weave", "dev", "--poll-ms", "250"]).is_err());
    // Item 23.16: the flag spells the threading's key, which is `weave`.
    assert!(Cli::try_parse_from(["sto", "--loom", "dev"]).is_err());
    // Item 23.23a: `--draft` is told what to write.
    let old = Cli::try_parse_from(["sto", "--draft", "weaves/club.json"])
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(
        old.contains("--draft is not read: name the weave with --weave"),
        "{old}"
    );
}

/// **`STOE-construct`.** A `--weave` that is not a weave's document
/// is refused by `run`, which starts no sto with no weave behind
/// it. No name is known: `--weave dev` is the file `dev`, and the error
/// names the file it could not read.
#[test]
fn run_refuses_an_unknown_sto() {
    for name in ["bogus", "dev"] {
        let error = run(cli(Some(name)), |_| async {})
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();

        assert!(error.starts_with(&format!("weave {name}: ")), "{error}");
    }
}

/// **`STOE-host`.** The flags build the threading they spell: a flag
/// that was not given says nothing, so the document's own word, or the
/// default, stands.
#[test]
fn flags_build_the_threading_they_spell() -> Result<(), Failure> {
    let nothing = Cli::try_parse_from(["sto"])?;
    assert_eq!(nothing.document(), Threading::default());

    let all = Cli::try_parse_from([
        "sto",
        "--weave",
        DEV,
        "--port",
        "3000",
        "--listen",
        "0.0.0.0",
        "--data",
        "dev.journal",
        "--run",
        "work=scripts/work",
    ])?;
    let mut written = Threading::from_json(
        r#"{
            "weave": "../../examples/weaves/dev.sto.json",
            "port": 3000,
            "listen": "0.0.0.0",
            "data": "dev.journal",
            "leaves": { "work": { "command": "scripts/work" } }
        }"#,
    )?;
    // The flags are no document, so they say nothing of where one is.
    written.folder = None;
    assert_eq!(all.document(), written);

    // **`STOE-entry`.** No flag binds a source to an entry state.
    assert!(Cli::try_parse_from(["sto", "--upstream", "http://127.0.0.1:1"]).is_err());
    Ok(())
}

/// **`STOE-host`.** `--listen` names the address to listen on, and
/// stands over a document's `listen`; with neither, the host listens on
/// loopback.
#[test]
fn listen_flag_stands_over_the_documents_listen() -> Result<(), Failure> {
    let document = Threading::from_json(
        r#"{ "weave": "../../examples/weaves/dev.sto.json", "listen": "127.0.0.1" }"#,
    )?;
    let flags = Cli::try_parse_from(["sto", "--listen", "0.0.0.0"])?.document();
    assert_eq!(threading::settle(flags.over(document))?.listen, "0.0.0.0");

    let untold = Cli::try_parse_from(["sto", "--weave", DEV])?.document();
    assert_eq!(threading::settle(untold)?.listen, "127.0.0.1");
    Ok(())
}

/// A threading in the temporary directory, removed when dropped.
struct Written(PathBuf);

impl Written {
    fn new(name: &str, json: &str) -> std::io::Result<Self> {
        let file = format!("stoe-main-{}-{name}.json", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, json)?;
        Ok(Self(path))
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The manifest the sto at `url` serves.
async fn manifest_at(url: String) -> Result<stoe_core::StoManifest, Failure> {
    let path = stoe_server::http::MANIFEST_PATH;
    Ok(reqwest::get(format!("{url}{path}")).await?.json().await?)
}

/// **`STOE-http-manifest`** / **`STOE-host`.** A weave has no name
/// (decision 0020): the sto is named where it is started. Started with
/// `--name`, its manifest carries that name; started without, its
/// weave's file name without `.sto.json` (decision 0026, point 8) or
/// `.json`.
#[test]
fn name_flag_names_the_sto_and_the_file_names_it_otherwise() -> Result<(), Failure> {
    let cat = ["--run", "work=cat", "--run", "check=cat"];
    let named = Cli::try_parse_from(
        ["sto", "--port", "0", "--name", "intake-desk", DEV]
            .iter()
            .chain(&cat),
    )?;
    let served = run(named, manifest_at)??;
    assert_eq!(served.name, "intake-desk");
    assert!(served.id.starts_with("intake-desk::"), "{}", served.id);

    let unnamed = Cli::try_parse_from(["sto", "--port", "0", DEV].iter().chain(&cat))?;
    assert_eq!(unnamed.name, None);
    let served = run(unnamed, manifest_at)??;
    assert_eq!(served.name, "dev");
    assert_eq!(
        threading::name_of(Path::new("weaves/club.sto.json")),
        "club"
    );
    assert_eq!(threading::name_of(Path::new("weaves/club.json")), "club");
    assert_eq!(threading::name_of(Path::new("weaves/club")), "club");
    assert_eq!(threading::name_of(Path::new("weaves/club.sto")), "club.sto");
    assert_eq!(threading::name_of(Path::new("club.weave")), "club.weave");
    Ok(())
}

/// **`STOE-host`.** `--host` names a threading, and the binary runs
/// what it says with no other flag: here the dev sto, with the leaf for
/// the command of its start. A flag given beside the document stands over
/// it: `--weave` with the intake example's file serves the intake sto from
/// the same document. A document with a
/// key it does not know is refused, and the error names the file and the
/// key; so is a file that is not there.
#[test]
fn host_flag_runs_the_document_and_a_flag_stands_over_it() -> Result<(), Failure> {
    // Written in the temporary directory, the document names its weave by
    // an absolute path: a relative one is read from the document's folder.
    let document = Written::new(
        "dev",
        &serde_json::json!({
            "weave": DEV_ABSOLUTE,
            "port": 0,
            "leaves": {
                "work": { "command": "cat", "limit": "10m" },
                "check": { "command": "cat" }
            }
        })
        .to_string(),
    )?;
    let from_file = |more: &[&str]| {
        let file = document.0.to_string_lossy().into_owned();
        let mut arguments = vec!["sto", "--host", file.as_str()];
        arguments.extend(more);
        Cli::try_parse_from(arguments)
    };

    let served = run(from_file(&[])?, manifest_at)??;
    assert_eq!(served.name, "dev");

    // The intake sto has no command `work`, and a leaf for one it does
    // not name is no fault.
    let overridden = run(from_file(&["--weave", INTAKE])?, manifest_at)??;
    assert_eq!(overridden.name, "intake");

    let misspelt = Written::new(
        "misspelt",
        r#"{ "weave": "../../examples/weaves/dev.sto.json", "prot": 3000 }"#,
    )?;
    let mut wrong = cli(None);
    wrong.host = Some(misspelt.0.clone());
    let error = run(wrong, |_| async {})
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("stoe-main-"), "{error}");
    assert!(error.contains("unknown field `prot`"), "{error}");

    let mut absent = cli(Some(DEV));
    absent.host = Some(PathBuf::from("no/such/host.json"));
    let error = run(absent, |_| async {})
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("threading no/such/host.json"), "{error}");
    Ok(())
}

/// **`STOE-effects`.** `--run` gives the host the command for an effect,
/// and may be given more than once; one with no `=` is rejected at parse
/// time. The dev example's start takes `work`, and the sto starts with
/// the command the flag gives for it.
#[test]
fn run_flag_gives_the_host_the_command_for_its_effect() {
    let parsed = Cli::try_parse_from([
        "sto",
        "--weave",
        DEV,
        "--run",
        "work=scripts/work",
        "--run",
        "tell=mail -s done",
    ]);
    let expected = [("work", "scripts/work"), ("tell", "mail -s done")]
        .map(|(effect, command)| (effect.to_string(), command.to_string()));
    assert_eq!(parsed.map(|cli| cli.run).ok(), Some(expected.to_vec()));
    assert!(Cli::try_parse_from(["sto", "--weave", DEV, "--run", "work"]).is_err());

    let mut with_command = cli(Some(DEV));
    with_command.run = vec![("work".to_string(), "cat".to_string())];
    with_command
        .run
        .push(("check".to_string(), "cat".to_string()));
    assert!(run(with_command, |_| async {}).is_ok());
}

/// **`STOE-host`.** The binary serves until it is told to stop, and a
/// request to terminate is that: the future `main` waits on resolves
/// when one arrives. The request is sent to this process, which hears
/// it and carries on.
#[tokio::test]
async fn main_is_told_to_stop_by_a_request_to_terminate() -> Result<(), Failure> {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;

    // Listening before anything is sent: a request to terminate that
    // nothing listens for ends the process.
    let _listening = signal(SignalKind::terminate())?;
    let stopping = tokio::spawn(told_to_stop());

    for _ in 0..1_000 {
        if stopping.is_finished() {
            break;
        }
        kill(Pid::this(), Signal::SIGTERM)?;
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    assert!(stopping.is_finished());
    Ok(())
}

/// Post a work item under each of `ids` to the sto at `url`.
async fn post_work_items(url: String, ids: [&str; 3]) -> Result<(), Failure> {
    let client = reqwest::Client::new();
    for id in ids {
        let posted = client
            .post(format!("{url}{RECORDS_PATH}"))
            .json(&work_item(id))
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201);
    }
    Ok(())
}

/// The ID of each work item the sto at `url` serves.
async fn work_items(url: String) -> Result<Vec<String>, Failure> {
    let held: Vec<AsItStands> = reqwest::Client::new()
        .get(format!("{url}{HELD_PATH}"))
        .send()
        .await?
        .json()
        .await?;
    Ok(held.into_iter().map(|held| held.id).collect())
}

/// **`STOE-host`.** `--data` names the file the sto keeps its records
/// in. A sto started with it, posted three records and stopped has
/// written the file; started again with the same flag it serves the
/// three. Without the flag, the second sto would hold nothing.
#[test]
fn run_keeps_records_in_the_data_file_across_a_restart() -> Result<(), Failure> {
    let file = std::env::temp_dir().join(format!("stoe-main-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let document = Written::new(
        "data",
        &serde_json::json!({ "weave": DEV_ABSOLUTE }).to_string(),
    )?;
    let hosted = || {
        let mut cli = cli(None);
        cli.host = Some(document.0.clone());
        cli
    };
    let with_data = || {
        let mut cli = hosted();
        cli.data = Some(file.clone());
        cli
    };
    let ids = ["wi-a", "wi-b", "wi-c"];

    run(with_data(), |url| post_work_items(url, ids))??;
    let written = std::fs::metadata(&file).map(|file| file.len());
    let after = run(with_data(), work_items);
    let without = run(hosted(), work_items);
    let _ = std::fs::remove_file(&file);

    assert!(written? > 0);
    assert_eq!(after??, ["1", "2", "3"]);
    assert_eq!(without??, [""; 0]);
    Ok(())
}

/// **`STOE-start`.** With no threading the sto starts, and a posted
/// record is placed at the start.
#[test]
fn run_places_a_posted_record_at_the_start_with_no_threading() -> Result<(), Failure> {
    let replied = run(cli(Some(DEV)), |url| async move {
        let sent = work_item("wi-unbound");
        let posted = reqwest::Client::new()
            .post(format!("{url}{RECORDS_PATH}"))
            .json(&sent)
            .send()
            .await?;
        let status = posted.status().as_u16();
        Ok::<_, Failure>((status, work_items(url).await?))
    })??;
    assert_eq!(replied, (201, vec!["1".to_string()]));
    Ok(())
}

/// Decision 0026, item 24.1: `sto check <weave>` is a subcommand beside
/// serving: it parses to `check`, a weave alone still parses as the
/// weave to serve, and a serving flag is not given with `check`.
#[test]
fn check_0026_is_a_subcommand_beside_serving() -> Result<(), Failure> {
    let checked = Cli::try_parse_from(["sto", "check", "weave.json"])?;
    assert!(
        matches!(&checked.tool, Some(Tool::Check { weave: Some(weave), host: None, json: false }) if weave == "weave.json"),
        "{checked:?}"
    );
    assert!(matches!(
        Cli::try_parse_from(["sto", "check", "-"])?.tool,
        Some(Tool::Check { weave: Some(weave), host: None, .. }) if weave == "-"
    ));

    let served = Cli::try_parse_from(["sto", "weaves/club.json"])?;
    assert!(served.tool.is_none());
    assert_eq!(served.weave_alone.as_deref(), Some("weaves/club.json"));

    assert!(Cli::try_parse_from(["sto", "--port", "3000", "check", "weave.json"]).is_err());
    assert!(Cli::try_parse_from(["sto", "check"]).is_err());
    Ok(())
}

/// What `check` printed to stdout and stderr, and the status it returned.
fn checked(weave: &str, stdin: &str) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = check(weave, false, stdin.as_bytes(), &mut out, &mut err);
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    (status, text(out), text(err))
}

/// Decision 0026, item 24.1: the dev example has no fault: nothing is
/// printed and the status is 0.
#[test]
fn check_0026_the_dev_example_has_no_fault() {
    assert_eq!(checked(DEV, ""), (0, String::new(), String::new()));
}

/// Decision 0026, item 24.1: each fault is one line, the file it is in
/// first, and the status is 1; `-` is the weave on stdin, and is the file
/// the faults are said of.
#[test]
fn check_0026_prints_each_fault_of_the_file_it_read() {
    let weave = r#"{ "weavecode": 1, "start": "a", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }, { "go": "d" }] }, "b": {}, "c": {}, "d": {} } }"#;
    let dead = |column: usize, to: &str| {
        format!(
            "-:1:{column}: state \"a\": the way out to \"{to}\" can never be taken, it is written after a way out with no condition\n"
        )
    };

    assert_eq!(
        checked("-", weave),
        (1, dead(75, "c") + &dead(90, "d"), String::new())
    );
}

/// Decision 0026, item 24.1: a weave that cannot be read is status 2, with
/// the reason on stderr and nothing on stdout.
#[test]
fn check_0026_a_weave_that_cannot_be_read_is_status_2() {
    let (status, out, err) = checked("no/such/weave.json", "");

    assert_eq!((status, out.as_str()), (2, ""));
    assert!(err.starts_with("sto: no/such/weave.json: "), "{err}");
}
