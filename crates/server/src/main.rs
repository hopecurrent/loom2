//! The `loom` binary: read the CLI, start one loom's table, and serve it.
//!
//! The binary holds no domain knowledge. It turns arguments into a running
//! loom from [`loom_server::weave`], which owns the listener, the router, and
//! the manifest this process serves at `/.well-known/loom.json`.

use std::error::Error;
use std::future::Future;
use std::process::ExitCode;

use clap::Parser;
use loom_server::{construct::register_upstreams, weave};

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

/// Start the table's loom on `--port`, polling every `--upstream`, then serve
/// until the future `until` makes resolves, and return what it resolved to.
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
    let loom = match table {
        "dev" => weave::start_dev_at(address).await?,
        "ci" => weave::start_ci_at(address, &upstreams).await?,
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

    Ok(until(loom.base_url().to_string()).await)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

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
        }
    }

    /// Post one work item to the dev loom at `dev_url`, then poll the ci loom
    /// at `ci_url` until it serves an admission: a bounded wait, a few
    /// milliseconds a try.
    async fn admissions_after_a_work_item(
        dev_url: String,
        ci_url: String,
    ) -> Result<Vec<Envelope>, Failure> {
        let client = reqwest::Client::new();
        let item = WorkItem::new("wi-flag", "fix", Vec::new(), Vec::new());
        let work_item = Envelope {
            id: "wi-flag".to_string(),
            envelope_type: "work-item".to_string(),
            schema_version: 1,
            produced_by: "inbox".to_string(),
            produced_at: 1_000,
            depends_on: Vec::new(),
            record: serde_json::to_value(item)?,
        };
        let posted = client
            .post(format!("{dev_url}{RECORDS_PATH}"))
            .json(&work_item)
            .send()
            .await?;
        assert_eq!(posted.status().as_u16(), 201);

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
        let dev = runtime.block_on(weave::start_dev())?;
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
