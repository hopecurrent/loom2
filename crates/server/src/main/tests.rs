//! The binary's own tests: they reach its private `Cli` and `run`.

use std::path::Path;

use loom_core::Envelope;
use loom_engine::construct::Binding;
use loom_server::http::{HELD_PATH, RECORDS_PATH};
use loom_server::weave::HostConfig;
use loom_server::{command::Leaves, host::start_at};

use super::*;

type Failure = Box<dyn Error + Send + Sync>;

/// The example definitions, by the paths of their files from this crate's
/// directory, where a test runs. No host knows them by name.
const DEV: &str = "../../examples/definitions/dev.json";
const CI: &str = "../../examples/definitions/ci.json";
const RUNNER: &str = "../../examples/definitions/runner.json";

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

fn cli(loom: Option<&str>) -> Cli {
    Cli {
        host: None,
        port: Some(0),
        listen: None,
        name: None,
        loom: loom.map(str::to_string),
        poll_ms: Some(5),
        data: None,
        run: Vec::new(),
        definition: None,
    }
}

/// A poll every few milliseconds, so a test does not wait a second for
/// one: what [`cli`] asks for, too.
const FAST: HostConfig = HostConfig {
    poll: Poll::Every(Duration::from_millis(5)),
    notify: Vec::new(),
    leaves: Leaves::none(),
    folder: None,
    document: true,
};

/// An envelope from `produced_by`, about the envelopes in `depends_on`.
fn envelope(
    id: &str,
    record_type: &str,
    produced_by: &str,
    depends_on: &[&str],
    record: serde_json::Value,
) -> Envelope {
    Envelope {
        input: None,
        id: id.to_string(),
        envelope_type: record_type.to_string(),
        schema_version: 1,
        produced_by: produced_by.to_string(),
        produced_at: 1_000,
        depends_on: depends_on.iter().map(|id| (*id).to_string()).collect(),
        record,
    }
}

/// Post one work item to the dev loom at `dev_url` and what a runner
/// would send back about it, then poll the ci loom at `ci_url` until it
/// serves an admission: a bounded wait, a few milliseconds a try.
///
/// **`LOOM-entry`.** The `work-result` stands in for the work: the dev
/// loom holds it in `returned`, as a record of its own.
async fn admissions_after_a_work_item(
    dev_url: String,
    ci_url: String,
) -> Result<Vec<Envelope>, Failure> {
    let client = reqwest::Client::new();
    let sent = [
        envelope("wi-flag", "work-item", "inbox", &[], work_item("wi-flag")),
        envelope(
            "wi-flag::result",
            "work-result",
            "runner",
            &["wi-flag"],
            serde_json::json!({
                "id": "wi-flag",
                "red_tests": [],
                "allowed_paths": [],
                "green_tests": [],
                "changed_files": [],
            }),
        ),
    ];
    for envelope in &sent {
        let posted = client
            .post(format!("{dev_url}{RECORDS_PATH}"))
            .json(envelope)
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201);
    }

    for _ in 0..1_000 {
        let admissions: Vec<Envelope> = client
            .get(format!("{ci_url}{RECORDS_PATH}/admission?since=0"))
            .send()
            .await?
            .json()
            .await?;
        if !admissions.is_empty() {
            return Ok(admissions);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Reached only when the ci loom never admits, which fails the test.
    Err("the ci loom served no admission".into())
}

/// **`LOOM-weave-no-orchestrator`** / **`LOOM-envelope-poll`** /
/// **`LOOM-entry`.** The host document's upstream reaches the loom: a
/// ci loom started by `run` with a document that binds a dev loom's
/// `candidate` to `queued` polls that loom, so a work item posted to
/// the dev loom alone comes out of the ci loom as an admission. Nothing
/// here hands the ci loom a candidate.
#[test]
fn looms_weave_host_document_upstream_reaches_the_ci_loom() -> Result<(), Failure> {
    // The dev loom lives on a runtime of its own: `run` builds its own
    // and returns when the closure's future does.
    let runtime = tokio::runtime::Runtime::new()?;
    let posted = [
        Binding::posted("work-item", "queued"),
        Binding::posted("work-result", "returned"),
    ];
    let dev = runtime.block_on(start_at(
        Path::new(DEV),
        ("127.0.0.1", 0),
        None,
        &posted,
        FAST,
    ))?;
    let dev_url = dev.base_url().to_string();
    let document = Written::new(
        "ci-upstream",
        &format!(
            r#"{{ "loom": "../../examples/definitions/ci.json", "upstreams": {{ "{dev_url}/": {{ "candidate": "queued" }} }} }}"#
        ),
    )?;
    let mut cli = cli(None);
    cli.host = Some(document.0.clone());

    let admissions = run(cli, |ci_url| admissions_after_a_work_item(dev_url, ci_url))??;

    assert_eq!(admissions.len(), 1);
    assert_eq!(admissions[0].envelope_type, "admission");
    assert_eq!(admissions[0].depends_on.len(), 1);
    assert!(
        admissions[0].depends_on[0].starts_with("wi-flag::result::candidate::"),
        "{:?}",
        admissions[0].depends_on
    );
    assert_eq!(
        admissions[0]
            .record
            .get("state")
            .and_then(|state| state.as_str()),
        Some("admitted")
    );
    Ok(())
}

/// **`LOOM-construct`.** A loom is not built without a definition: with
/// no `--loom` the binary refuses before it starts a loom. The ready
/// shutdown future means a run that did proceed would return here, so
/// `Err` is the flag being absent, not the server failing.
#[test]
fn run_refuses_without_a_loom() {
    assert!(run(cli(None), |_| async {}).is_err());
}

/// **`LOOM-construct`.** `run` starts and serves the dev example without a
/// process, given the path of its file. A ready shutdown future lets it return
/// instead of serving forever, so the binary's whole body is reachable
/// from a test.
#[test]
fn run_accepts_the_dev_loom() {
    assert!(run(cli(Some(DEV)), |_| async {}).is_ok());
}

/// **`LOOM-construct`.** The ci loom starts the same way, on the same
/// port-0 path, and returns without a process.
#[test]
fn run_accepts_the_ci_loom() {
    assert!(run(cli(Some(CI)), |_| async {}).is_ok());
}

/// **`LOOM-construct`.** `--loom` takes the path of a definition's file,
/// so any word parses. A definition given alone is `--loom` too, and
/// the two are not given together. The flags of the fixed tick are gone: `--table` and
/// `--tick-ms` are not flags, and `--poll-ms` paces the upstream polls
/// alone.
#[test]
fn cli_reads_its_flags() {
    assert!(Cli::try_parse_from(["loom", "--loom", "dev"]).is_ok());
    assert!(Cli::try_parse_from(["loom", "--loom", "looms/club.json"]).is_ok());
    let alone = Cli::try_parse_from(["loom", "looms/club.json"]).map(|cli| cli.document());
    assert_eq!(
        alone.ok().and_then(|document| document.loom).as_deref(),
        Some("looms/club.json")
    );
    assert!(Cli::try_parse_from(["loom", "--loom", "dev", "looms/club.json"]).is_err());
    assert!(Cli::try_parse_from(["loom", "--table", "dev"]).is_err());
    assert!(Cli::try_parse_from(["loom", "--loom", "dev", "--tick-ms", "5"]).is_err());
    let cli = Cli::try_parse_from(["loom", "--loom", "ci", "--poll-ms", "250"]);
    assert_eq!(cli.map(|cli| cli.poll_ms).ok(), Some(Some(250)));
}

/// **`LOOM-construct`.** A `--loom` that is not a definition's document
/// is refused by `run`, which starts no loom with no definition behind
/// it. No name is known: `--loom dev` is the file `dev`, and the error
/// names the file it could not read.
#[test]
fn run_refuses_an_unknown_loom() {
    for name in ["bogus", "dev"] {
        let error = run(cli(Some(name)), |_| async {})
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();

        assert!(
            error.starts_with(&format!("definition {name}: ")),
            "{error}"
        );
    }
}

/// **`LOOM-host`.** The flags build the host document they spell: a flag
/// that was not given says nothing, so the document's own word, or the
/// default, stands.
#[test]
fn flags_build_the_host_document_they_spell() -> Result<(), Failure> {
    let nothing = Cli::try_parse_from(["loom"])?;
    assert_eq!(nothing.document(), HostDocument::default());

    let all = Cli::try_parse_from([
        "loom",
        "--loom",
        RUNNER,
        "--port",
        "3002",
        "--listen",
        "0.0.0.0",
        "--data",
        "runner.journal",
        "--poll-ms",
        "250",
        "--run",
        "work=scripts/work",
    ])?;
    let mut written = HostDocument::from_json(
        r#"{
            "loom": "../../examples/definitions/runner.json",
            "port": 3002,
            "listen": "0.0.0.0",
            "data": "runner.journal",
            "poll": "250ms",
            "leaves": { "work": { "command": "scripts/work" } }
        }"#,
    )?;
    // The flags are no document, so they say nothing of where one is.
    written.folder = None;
    assert_eq!(all.document(), written);

    // **`LOOM-entry`.** No flag binds a source to an entry state.
    assert!(Cli::try_parse_from(["loom", "--upstream", "http://127.0.0.1:1"]).is_err());
    Ok(())
}

/// **`LOOM-host`.** `--listen` names the address to listen on, and
/// stands over a document's `listen`; with neither, the host listens on
/// loopback.
#[test]
fn listen_flag_stands_over_the_documents_listen() -> Result<(), Failure> {
    let document = HostDocument::from_json(
        r#"{ "loom": "../../examples/definitions/dev.json", "listen": "127.0.0.1" }"#,
    )?;
    let flags = Cli::try_parse_from(["loom", "--listen", "0.0.0.0"])?.document();
    assert_eq!(host::settle(flags.over(document))?.listen, "0.0.0.0");

    let untold = Cli::try_parse_from(["loom", "--loom", DEV])?.document();
    assert_eq!(host::settle(untold)?.listen, "127.0.0.1");
    Ok(())
}

/// A host document in the temporary directory, removed when dropped.
struct Written(PathBuf);

impl Written {
    fn new(name: &str, json: &str) -> std::io::Result<Self> {
        let file = format!("loom-main-{}-{name}.json", std::process::id());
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

/// The manifest the loom at `url` serves.
async fn manifest_at(url: String) -> Result<loom_core::LoomManifest, Failure> {
    let path = loom_server::http::MANIFEST_PATH;
    Ok(reqwest::get(format!("{url}{path}")).await?.json().await?)
}

/// **`LOOM-http-manifest`** / **`LOOM-host`.** A definition has no name
/// (decision 0020): the loom is named where it is started. Started with
/// `--name`, its manifest carries that name; started without, its
/// definition's file name without `.json`.
#[test]
fn name_flag_names_the_loom_and_the_file_names_it_otherwise() -> Result<(), Failure> {
    let named = Cli::try_parse_from(["loom", "--port", "0", "--name", "intake-desk", DEV])?;
    let served = run(named, manifest_at)??;
    assert_eq!(served.name, "intake-desk");
    assert!(served.id.starts_with("intake-desk::"), "{}", served.id);

    let unnamed = Cli::try_parse_from(["loom", "--port", "0", CI])?;
    assert_eq!(unnamed.name, None);
    let served = run(unnamed, manifest_at)??;
    assert_eq!(served.name, "ci");
    assert_eq!(host::name_of(Path::new("looms/club.json")), "club");
    assert_eq!(host::name_of(Path::new("looms/club")), "club");
    Ok(())
}

/// **`LOOM-host`.** `--host` names a host document, and the binary runs
/// what it says with no other flag: here the runner loom, with the leaf
/// for its one effect. A flag given beside the document stands over it:
/// `--loom` with the ci example's file serves the ci loom from the same
/// document. A document with a
/// key it does not know is refused, and the error names the file and the
/// key; so is a file that is not there.
#[test]
fn host_flag_runs_the_document_and_a_flag_stands_over_it() -> Result<(), Failure> {
    let document = Written::new(
        "runner",
        r#"{
            "loom": "../../examples/definitions/runner.json",
            "port": 0,
            "poll": "5ms",
            "leaves": { "work": { "command": "cat", "limit": "10m" } }
        }"#,
    )?;
    let from_file = |more: &[&str]| {
        let file = document.0.to_string_lossy().into_owned();
        let mut arguments = vec!["loom", "--host", file.as_str()];
        arguments.extend(more);
        Cli::try_parse_from(arguments)
    };

    let served = run(from_file(&[])?, manifest_at)??;
    assert_eq!(served.name, "runner");
    assert_eq!(served.produces, ["work-result"]);

    // The ci loom names no effect, and a leaf for one it does not name
    // is no fault.
    let overridden = run(from_file(&["--loom", CI])?, manifest_at)??;
    assert_eq!(overridden.name, "ci");

    let misspelt = Written::new(
        "misspelt",
        r#"{ "loom": "../../examples/definitions/dev.json", "prot": 3000 }"#,
    )?;
    let mut wrong = cli(None);
    wrong.host = Some(misspelt.0.clone());
    let error = run(wrong, |_| async {})
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("loom-main-"), "{error}");
    assert!(error.contains("unknown field `prot`"), "{error}");

    let mut absent = cli(Some(DEV));
    absent.host = Some(PathBuf::from("no/such/host.json"));
    let error = run(absent, |_| async {})
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("host document no/such/host.json"), "{error}");
    Ok(())
}

/// **`LOOM-effects`.** `--run` gives the host the command for an effect,
/// and may be given more than once; one with no `=` is rejected at parse
/// time. The runner example names the effect `work`: it starts when the
/// host is given a command for it, and is refused when it is not.
#[test]
fn run_flag_gives_the_runner_the_command_for_its_effect() {
    let parsed = Cli::try_parse_from([
        "loom",
        "--loom",
        RUNNER,
        "--run",
        "work=scripts/work",
        "--run",
        "tell=mail -s done",
    ]);
    let expected = [("work", "scripts/work"), ("tell", "mail -s done")]
        .map(|(effect, command)| (effect.to_string(), command.to_string()));
    assert_eq!(parsed.map(|cli| cli.run).ok(), Some(expected.to_vec()));
    assert!(Cli::try_parse_from(["loom", "--loom", RUNNER, "--run", "work"]).is_err());

    let mut with_command = cli(Some(RUNNER));
    with_command.run = vec![("work".to_string(), "cat".to_string())];
    assert!(run(with_command, |_| async {}).is_ok());
    assert!(run(cli(Some(RUNNER)), |_| async {}).is_err());
}

/// **`LOOM-host`.** The binary serves until it is told to stop, and a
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
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    assert!(stopping.is_finished());
    Ok(())
}

/// Post a work item under each of `ids` to the loom at `url`.
async fn post_work_items(url: String, ids: [&str; 3]) -> Result<(), Failure> {
    let client = reqwest::Client::new();
    for id in ids {
        let posted = client
            .post(format!("{url}{RECORDS_PATH}"))
            .json(&envelope(id, "work-item", "inbox", &[], work_item(id)))
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201);
    }
    Ok(())
}

/// The ID of each work item the loom at `url` serves.
async fn work_items(url: String) -> Result<Vec<String>, Failure> {
    let held: Vec<Envelope> = reqwest::Client::new()
        .get(format!("{url}{HELD_PATH}/work-item"))
        .send()
        .await?
        .json()
        .await?;
    Ok(held.into_iter().map(|envelope| envelope.id).collect())
}

/// **`LOOM-host`.** `--data` names the file the loom keeps its records
/// in. A loom started with it, posted three records and stopped has
/// written the file; started again with the same flag it serves the
/// three. Without the flag, the second loom would hold nothing.
#[test]
fn run_keeps_records_in_the_data_file_across_a_restart() -> Result<(), Failure> {
    let file = std::env::temp_dir().join(format!("loom-main-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let document = Written::new(
        "data",
        r#"{ "loom": "../../examples/definitions/dev.json", "posted": { "work-item": "queued" } }"#,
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
    assert_eq!(after??, ids);
    assert_eq!(without??, [""; 0]);
    Ok(())
}

/// A cli whose host document is `document`.
fn hosted_by(document: &Written) -> Cli {
    let mut cli = cli(None);
    cli.host = Some(document.0.clone());
    cli
}

/// **`LOOM-weave-no-orchestrator`.** An upstream is a URL this loom can
/// fetch a manifest from, so a non-http one is refused before a loom
/// starts.
#[test]
fn run_refuses_a_non_http_upstream() -> Result<(), Failure> {
    let document = Written::new(
        "ftp",
        r#"{ "loom": "../../examples/definitions/ci.json", "upstreams": { "ftp://example.invalid": { "candidate": "queued" } } }"#,
    )?;
    assert!(run(hosted_by(&document), |_| async {}).is_err());
    Ok(())
}

/// **`LOOM-weave-no-orchestrator`.** An http upstream is accepted; the
/// endpoint is printed without a trailing slash. The run still returns on
/// the ready shutdown future.
#[test]
fn run_accepts_an_http_upstream() -> Result<(), Failure> {
    let document = Written::new(
        "http",
        r#"{ "loom": "../../examples/definitions/ci.json", "upstreams": { "http://127.0.0.1:1/": { "candidate": "queued" } } }"#,
    )?;
    assert!(run(hosted_by(&document), |_| async {}).is_ok());
    Ok(())
}

/// **`LOOM-entry`.** A host document that binds a source to a state the
/// definition does not name as an entry state is refused before the
/// loom starts, and the reason names the binding and the state. With no
/// binding at all the loom starts, and a posted record is refused with
/// the reason: there is no default.
#[test]
fn run_refuses_a_binding_to_a_state_that_is_no_entry() -> Result<(), Failure> {
    let document = Written::new(
        "no-entry",
        r#"{ "loom": "../../examples/definitions/dev.json", "posted": { "work-item": "leased" } }"#,
    )?;
    let error = run(hosted_by(&document), |_| async {})
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(error.contains("posted"), "{error}");
    assert!(error.contains("\"work-item\""), "{error}");
    assert!(
        error.contains("\"leased\", which the definition does not name as an entry state"),
        "{error}"
    );

    let replied = run(cli(Some(DEV)), |url| async move {
        let sent = envelope(
            "wi-unbound",
            "work-item",
            "inbox",
            &[],
            work_item("wi-unbound"),
        );
        let posted = reqwest::Client::new()
            .post(format!("{url}{RECORDS_PATH}"))
            .json(&sent)
            .send()
            .await?;
        let status = posted.status().as_u16();
        Ok::<_, Failure>((status, posted.json::<serde_json::Value>().await?))
    })??;
    assert_eq!(replied.0, 422, "{}", replied.1);
    let error = replied.1["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with("no entry state is bound for \"work-item\" records from posted"),
        "{error}"
    );
    assert!(error.contains("a host document is needed"), "{error}");
    Ok(())
}
