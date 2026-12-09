//! The `loom` binary: read what the host is told, start one loom, and serve
//! it.
//!
//! The binary holds no domain knowledge. What it is told is a host document
//! ([`loom_server::host`]): `--host <file>` reads one, and every other flag
//! says one thing a document says, so the flags build a document too, and a
//! flag given beside a file stands over the file. No flag binds a source to
//! an entry state (`LOOM-entry`): what is posted, each upstream and what a
//! leaf gives as its result are bound in a host document only, so `--upstream` is gone.
//! The downstreams to notify are said there too.
//!
//! A definition alone is enough to start a loom: `loom <definition.json>`.
//! Each effect's command is then the `sh` its run carries or the file
//! `leaves/<effect>` beside the definition, and a posted record enters the
//! definition's entry state when it names one; with several, a host
//! document says which.
//!
//! From
//! there [`loom_server::domains`] finds the definition the document names,
//! and the host in [`loom_server::weave`] owns the listener, the router, the
//! manifest this process serves at `/.well-known/loom.json`, and every call
//! to the loom's `step`.

use std::error::Error;
use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use loom_engine::construct::{bound_upstreams, register_upstreams};
use loom_engine::define::write_duration;
use loom_server::command;
use loom_server::host::{self, HostDocument, WrittenLeaf};
use loom_server::weave::Poll;
use tokio::signal::unix::{SignalKind, signal};

/// The command line.
#[derive(Debug, Parser)]
#[command(name = "loom", about = "Serve one loom's HTTP surface")]
struct Cli {
    /// A host document: one JSON file that says everything the flags below
    /// say, and what no flag says: the entry state of each record type that
    /// is posted, polled from each upstream or given by a leaf, and each
    /// leaf's time limit, and the downstreams to notify. A flag given too
    /// stands over it.
    #[arg(long = "host", value_name = "FILE")]
    host: Option<PathBuf>,

    /// Port to serve on. 3000 when neither this nor the host document says.
    #[arg(short = 'p', long = "port", value_name = "PORT")]
    port: Option<u16>,

    /// The address to listen on; the unspecified address is every interface.
    /// 127.0.0.1, loopback, when neither this nor the host document says.
    #[arg(long = "listen", value_name = "ADDRESS")]
    listen: Option<String>,

    /// Loom name, e.g. dev-loom.
    #[arg(long = "name", value_name = "NAME", default_value = "loom")]
    name: String,

    /// The definition to serve: a built-in one, `dev`, `ci` or `runner`, or
    /// the path of a definition's JSON document.
    #[arg(long = "loom", value_name = "DEFINITION")]
    loom: Option<String>,

    /// The definition to serve, as `--loom` gives it: `loom looms/club.json`.
    #[arg(value_name = "DEFINITION", conflicts_with = "loom")]
    definition: Option<String>,

    /// Milliseconds between two polls of each upstream. It paces nothing
    /// else: a posted record, and a record whose time has come, moves then.
    /// 1000 when neither this nor the host document says. A host document
    /// may say `"off"`.
    #[arg(long = "poll-ms", value_name = "MS")]
    poll_ms: Option<u64>,

    /// File to keep the loom's records in, so a restart loses none. Without
    /// it they are kept in memory.
    #[arg(long = "data", value_name = "FILE")]
    data: Option<PathBuf>,

    /// A command that carries out one of the loom's effects, as
    /// `<effect>=<command>`. The command is run with `sh -c`, is handed the
    /// effect's envelope as JSON on stdin, and prints one JSON object.
    /// Repeatable. Its time limit, and the entry states of what it gives,
    /// are the host document's for that effect.
    #[arg(long = "run", value_name = "EFFECT=COMMAND", value_parser = command::parse)]
    run: Vec<(String, String)>,
}

impl Cli {
    /// What the flags say, as the host document they spell: a flag that was
    /// not given says nothing.
    fn document(&self) -> HostDocument {
        HostDocument {
            loom: self.loom.clone().or_else(|| self.definition.clone()),
            port: self.port,
            listen: self.listen.clone(),
            posted: None,
            upstreams: None,
            notify: None,
            data: self.data.clone(),
            poll: self
                .poll_ms
                .map(|ms| Poll::Every(Duration::from_millis(ms))),
            leaves: self
                .run
                .iter()
                .map(|(effect, command)| {
                    let leaf = WrittenLeaf {
                        command: Some(command.clone()),
                        limit: None,
                        results: None,
                    };
                    (effect.clone(), leaf)
                })
                .collect(),
            folder: None,
        }
    }
}

/// Parse the CLI, then run the server. Nothing else lives here, so [`run`] is
/// the whole binary and can be called in-process by a test.
fn main() -> ExitCode {
    match run(Cli::parse(), |_| told_to_stop()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loom: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Resolves when the process is told to stop: an interrupt, as Ctrl-C
/// sends, or a request to terminate.
///
/// A command the host runs is in a process group of its own, so neither
/// signal reaches it by itself. The host stops when this resolves, and a
/// host that stops kills what it was running.
async fn told_to_stop() {
    let terminated = async {
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                terminate.recv().await;
            }
            // With no way to hear it, only the interrupt stops the host.
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminated => {}
    }
}

/// Start the loom the host document names, as the document says: the
/// document is the file `--host` gives, with what the other flags say laid
/// over it, or the flags alone. Then serve until the future `until` makes
/// resolves, stop the loom, and return what the future resolved to.
///
/// The loom starts its own listener and router, so `run` binds nothing: it
/// starts the loom, prints where it serves, hands `until` the loom's base
/// URL, and waits. `main` passes a future that resolves when the process is
/// told to stop. A test passes one that is ready, or one that talks to the
/// loom at the URL it was handed: `run` starts the loom and returns without
/// starting a process or guessing a port.
#[tokio::main]
async fn run<F: Future>(
    cli: Cli,
    until: impl FnOnce(String) -> F,
) -> Result<F::Output, Box<dyn Error + Send + Sync>> {
    let flags = cli.document();
    let document = match &cli.host {
        Some(file) => flags.over(host::read(file)?),
        None => flags,
    };
    let host = host::settle(document)?;
    println!("loom: {}", host.loom);

    for endpoint in register_upstreams(&bound_upstreams(&host.bindings))? {
        println!("polling upstream {endpoint}");
    }
    for binding in host.bindings.iter().chain(&host.leaves.bindings()) {
        println!(
            "{}: {:?} records enter at {:?}",
            binding.source, binding.record_type, binding.state
        );
    }
    for downstream in &host.notify {
        println!("notifying downstream {downstream}");
    }
    match host.poll {
        Poll::Every(period) => println!("polling every {}", write_duration(period)),
        Poll::Off => println!("polling only when notified"),
    }

    // Port 0 lets the OS pick one; the manifest then carries the port actually
    // bound, so the endpoint it advertises is true (`LOOM-http-manifest`).
    let loom = host.start().await?;

    let leaves = loom.leaves();
    for effect in leaves.effects() {
        if let Some(leaf) = leaves.of(effect) {
            let limit = write_duration(leaf.limit);
            let command = leaf.command.as_deref().unwrap_or_default();
            println!("effect {effect} runs, for {limit} at most: {command}");
        }
    }

    let manifest = loom.manifest();
    println!("bound to {}", loom.bound());
    println!("{} listening on {}", cli.name, loom.base_url());
    println!(
        "manifest: {name} consumes {consumes:?}, produces {produces:?}, gate {gate:?}",
        name = manifest.name,
        consumes = manifest.consumes,
        produces = manifest.produces,
        gate = manifest.gate,
    );

    let outcome = until(loom.base_url().to_string()).await;
    loom.shutdown().await;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use loom_core::Envelope;
    use loom_engine::construct::Binding;
    use loom_server::http::{HELD_PATH, RECORDS_PATH};
    use loom_server::weave::HostConfig;
    use loom_server::{command::Leaves, domains, domains::dev::WorkItem};

    use super::*;

    type Failure = Box<dyn Error + Send + Sync>;

    fn cli(loom: Option<&str>) -> Cli {
        Cli {
            host: None,
            port: Some(0),
            listen: None,
            name: "test".to_string(),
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
        let item = WorkItem::new("wi-flag", "fix", Vec::new(), Vec::new());
        let sent = [
            envelope(
                "wi-flag",
                "work-item",
                "inbox",
                &[],
                serde_json::to_value(item)?,
            ),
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
        let dev = runtime.block_on(domains::start_at(
            "dev",
            ("127.0.0.1", 0),
            None,
            &posted,
            FAST,
        ))?;
        let dev_url = dev.base_url().to_string();
        let document = Written::new(
            "ci-upstream",
            &format!(
                r#"{{ "loom": "ci", "upstreams": {{ "{dev_url}/": {{ "candidate": "queued" }} }} }}"#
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

    /// **`LOOM-construct`.** `run` starts and serves the dev loom without a
    /// process, given its name. A ready shutdown future lets it return
    /// instead of serving forever, so the binary's whole body is reachable
    /// from a test.
    #[test]
    fn run_accepts_the_dev_loom() {
        assert!(run(cli(Some("dev")), |_| async {}).is_ok());
    }

    /// **`LOOM-construct`.** The ci loom starts the same way, on the same
    /// port-0 path, and returns without a process.
    #[test]
    fn run_accepts_the_ci_loom() {
        assert!(run(cli(Some("ci")), |_| async {}).is_ok());
    }

    /// **`LOOM-construct`.** `--loom` takes a built-in name or a path, so
    /// any word parses. A definition given alone is `--loom` too, and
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

    /// **`LOOM-construct`.** A `--loom` that is neither a built-in name nor
    /// a definition's document is refused by `run`, which starts no loom
    /// with no definition behind it. The error says both things it tried.
    #[test]
    fn run_refuses_an_unknown_loom() {
        let error = run(cli(Some("bogus")), |_| async {})
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();

        assert!(
            error.contains("no built-in loom is called \"bogus\""),
            "{error}"
        );
        assert!(error.contains("As a file: definition bogus"), "{error}");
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
            "runner",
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
                "loom": "runner",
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
        let document = HostDocument::from_json(r#"{ "loom": "dev", "listen": "127.0.0.1" }"#)?;
        let flags = Cli::try_parse_from(["loom", "--listen", "0.0.0.0"])?.document();
        assert_eq!(host::settle(flags.over(document))?.listen, "0.0.0.0");

        let untold = Cli::try_parse_from(["loom", "--loom", "dev"])?.document();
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

    /// **`LOOM-host`.** `--host` names a host document, and the binary runs
    /// what it says with no other flag: here the runner loom, with the leaf
    /// for its one effect. A flag given beside the document stands over it:
    /// `--loom ci` serves the ci loom from the same file. A document with a
    /// key it does not know is refused, and the error names the file and the
    /// key; so is a file that is not there.
    #[test]
    fn host_flag_runs_the_document_and_a_flag_stands_over_it() -> Result<(), Failure> {
        let document = Written::new(
            "runner",
            r#"{
                "loom": "runner",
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
        let overridden = run(from_file(&["--loom", "ci"])?, manifest_at)??;
        assert_eq!(overridden.name, "ci");

        let misspelt = Written::new("misspelt", r#"{ "loom": "dev", "prot": 3000 }"#)?;
        let mut wrong = cli(None);
        wrong.host = Some(misspelt.0.clone());
        let error = run(wrong, |_| async {})
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains("loom-main-"), "{error}");
        assert!(error.contains("unknown field `prot`"), "{error}");

        let mut absent = cli(Some("dev"));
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
    /// time. The runner loom names the effect `work`: it starts when the
    /// host is given a command for it, and is refused when it is not.
    #[test]
    fn run_flag_gives_the_runner_the_command_for_its_effect() {
        let parsed = Cli::try_parse_from([
            "loom",
            "--loom",
            "runner",
            "--run",
            "work=scripts/work",
            "--run",
            "tell=mail -s done",
        ]);
        let expected = [("work", "scripts/work"), ("tell", "mail -s done")]
            .map(|(effect, command)| (effect.to_string(), command.to_string()));
        assert_eq!(parsed.map(|cli| cli.run).ok(), Some(expected.to_vec()));
        assert!(Cli::try_parse_from(["loom", "--loom", "runner", "--run", "work"]).is_err());

        let mut with_command = cli(Some("runner"));
        with_command.run = vec![("work".to_string(), "cat".to_string())];
        assert!(run(with_command, |_| async {}).is_ok());
        assert!(run(cli(Some("runner")), |_| async {}).is_err());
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
            let item = WorkItem::new(id, "fix", Vec::new(), Vec::new());
            let posted = client
                .post(format!("{url}{RECORDS_PATH}"))
                .json(&envelope(
                    id,
                    "work-item",
                    "inbox",
                    &[],
                    serde_json::to_value(item)?,
                ))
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
            r#"{ "loom": "dev", "posted": { "work-item": "queued" } }"#,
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
            r#"{ "loom": "ci", "upstreams": { "ftp://example.invalid": { "candidate": "queued" } } }"#,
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
            r#"{ "loom": "ci", "upstreams": { "http://127.0.0.1:1/": { "candidate": "queued" } } }"#,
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
            r#"{ "loom": "dev", "posted": { "work-item": "leased" } }"#,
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

        let replied = run(cli(Some("dev")), |url| async move {
            let item = WorkItem::new("wi-unbound", "fix", Vec::new(), Vec::new());
            let sent = envelope(
                "wi-unbound",
                "work-item",
                "inbox",
                &[],
                serde_json::json!(item),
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
}
