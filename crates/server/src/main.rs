//! The `loom` binary: read the CLI, start one loom's table, and serve it.
//!
//! The binary holds no domain knowledge. It turns arguments into a running
//! loom from [`loom_server::weave`], which owns the listener, the router, and
//! the manifest this process serves at `/.well-known/loom.json`.

use std::error::Error;
use std::future::Future;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use loom_server::construct::register_upstreams;
use loom_server::weave::{self, LoomConfig};

/// The command line.
#[derive(Debug, Parser)]
#[command(name = "loom", about = "Serve one loom's HTTP surface")]
struct Cli {
    /// Port to serve on.
    #[arg(
        short = 'p',
        long = "port",
        value_name = "PORT",
        default_value_t = 3000
    )]
    port: u16,

    /// Upstream loom endpoint to poll, e.g. http://localhost:3001. Repeatable.
    #[arg(short = 'u', long = "upstream", value_name = "URL")]
    upstream: Vec<String>,

    /// Loom name, e.g. dev-loom.
    #[arg(long = "name", value_name = "NAME", default_value = "loom")]
    name: String,

    /// Transition table to run: `dev` or `ci`. `run` refuses a missing table.
    #[arg(long = "table", value_name = "TABLE", value_parser = ["dev", "ci"])]
    table: Option<String>,

    /// Milliseconds between two passes of the loop.
    #[arg(long = "tick-ms", value_name = "MS", default_value_t = 1000)]
    tick_ms: u64,

    /// Milliseconds a lease on a claimed work item lasts. Only the dev table
    /// leases.
    #[arg(long = "lease-ms", value_name = "MS", default_value_t = 60_000)]
    lease_ms: u64,
}

/// Parse the CLI, then run the server. Nothing else lives here, so [`run`] is
/// the whole binary and can be called in-process by a test.
fn main() -> ExitCode {
    match run(Cli::parse(), |_| std::future::pending::<()>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loom: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Start the table's loom on `--port`, polling every `--upstream` and running
/// a pass every `--tick-ms`, then serve until the future `until` makes
/// resolves, stop the loom, and return what the future resolved to.
///
/// The loom starts its own listener and router, so `run` binds nothing: it
/// starts the table, prints where the loom serves, hands `until` the loom's
/// base URL, and waits. `main` passes a future that never resolves, so the
/// process serves until it is stopped. A test passes one that is ready, or
/// one that talks to the loom at the URL it was handed: `run` starts the loom
/// and returns without starting a process or guessing a port.
#[tokio::main]
async fn run<F: Future>(
    cli: Cli,
    until: impl FnOnce(String) -> F,
) -> Result<F::Output, Box<dyn Error + Send + Sync>> {
    let Some(table) = cli.table.as_deref() else {
        eprintln!("no table selected");
        return Err("no table selected: pass --table dev or --table ci".into());
    };
    println!("table: {table}");

    let upstreams = register_upstreams(&cli.upstream)?;
    for endpoint in &upstreams {
        println!("polling upstream {endpoint}");
    }

    // Port 0 lets the OS pick one; the manifest then carries the port actually
    // bound, so the endpoint it advertises is true (`LOOM-http-manifest`).
    let address = ("0.0.0.0", cli.port);
    let config = LoomConfig {
        tick: Duration::from_millis(cli.tick_ms),
        lease: Duration::from_millis(cli.lease_ms),
    };
    let loom = match table {
        "dev" => weave::start_dev_at(address, &upstreams, config).await?,
        "ci" => weave::start_ci_at(address, &upstreams, config).await?,
        other => {
            return Err(format!("unknown table {other:?}: pass --table dev or --table ci").into());
        }
    };

    let manifest = loom.manifest();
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
    use loom_server::domains::dev::WorkItem;
    use loom_server::http::RECORDS_PATH;

    use super::*;

    type Failure = Box<dyn Error + Send + Sync>;

    fn cli(table: Option<&str>) -> Cli {
        Cli {
            port: 0,
            upstream: Vec::new(),
            name: "test".to_string(),
            table: table.map(str::to_string),
            tick_ms: 5,
            lease_ms: 60_000,
        }
    }

    /// A pass every few milliseconds, so a test does not wait a second for
    /// one, and a lease no test outlives: what [`cli`] asks for, too.
    const FAST: LoomConfig = LoomConfig {
        tick: Duration::from_millis(5),
        lease: Duration::from_secs(60),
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
    /// loom places the work item it is about in `returned`.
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
                serde_json::json!({}),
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

    /// **`LOOM-weave-no-orchestrator`** / **`LOOM-envelope-poll`.**
    /// `--upstream` reaches the loom: a ci loom started by `run` with the
    /// flag naming a dev loom polls that loom, so a work item posted to the
    /// dev loom alone comes out of the ci loom as an admission. Nothing here
    /// hands the ci loom a candidate.
    #[test]
    fn looms_weave_upstream_flag_reaches_the_ci_loom() -> Result<(), Failure> {
        // The dev loom lives on a runtime of its own: `run` builds its own
        // and returns when the closure's future does.
        let runtime = tokio::runtime::Runtime::new()?;
        let dev = runtime.block_on(weave::start_dev_at(("127.0.0.1", 0), &[], FAST))?;
        let dev_url = dev.base_url().to_string();
        let mut cli = cli(Some("ci"));
        cli.upstream = vec![format!("{dev_url}/")];

        let admissions = run(cli, |ci_url| admissions_after_a_work_item(dev_url, ci_url))??;

        assert_eq!(admissions.len(), 1);
        assert_eq!(admissions[0].envelope_type, "admission");
        assert_eq!(admissions[0].depends_on, ["wi-flag::candidate"]);
        assert_eq!(
            admissions[0]
                .record
                .get("state")
                .and_then(|state| state.as_str()),
            Some("admitted")
        );
        Ok(())
    }

    /// **`LOOM-construct`.** A loom is not built without a table: with no
    /// `--table` the binary refuses before it starts a loom. The ready
    /// shutdown future means a run that did proceed would return here, so
    /// `Err` is the flag being absent, not the server failing.
    #[test]
    fn run_refuses_without_a_table() {
        assert!(run(cli(None), |_| async {}).is_err());
    }

    /// **`LOOM-construct`.** `run` starts and serves the dev loom without a
    /// process, given a table name. A ready shutdown future lets it return
    /// instead of serving forever, so the binary's whole body is reachable
    /// from a test.
    #[test]
    fn run_accepts_the_dev_table() {
        assert!(run(cli(Some("dev")), |_| async {}).is_ok());
    }

    /// **`LOOM-construct`.** The ci table starts the ci loom the same way, on
    /// the same port-0 path, and returns without a process.
    #[test]
    fn run_accepts_the_ci_table() {
        assert!(run(cli(Some("ci")), |_| async {}).is_ok());
    }

    /// **`LOOM-construct`.** `dev` and `ci` are the only tables the binary
    /// knows; any other name is rejected at parse time, before `run` exists.
    #[test]
    fn cli_rejects_an_unknown_table() {
        assert!(Cli::try_parse_from(["loom", "--table", "bogus"]).is_err());
        assert!(Cli::try_parse_from(["loom", "--table", "dev"]).is_ok());
    }

    /// **`LOOM-construct`.** Clap rejects an unknown table before `run`, but a
    /// [`Cli`] built directly (as a test does) reaches `run`, which refuses
    /// rather than starting a loom with no table behind it.
    #[test]
    fn run_refuses_an_unknown_table() {
        assert!(run(cli(Some("bogus")), |_| async {}).is_err());
    }

    /// **`LOOM-weave-no-orchestrator`.** An upstream is a URL this loom can
    /// fetch a manifest from, so a non-http one is refused before a loom
    /// starts.
    #[test]
    fn run_refuses_a_non_http_upstream() {
        let mut cli = cli(Some("dev"));
        cli.upstream = vec!["ftp://example.invalid".to_string()];
        assert!(run(cli, |_| async {}).is_err());
    }

    /// **`LOOM-weave-no-orchestrator`.** An http upstream is accepted; the
    /// endpoint is printed without a trailing slash. The run still returns on
    /// the ready shutdown future.
    #[test]
    fn run_accepts_an_http_upstream() {
        let mut cli = cli(Some("dev"));
        cli.upstream = vec!["http://127.0.0.1:1/".to_string()];
        assert!(run(cli, |_| async {}).is_ok());
    }
}
