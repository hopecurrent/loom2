//! The contract every place passes, run against the host alone (decision
//! 0035, point 5).
//!
//! **`STOL-host`.** The place here is the test: it hands the host each
//! request with the time of a clock that moves only when a case lets time
//! pass, wakes it when that time comes, and says how each command ended as
//! a process would say it, once: an ending the store could not keep the
//! host says again itself, at the wake it asks for (finding 130). The store is the engine's store in memory, one
//! of whose writes fails when a case says ([`contract::Flaky`]). The cases
//! are in `support/contract.rs`, which the laptop's and the Worker's tests
//! run too.

#[path = "support/contract.rs"]
mod contract;

use std::error::Error;

use serde_json::{Value, json};
use stol_engine::define::{Weave, read_duration};
use stol_engine::{Line, Started};
use stol_host::event::LOG_KEEP;
use stol_host::host::{End, Host, Ran, Told, placed, reasons};
use stol_host::request::Request;
use stol_host::serve::{WeaveId, command_not_started, command_out_of_time};
use stol_host::threading::{Adapter, Token};

use contract::{Asked, Breaker, Case, Clock, Due, Ends, Flaky, Place, Sent};

type TestResult = Result<(), Box<dyn Error>>;

/// What the host is told a program that is not there says, in the
/// laptop's words: what starting a process that is not there fails with.
const NOT_THERE: &str = "No such file or directory (os error 2)";

/// The host alone, over a store in memory, and what the test, as its
/// place, has heard of it.
struct Alone {
    host: Host<Value, Flaky>,
    breaker: Breaker,
    /// The time, and when the host asked to be woken. The test says no
    /// ending again: that is the host's.
    clock: Clock<()>,
    /// Each command started and not yet ended: its number and its line.
    running: Vec<(u64, String)>,
    /// Each event said, as the CloudEvent the host wrote.
    events: Vec<String>,
    /// Each command started, by its leaf, with its record.
    started: Vec<(String, Value)>,
}

impl Alone {
    /// The host for `case`, with one adapter that hears the trace.
    fn open(case: &Case) -> Result<Self, Box<dyn Error>> {
        let parts = Weave::from_json(contract::WEAVE)?
            .parts::<Value, ()>(contract::NAME)
            .map_err(reasons)?;
        let stol = placed(parts, contract::ENDPOINT)?;
        let adapter: Adapter = serde_json::from_value(json!({
            "url": format!("{}/events", contract::ENDPOINT),
            "hears": ["trace"]
        }))?;
        let told = Told {
            weave: WeaveId::of(contract::NAME, contract::WEAVE.as_bytes()),
            written: Some(contract::WEAVE.to_string()),
            token: case.token.and_then(Token::new),
            adapters: vec![adapter],
            log_keep: LOG_KEEP,
        };
        let breaker = Breaker::default();
        Ok(Self {
            host: Host::new(stol, Flaky::new(breaker.clone()), told),
            breaker,
            clock: Clock::default(),
            running: Vec::new(),
            events: Vec::new(),
            started: Vec::new(),
        })
    }

    /// Carry out what the host said: start each command, which a program
    /// that is not there ends at once, and hear each event.
    fn carry_out(&mut self) {
        loop {
            let commands = self.host.commands();
            if commands.is_empty() {
                break;
            }
            for started in commands {
                self.start(started);
            }
        }
        self.events
            .extend(self.host.deliveries().into_iter().map(|said| said.body));
        // The log is the place's own, and not part of the contract.
        let _ = self.host.log();
    }

    /// Start the command `started` names.
    fn start(&mut self, started: Started) {
        let line = match started.line {
            Line::String(line) => line,
            Line::List(list) => list.join(" "),
        };
        match contract::leaf(&line) {
            Some(leaf) => {
                self.started.push((leaf.name.to_string(), started.record));
                self.running.push((started.number, line));
            }
            None => self.ended(started.number, ran(Ends::NeverStarts, "")),
        }
    }

    /// Say how command `number` ended, once, as a place does.
    fn ended(&mut self, number: u64, ran: Ran) {
        let (_, wake) = self.host.command_ended(number, &ran, self.clock.now);
        self.clock.sooner(wake);
        self.carry_out();
    }
}

/// How a command whose leaf has `limit` ended, as a process says it.
fn ran(ends: Ends, limit: &str) -> Ran {
    let unwaited = |why: String, timed_out: bool| Ran {
        end: End::Unwaited(why),
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out,
    };
    match ends {
        Ends::Exits(status, stderr) => Ran {
            end: End::Status(status),
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
            timed_out: false,
        },
        Ends::PastLimit => unwaited(
            command_out_of_time(read_duration(limit).unwrap_or_default()),
            true,
        ),
        Ends::NeverStarts => unwaited(command_not_started(NOT_THERE), false),
    }
}

impl Place for Alone {
    async fn send(&mut self, asked: &Asked) -> Result<Sent, String> {
        let (path, query) = match asked.target.split_once('?') {
            Some((path, query)) => (path, Some(query.to_string())),
            None => (asked.target.as_str(), None),
        };
        let request = Request {
            method: asked.method.to_string(),
            path: path.to_string(),
            query,
            content_type: asked.content_type.map(str::to_string),
            authorization: asked.authorization.clone(),
            idempotency_key: asked.key.clone(),
            body: asked.body.clone(),
        };
        let (response, wake) = self.host.fetch(&request, self.clock.now);
        self.clock.sooner(wake);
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
            match due {
                Due::Alarm => {
                    let next = self.host.alarm(self.clock.now);
                    self.clock.alarmed(next);
                    self.carry_out();
                }
                // Nothing is said again by the test.
                Due::Again(()) => {}
            }
        }
        Ok(())
    }

    async fn end(&mut self, _said: usize) -> Result<(), String> {
        for (number, line) in std::mem::take(&mut self.running) {
            let limit = contract::leaf(&line).map_or("", |leaf| leaf.limit);
            self.ended(number, ran(contract::ends(&line), limit));
        }
        Ok(())
    }

    async fn store_fails(&mut self, after: usize) -> Result<(), String> {
        self.breaker.after(after);
        Ok(())
    }

    async fn events(&mut self, _expected: usize) -> Result<Vec<String>, String> {
        Ok(self.events.clone())
    }

    async fn started(&mut self) -> Result<Vec<(String, Value)>, String> {
        Ok(self.started.clone())
    }
}

/// Run the case `name` against the host alone.
async fn check(name: &str) -> TestResult {
    let case = contract::case(name)?;
    let mut place = Alone::open(&case)?;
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

/// **Decision 0035, point 5.** Every case of the contract is run here, and
/// nothing else is.
#[test]
fn decision_0035_every_case_of_the_contract_is_run_against_the_host() {
    let mut run = RUN.to_vec();
    let mut cases = contract::names();
    run.sort_unstable();
    cases.sort_unstable();
    assert_eq!(run, cases);
}
