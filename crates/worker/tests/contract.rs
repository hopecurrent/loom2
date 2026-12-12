//! The contract every place passes, run against the Worker's adapter
//! (decision 0035, point 5).
//!
//! **`STOL-host`.** The place here is a Durable Object, as the tests stand
//! one in: the Worker's `Host` over SQLite in memory, read from a threading
//! as a Worker reads it, its requests handed in with the time of a clock
//! that moves only when a case lets time pass. As the object does
//! (`crates/worker/src/object.rs`), the alarm is set to the time the host
//! asks, and each event is posted. A write the store fails is a
//! transaction rolled back. The cases are
//! `crates/host/tests/support/contract.rs`, which the host alone and the
//! laptop run too.
//!
//! **`STOL-worker-requests`** (decision 0045). A Worker runs no command:
//! it is refused the contract's weave, which has commands, and runs every
//! case that needs no command run as a program over the same weave
//! without its commands ([`contract::without_commands`]). A case that
//! needs one is not this place's.

mod support;

#[path = "../../host/tests/support/contract.rs"]
mod contract;

use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;

use serde_json::{Value, json};
use stol_host::threading::Token;
use stol_worker::host::{Alarm, Config, Host};
use stol_worker::http::Request;
use stol_worker::sql::{Sql, SqlValue};

use contract::{Asked, Case, Clock, Due, Place, Sent};
use support::{Refused, Sqlite};

type TestResult = Result<(), Box<dyn Error>>;

/// SQLite in memory, one of whose transactions fails when a case says:
/// its work is done and rolled back, as a Durable Object's
/// `transactionSync` leaves one it could not commit.
#[derive(Clone)]
struct Flaky {
    sql: Sqlite,
    /// How many more transactions go through before one fails; `None` is
    /// all of them.
    left: Rc<Cell<Option<usize>>>,
}

impl Flaky {
    /// Whether this transaction fails; counts it.
    fn fails(&self) -> bool {
        match self.left.get() {
            Some(0) => {
                self.left.set(None);
                true
            }
            Some(more) => {
                self.left.set(Some(more - 1));
                false
            }
            None => false,
        }
    }
}

impl Sql for Flaky {
    type Error = Refused;

    fn exec(&self, query: &str, bindings: Vec<SqlValue>) -> Result<Vec<Vec<SqlValue>>, Refused> {
        self.sql.exec(query, bindings)
    }

    fn transaction<T, E>(
        &self,
        work: impl FnOnce() -> Result<T, E>,
    ) -> Result<Result<T, E>, Refused> {
        if !self.fails() {
            return self.sql.transaction(work);
        }
        // Done, then rolled back: nothing of it is kept.
        let _ = self.sql.transaction(|| {
            let _ = work();
            Err::<(), ()>(())
        })?;
        Err(Refused::Told)
    }
}

/// The Worker's host over SQLite, and what the test, as its Durable
/// Object, has heard of it.
struct OnWorker {
    host: Host<Flaky>,
    left: Rc<Cell<Option<usize>>>,
    /// The alarm; nothing is said again on a Worker but by the host.
    clock: Clock<()>,
    /// Each event posted, as the CloudEvent the Worker posted.
    events: Vec<String>,
}

/// The contract's threading, as a Worker is handed it, with one adapter
/// that takes every event.
fn threading() -> String {
    let mut threading = contract::threading();
    threading["adapters"] =
        json!([{ "url": format!("{}/events", contract::ENDPOINT), "hears": ["trace"] }]);
    threading.to_string()
}

impl OnWorker {
    /// The Worker for `case`, over the contract's weave without commands.
    fn open(case: &Case) -> Result<Self, Box<dyn Error>> {
        let mut config =
            Config::document(&threading(), contract::WITHOUT_COMMANDS, contract::ENDPOINT)?;
        config.token = case.token.and_then(Token::new);
        let left = Rc::new(Cell::new(None));
        let sql = Flaky {
            sql: Sqlite::new()?,
            left: Rc::clone(&left),
        };
        Ok(Self {
            host: Host::start(&config, sql)?,
            left,
            clock: Clock::default(),
            events: Vec::new(),
        })
    }

    /// What the object does after each call: post each event.
    fn carry_out(&mut self) {
        // The log is the place's own, and not part of the contract.
        let _ = self.host.log();
        self.events
            .extend(self.host.posts().into_iter().map(|post| post.body));
    }
}

impl Place for OnWorker {
    async fn send(&mut self, asked: &Asked) -> Result<Sent, String> {
        let mut request = Request::get(&asked.target);
        request.method = asked.method.to_string();
        request.content_type = asked.content_type.map(str::to_string);
        request.authorization.clone_from(&asked.authorization);
        request.idempotency_key.clone_from(&asked.key);
        request.body.clone_from(&asked.body);
        let (response, alarm) = self.host.fetch(&request, self.clock.now);
        self.clock.sooner(alarm);
        self.carry_out();
        Ok(Sent {
            status: response.status,
            content_type: response.content_type.map(str::to_string),
            allow: response.allow.map(str::to_string),
            challenge: response.challenge.map(str::to_string),
            body: response.body.into_bytes(),
        })
    }

    async fn pass(&mut self, ms: u64) -> Result<(), String> {
        let until = self.clock.now + ms;
        while let Some(due) = self.clock.next(until) {
            if let Due::Alarm = due {
                let next = match self.host.alarm(self.clock.now) {
                    Alarm::At(at) => Some(at),
                    Alarm::None => None,
                };
                self.clock.alarmed(next);
                self.carry_out();
            }
        }
        Ok(())
    }

    async fn end(&mut self, _said: usize) -> Result<(), String> {
        Err("a Worker runs no command: a case that ends one is not the Worker's".to_string())
    }

    async fn store_fails(&mut self, after: usize) -> Result<(), String> {
        self.left.set(Some(after));
        Ok(())
    }

    async fn events(&mut self, _expected: usize) -> Result<Vec<String>, String> {
        Ok(self.events.clone())
    }

    async fn started(&mut self) -> Result<Vec<(String, Value)>, String> {
        Ok(Vec::new())
    }
}

/// Run the case `name` against the Worker's adapter.
async fn check(name: &str) -> TestResult {
    let case = contract::without_commands()
        .into_iter()
        .find(|case| case.name == name)
        .ok_or_else(|| format!("{name} is not a case the Worker runs"))?;
    let mut place = OnWorker::open(&case)?;
    contract::run(&mut place, &case).await?;
    Ok(())
}

/// One test for each case, named as the case is.
macro_rules! cases {
    ($($(#[$meta:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$meta])*
            #[tokio::test]
            async fn $name() -> TestResult {
                check(stringify!($name)).await
            }
        )*

        /// The cases run here, by name.
        const RUN: &[&str] = &[$(stringify!($name)),*];
    };
}

cases![
    stol_arrival_a_post_is_held,
    stol_side_channel_a_post_refused,
    stol_arrival_the_same_key_posted_twice,
    decision_0025_a_post_with_no_token,
    stol_http_each_refusal_route_gives,
    stol_http_submit_a_post_past_two_mebibytes,
    stol_timeout_a_wait_that_ends,
    stol_timeout_a_wake_the_store_could_not_keep,
    decision_0035_a_refused_post_the_store_could_not_keep,
    stol_http_held_records_listed_and_filtered,
    stol_patch_a_patch_that_opens_a_way_out,
    stol_delete_a_record_deleted,
];

/// **Decision 0035, point 5** / **`STOL-worker-requests`**. Every case of
/// the contract that needs no command run as a program is run on the
/// Worker, and nothing else is; the rest each run a command.
#[test]
fn decision_0035_every_case_without_a_command_is_run_on_the_worker() {
    let mut run = RUN.to_vec();
    let mut cases: Vec<&str> = contract::without_commands()
        .iter()
        .map(|case| case.name)
        .collect();
    run.sort_unstable();
    cases.sort_unstable();
    assert_eq!(run, cases);
    let not_run: Vec<&str> = contract::cases()
        .iter()
        .filter(|case| !RUN.contains(&case.name))
        .map(|case| case.name)
        .collect();
    assert_eq!(not_run.len(), 9, "{not_run:?}");
    for name in not_run {
        assert!(contract::case(name).is_ok_and(|case| case.needs_command));
    }
}

/// **`STOL-worker-requests`** / **`STOL-construct`** (decision 0045). The
/// contract's weave, whose states run commands, does not start on a
/// Worker: the reason lists every state that runs one.
#[test]
fn stol_worker_requests_the_contracts_weave_is_refused_on_the_worker() -> TestResult {
    let config = Config::document(&threading(), contract::WEAVE, contract::ENDPOINT)?;
    let refused = Host::start(&config, Sqlite::new()?)
        .err()
        .unwrap_or_default();
    assert_eq!(
        refused,
        "a Worker makes requests and runs no command, and these calls of the weave are \
         commands: absent: run \"/no/such/program\", completes: run \"completes\", \
         doomed: run \"fails\", fails: run \"fails\", lingers: run \"lingers\", outlives: run \"outlives\". \
         Deploy this weave to a place that runs commands: a container or a laptop"
    );
    Ok(())
}
