//! The contract every place passes, run against the Worker's adapter
//! (decision 0035, point 5).
//!
//! **`STOL-host`.** The place here is a Durable Object, as the tests stand
//! one in: the Worker's `Host` over SQLite in memory, read from a threading
//! as a Worker reads it, its requests handed in with the time of a clock
//! that moves only when a case lets time pass. As the object does
//! (`crates/worker/src/object.rs`), each command the host says to start is
//! a container told to start ([`leaf::start`]), one that could not be told
//! is handed back at once as never started, and the alarm is set to the
//! time the host asks. A container's ending is said at the results path,
//! as JSON ([`Host::finished`]), and said again a second later when it was
//! not kept (503). A write the store fails is a transaction rolled back.
//! The cases are `crates/host/tests/support/contract.rs`, which the host
//! alone and the laptop run too.

mod support;

#[path = "../../host/tests/support/contract.rs"]
mod contract;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;

use serde_json::{Value, json};
use stol_host::threading::Token;
use stol_worker::host::{Alarm, Config, Host};
use stol_worker::http::Request;
use stol_worker::leaf::{self, Ended, Finished};
use stol_worker::sql::{Sql, SqlValue};

use contract::{Asked, Case, Clock, Due, Ends, Place, Sent};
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

/// The containers a Worker tells to start, as a test stands them in: each
/// command its leaf names is told, and one no leaf names (a program that
/// is not there) is not.
#[derive(Default)]
struct Containers {
    /// What each container told was told, in order, not yet heard of.
    told: RefCell<Vec<Value>>,
}

impl leaf::Containers for Containers {
    async fn start(&self, _name: &str, body: &str) -> Result<(), String> {
        let told: Value = serde_json::from_str(body).map_err(|error| error.to_string())?;
        if contract::leaf(&line(&told)).is_none() {
            return Err("the container's image has no such program".to_string());
        }
        self.told.borrow_mut().push(told);
        Ok(())
    }
}

/// The command a container was told, as one line.
fn line(told: &Value) -> String {
    match &told["command"] {
        Value::String(line) => line.clone(),
        Value::Array(items) => {
            let items: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
            items.join(" ")
        }
        _ => String::new(),
    }
}

/// The Worker's host over SQLite, and what the test, as its Durable
/// Object, has heard of it.
struct OnWorker {
    host: Host<Flaky>,
    left: Rc<Cell<Option<usize>>>,
    containers: Containers,
    /// Each ending to say again, as its container says it.
    clock: Clock<Vec<u8>>,
    /// Each container told and not yet ended, as it was told.
    running: Vec<Value>,
    /// Each event posted, as the CloudEvent the Worker posted.
    events: Vec<String>,
    /// Each command started, by its leaf, with its record.
    started: Vec<(String, Value)>,
}

impl OnWorker {
    /// The Worker for `case`, read from the contract's threading with one
    /// adapter that takes every event.
    fn open(case: &Case) -> Result<Self, Box<dyn Error>> {
        let mut threading = contract::threading();
        threading["adapters"] =
            json!([{ "url": format!("{}/events", contract::ENDPOINT), "hears": ["trace"] }]);
        let mut config =
            Config::document(&threading.to_string(), contract::WEAVE, contract::ENDPOINT)?;
        config.token = case.token.and_then(Token::new);
        let left = Rc::new(Cell::new(None));
        let sql = Flaky {
            sql: Sqlite::new()?,
            left: Rc::clone(&left),
        };
        Ok(Self {
            host: Host::start(&config, sql)?,
            left,
            containers: Containers::default(),
            clock: Clock::default(),
            running: Vec::new(),
            events: Vec::new(),
            started: Vec::new(),
        })
    }

    /// What the object does after each call: tell a container for each
    /// command, hand back at once each that could not be told, then post
    /// each event.
    async fn carry_out(&mut self) {
        loop {
            let commands = self.host.commands();
            if commands.is_empty() {
                break;
            }
            for lost in leaf::start(&self.containers, commands).await {
                // As the object does: an ending for a container never
                // started is handed in once.
                let (_, alarm) = self.host.ended(lost, self.clock.now);
                self.clock.sooner(alarm);
            }
        }
        for told in self.containers.told.take() {
            let name = contract::leaf(&line(&told)).map_or("", |leaf| leaf.name);
            self.started
                .push((name.to_string(), told["record"].clone()));
            self.running.push(told);
        }
        // The log is the place's own, and not part of the contract.
        let _ = self.host.log();
        self.events
            .extend(self.host.posts().into_iter().map(|post| post.body));
    }

    /// A container says how its command ended, at the results path; said
    /// again a second later when it was not kept.
    async fn finished(&mut self, body: Vec<u8>) {
        let (response, alarm) = self.host.finished(&body, self.clock.now);
        self.clock.sooner(alarm);
        if response.status == 503 {
            self.clock.again(body);
        }
        self.carry_out().await;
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
        self.carry_out().await;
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
            match due {
                Due::Alarm => {
                    let next = match self.host.alarm(self.clock.now) {
                        Alarm::At(at) => Some(at),
                        Alarm::None => None,
                    };
                    self.clock.alarmed(next);
                    self.carry_out().await;
                }
                Due::Again(body) => self.finished(body).await,
            }
        }
        Ok(())
    }

    async fn end(&mut self, _said: usize) -> Result<(), String> {
        for told in std::mem::take(&mut self.running) {
            let ended = match contract::ends(&line(&told)) {
                Ends::Exits(status, stderr) => Ended::Ran {
                    status,
                    stdout: String::new(),
                    stderr: stderr.to_string(),
                },
                Ends::PastLimit => Ended::Limit,
                Ends::NeverStarts => continue,
            };
            let number = told["number"].as_u64().unwrap_or_default();
            let body = serde_json::to_vec(&Finished { number, ended })
                .map_err(|error| error.to_string())?;
            self.finished(body).await;
        }
        Ok(())
    }

    async fn store_fails(&mut self, after: usize) -> Result<(), String> {
        self.left.set(Some(after));
        Ok(())
    }

    async fn events(&mut self, _expected: usize) -> Result<Vec<String>, String> {
        Ok(self.events.clone())
    }

    async fn started(&mut self) -> Result<Vec<(String, Value)>, String> {
        Ok(self.started.clone())
    }
}

/// Run the case `name` against the Worker's adapter.
async fn check(name: &str) -> TestResult {
    let case = contract::case(name)?;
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
    stol_exit_a_command_that_completes,
    stol_exit_a_command_that_fails,
    stol_exit_a_command_past_its_limit,
    stol_exit_a_command_that_never_starts,
    stol_gone_a_record_with_nowhere_to_go,
    stol_timeout_a_wait_that_ends,
    stol_timeout_a_wake_the_store_could_not_keep,
    decision_0035_an_ending_the_store_could_not_keep,
    decision_0035_a_never_started_ending_the_store_could_not_keep,
    decision_0035_a_refused_post_the_store_could_not_keep,
    stol_http_held_records_listed_and_filtered,
    stol_patch_a_patch_that_opens_a_way_out,
    stol_patch_a_patch_while_a_command_runs,
    stol_delete_a_record_deleted,
    stol_delete_a_delete_while_a_command_runs,
];

/// **Decision 0035, point 5.** Every case of the contract is run on the
/// Worker, and nothing else is.
#[test]
fn decision_0035_every_case_of_the_contract_is_run_on_the_worker() {
    let mut run = RUN.to_vec();
    let mut cases = contract::names();
    run.sort_unstable();
    cases.sort_unstable();
    assert_eq!(run, cases);
}
